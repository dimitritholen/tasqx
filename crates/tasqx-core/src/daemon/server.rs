//! The accept loop and the threads it starts.

use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use interprocess::local_socket::prelude::*;
use interprocess::local_socket::ListenerNonblockingMode;

use super::admission::{Admission, MAX_CONCURRENT_CLIENTS};
use super::connection::handle_conn;
use super::drain::{leave, reap_finished};
use super::events::{max_event_rowid, poll_loop};
use super::hub::Hub;
use super::idle::{
    advance_idle_clock, idle_shutdown_due, record_idle_retirement, reminder_due_within,
    server_busy, telemetry_since_idle_began,
};
use super::lock_recover;
use super::options::DaemonOptions;
use super::refused::{limit_reached, RefusedClients};
use super::reminders::reminder_loop;
use super::shared::Shared;
use super::socket::bind;
use super::sync_host;
use super::token_attribution::attribution_loop;
use crate::engine::Engine;
use crate::log::Logger;
use crate::notify::Notifier;
use crate::otlp;

fn accept_failure(error: io::Error) -> io::Error {
    io::Error::new(error.kind(), format!("listener accept failed: {error}"))
}

/// The threads that work beside the clients until the daemon stops.
fn start_background(shared: &Shared, notifier: Arc<dyn Notifier>, tokens_enabled: bool) {
    let start = |work: Box<dyn FnOnce(Shared, Arc<AtomicBool>) + Send>| {
        let (sh, sd) = (shared.clone(), shared.shutdown.clone());
        crate::log::spawn(move || work(sh, sd));
    };
    // Surfaces external one-shot writes on the same DB.
    start(Box::new(poll_loop));
    // Reminder scheduler (§9): its own thread, so a slow notification transport
    // can never stall the accept loop or a client's dispatch.
    start(Box::new(move |sh, sd| reminder_loop(sh, notifier, sd)));
    // Token attribution (#17): a third supervised thread, spawned only when the
    // user opted in. It keeps its OWN event-rowid cursor — never `Shared.watermark`,
    // which is the broadcast-dedupe cursor — and does all transcript parsing off
    // the engine lock.
    if tokens_enabled {
        start(Box::new(attribution_loop));
    }
}

/// `serve_with_options` behind its deferring sink, with that sink in scope
/// for [`crate::log::line`] on this thread and every thread it spawns.
pub(super) fn serve_scoped(
    engine: Engine,
    socket: &str,
    shutdown: Arc<AtomicBool>,
    options: DaemonOptions,
) -> io::Result<()> {
    let DaemonOptions {
        notifier,
        logger,
        tokens_enabled,
        otlp_port,
        idle_timeout,
        retired_marker,
        sync,
    } = options;
    // Captured before the engine moves into `Shared`, for the retirement
    // marker: the store path is a fact about this daemon, not about whichever
    // client later reads the note.
    let store_path = engine.store_path();
    let listener = bind(socket)?;
    // Non-blocking accept so the loop can observe `shutdown`; accepted streams
    // stay blocking, which the thread-per-connection model wants.
    listener.set_nonblocking(ListenerNonblockingMode::Accept)?;

    announce(&*logger, socket, store_path.as_deref(), idle_timeout);

    let start = max_event_rowid(&engine).map_err(|e| {
        io::Error::other(format!(
            "event watermark initialization failed: {}",
            e.message
        ))
    })?;
    let (fatal_tx, fatal_rx) = mpsc::channel();
    let shared = Shared {
        engine: Arc::new(Mutex::new(engine)),
        hub: Hub::new(logger.clone()),
        logger,
        shutdown: shutdown.clone(),
        watermark: Arc::new(Mutex::new(start)),
        next_reminder: Arc::new(Mutex::new(None)),
        fatal: Some(fatal_tx),
        sync,
    };
    if let Some(host) = shared.sync.as_deref() {
        sync_host::connect(host, &shared.hub);
    }
    let admission = Arc::new(Admission::new(MAX_CONCURRENT_CLIENTS));

    start_background(&shared, notifier, tokens_enabled);
    let telemetry_seen = start_telemetry(&shared, otlp_port);

    // The server-level idle clock (D5). `None` means "not idle" — either
    // something is going on, or the feature is off and the value is never read.
    let mut idle_since: Option<Instant> = None;
    // Every admitted connection's thread, so shutdown can wait for their
    // writers to drain (see [`leave`]) instead of returning into a
    // process exit that kills them mid-flush. Reaped as connections end, so a
    // long-lived daemon holds handles for its live clients, not its history.
    let mut conns: Vec<thread::JoinHandle<()>> = Vec::new();
    let mut refused = RefusedClients::default();
    let result = loop {
        reap_finished(&mut conns);
        refused.drain(Instant::now());
        // #248: a congested subscriber's gap marker must not wait for the next
        // mutation — this attempts delivery on every accept tick.
        shared.hub.flush_gaps();
        if shutdown.load(Ordering::Relaxed) {
            break Ok(());
        }
        if let Ok(failure) = fatal_rx.try_recv() {
            break Err(io::Error::other(format!(
                "{} failed: {}",
                failure.component, failure.message
            )));
        }
        // D5's idle shutdown, asked once per accept attempt (~20 ms while idle).
        // The whole decision is the two predicates below; this block only
        // gathers what they judge, so "when does a daemon leave" is assertable
        // without a socket, a clock or a real minute of waiting.
        let now = Instant::now();
        let busy = server_busy(
            admission.active(),
            shared.hub.subscribers(),
            reminder_due_within(
                *lock_recover(&shared.next_reminder),
                crate::clock::now(),
                // The horizon is the configured timeout itself rather than a
                // constant of its own: the question is "would leaving now
                // strand work we would otherwise have been here for", and the
                // window we would otherwise have been here for is exactly that.
                idle_timeout.unwrap_or(Duration::ZERO),
            ),
            // `idle_since` is the PREVIOUS iteration's value on purpose: the
            // question is "has telemetry landed since this quiet stretch
            // started", and the stretch that is running right now is the one
            // recorded before `advance_idle_clock` gets to move it.
            telemetry_since_idle_began(*lock_recover(&telemetry_seen), idle_since),
        );
        idle_since = advance_idle_clock(idle_since, busy, now);
        if idle_shutdown_due(idle_timeout, idle_since, now) {
            // Through the flag, not `process::exit`: a client that connected in
            // the window between the zero-client reading above and this line
            // must find the daemon already refusing, so its request comes back
            // as `unavailable` ("not applied, retry") instead of committing
            // into a daemon that is walking out. Same reason `writer_loop`
            // drains rather than drops — see its doc comment.
            shutdown.store(true, Ordering::Relaxed);
            shared.logger.log(
                "daemon",
                &format!(
                    "no clients and no work for {}s; shutting down \
                     (`[daemon] idle_timeout`)",
                    idle_timeout.unwrap_or_default().as_secs()
                ),
            );
            if let Some(marker) = &retired_marker {
                record_idle_retirement(marker, socket, store_path.as_deref(), &*shared.logger);
            }
            break Ok(());
        }
        match listener.accept() {
            Ok(stream) => {
                if let Some(permit) = admission.try_acquire() {
                    let sh = shared.clone();
                    conns.push(crate::log::spawn(move || handle_conn(stream, sh, permit)));
                } else {
                    admission.note_rejection("client", &*shared.logger);
                    refused.refuse(stream, &limit_reached(), Instant::now());
                }
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(20));
            }
            Err(e) => break Err(accept_failure(e)),
        }
    };

    // An error return is also a shutdown signal for the supervised threads;
    // otherwise the serve call would fail while its poller/scheduler leaked.
    shutdown.store(true, Ordering::Relaxed);
    leave(listener, conns, refused, &*shared.logger);
    result
}

/// Say on the log that the daemon is up, where, and on which store.
///
/// Called by [`serve_scoped`] right after the bind and not from the CLI, because
/// the position is the property (#250): it prints only once the bind has
/// succeeded, so a second daemon refused off a held address exits with the
/// failure alone — the pre-fix CLI printed `listening on <addr>` before calling
/// `serve_with_options`, and a process that never listened announced that it did, which
/// cost the field test real time chasing a daemon death that had not happened.
/// In a log or a service unit the listening line is the one an operator reads.
fn announce(
    logger: &dyn Logger,
    socket: &str,
    store_path: Option<&str>,
    idle_timeout: Option<Duration>,
) {
    logger.log("daemon", &format!("listening on {socket} (Ctrl-C to stop)"));
    // D74: the store, beside the address — the one line of stderr that answers
    // the question every wrong-store incident starts with, from the engine's
    // own connection.
    if let Some(store) = store_path {
        logger.log("daemon", &format!("store {store}"));
    }
    // Announced only when armed, so the banner an operator who never
    // configured it sees is byte-for-byte the one they saw before (D5).
    if let Some(idle) = idle_timeout {
        logger.log(
            "daemon",
            &format!(
                "will exit after {} minute(s) with no clients and no work \
                 (`[daemon] idle_timeout`)",
                idle.as_secs() / 60
            ),
        );
    }
}

/// Start the local OTLP/HTTP receiver (#18): a supervised thread on its own std
/// TcpListener, spawned only when the user opted in via `[otlp] enabled`.
/// Independent of `tokens_enabled` — it buffers telemetry regardless; the
/// attribution thread (when on) then prefers that buffer over log-parsing. A
/// bind failure inside the receiver is logged and non-fatal (it is auxiliary),
/// so no `fatal` channel is wired to it.
///
/// The receiver stamps `telemetry_seen` on every accepted peer, because that
/// is the only trace an OTLP client leaves anywhere the accept loop can see:
/// it holds no admission permit and no subscription. D5 reads that stamp. It
/// must NOT read `otlp_port.is_some()` instead — that is a constant for the
/// whole process, so `[otlp] enabled = true` would silently pin the daemon
/// open forever while `tasqx daemon` printed a line promising it would leave.
/// A setting accepted, echoed back by `config list`, and doing nothing is
/// this project's most expensive recurring bug shape; it shipped here once.
fn start_telemetry(shared: &Shared, otlp_port: Option<u16>) -> Arc<Mutex<Option<Instant>>> {
    let telemetry_seen: Arc<Mutex<Option<Instant>>> = Arc::new(Mutex::new(None));
    if let Some(port) = otlp_port {
        let engine = shared.engine.clone();
        let sd = shared.shutdown.clone();
        let seen = telemetry_seen.clone();
        let logger = shared.logger.clone();
        crate::log::spawn(move || otlp::run_receiver(engine, port, sd, seen, logger));
    }
    telemetry_seen
}

#[cfg(test)]
mod tests;
