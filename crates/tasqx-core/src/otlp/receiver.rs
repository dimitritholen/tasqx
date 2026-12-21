//! The listener: bind the port, accept a peer, read its one request.

use std::io;
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use super::request::{dispatch, ReceiverLog};
use crate::daemon::Admission;
use crate::engine::Engine;
use crate::http::{
    prepare_stream, read_http_request, write_response, DeadlineReader, HttpError, REQUEST_DEADLINE,
};
use crate::log::Logger;

#[cfg(test)]
mod tests;

/// Hard cap on an OTLP request body, mirroring `daemon::frame::MAX_FRAME_BYTES`: a
/// client that declares a huge `Content-Length` (or streams forever) must never
/// make the receiver allocate without bound. Real OTLP exports are a few KiB.
const MAX_BODY_BYTES: usize = 1 << 20;

/// Nonblocking-accept step, matching the attribution/reminder loops' 50 ms
/// shutdown-responsiveness discipline.
const ACCEPT_STEP: Duration = Duration::from_millis(50);

/// Connections served at once, each on its own thread. Past this a new peer
/// gets a 503, so a flood of connections cannot exhaust threads.
const MAX_CONNECTIONS: usize = 16;

// ---- receiver thread --------------------------------------------------------

/// Bind `127.0.0.1:<port>` and serve OTLP/HTTP until `shutdown` is set. Spawned
/// by `daemon::serve_with_options` only when `[otlp] enabled` (opt-in, off by
/// default). Blocking; runs on its own supervised thread.
///
/// A bind failure (port already in use) is logged and the thread simply exits —
/// the OTLP receiver is an auxiliary, opt-in feature and must never take the rest
/// of the daemon down with it (unlike the store-backed attribution/reminder
/// threads, whose failures are genuinely fatal).
///
/// `activity` is the daemon's D5 idle clock input: every accepted peer stamps
/// it with the current [`Instant`]. Without it the accept loop has no way to
/// tell a busy receiver from a silent one — an OTLP client holds no daemon
/// connection and no subscription — and the only thing D5 could then ask is
/// whether the port is *configured*, which is true forever and pins the daemon
/// open for good. See `daemon::idle::telemetry_since_idle_began`.
pub(crate) fn run_receiver(
    engine: Arc<Mutex<Engine>>,
    port: u16,
    shutdown: Arc<AtomicBool>,
    activity: Arc<Mutex<Option<Instant>>>,
    logger: Arc<dyn Logger>,
) {
    let listener = match TcpListener::bind((Ipv4Addr::LOCALHOST, port)) {
        Ok(l) => l,
        Err(e) => {
            logger.log(
                "daemon",
                &format!("OTLP receiver disabled — cannot bind 127.0.0.1:{port}: {e}"),
            );
            return;
        }
    };
    if let Err(e) = listener.set_nonblocking(true) {
        logger.log("daemon", &format!("OTLP receiver disabled — {e}"));
        return;
    }
    logger.log(
        "daemon",
        &format!("OTLP receiver on http://127.0.0.1:{port}/v1/logs"),
    );
    accept_loop(&listener, &engine, &shutdown, &activity, &logger);
}

/// The nonblocking accept loop, split from [`run_receiver`] so a test can drive
/// it against an ephemeral, already-bound listener. `listener` must already be
/// set nonblocking. Returns when `shutdown` is set. Each accepted peer is
/// served on its own thread under a `daemon::Admission` permit, so a slow
/// exporter holds only its own connection; past [`MAX_CONNECTIONS`] a peer
/// gets a 503.
fn accept_loop(
    listener: &TcpListener,
    engine: &Arc<Mutex<Engine>>,
    shutdown: &Arc<AtomicBool>,
    activity: &Mutex<Option<Instant>>,
    logger: &Arc<dyn Logger>,
) {
    let admission = Arc::new(Admission::new(MAX_CONNECTIONS));
    let log = Arc::new(ReceiverLog::new(logger.clone()));
    while !shutdown.load(Ordering::Relaxed) {
        match listener.accept() {
            Ok((stream, _addr)) => {
                // Stamped on ACCEPT rather than after a successful parse: a
                // peer that connects and then dribbles a 1 MiB body is using
                // the receiver for as long as it takes, and a daemon that
                // walked out on it mid-export would drop the export with no
                // error anywhere. The stamp is what D5 reads, so the cheap
                // failure direction — call a malformed request "activity" —
                // is the one that keeps a running daemon running.
                *activity.lock().unwrap_or_else(|p| p.into_inner()) = Some(Instant::now());
                if let Some(permit) = admission.try_acquire() {
                    let engine = engine.clone();
                    let log = log.clone();
                    crate::log::spawn(move || {
                        handle_connection(stream, &engine, &log);
                        drop(permit);
                    });
                } else {
                    admission.note_rejection("OTLP receiver", &**logger);
                    prepare_stream(&stream);
                    write_response(&stream, 503, &[], b"too many connections");
                }
            }
            // No pending connection: sleep one step and re-check shutdown.
            Err(ref e) if e.kind() == io::ErrorKind::WouldBlock => thread::sleep(ACCEPT_STEP),
            // A transient accept error must not spin the thread hot; step and retry.
            Err(_) => thread::sleep(ACCEPT_STEP),
        }
    }
}

/// Handle one connection: read the request, ingest any samples, write the
/// response. Blocking with a deadline; any transport error just drops the peer.
fn handle_connection(stream: TcpStream, engine: &Arc<Mutex<Engine>>, log: &ReceiverLog) {
    prepare_stream(&stream);

    // `&TcpStream` implements both Read and Write, so the reader borrows the
    // stream immutably and the response write below takes a second shared borrow.
    // The read side is wrapped in a `DeadlineReader` so the whole request is
    // bounded in wall-clock time (defeating a slow-drip peer the per-read
    // `IO_TIMEOUT` alone cannot catch).
    let (status, body) = {
        let mut reader = io::BufReader::new(DeadlineReader::new(&stream, REQUEST_DEADLINE));
        match read_http_request(&mut reader, MAX_BODY_BYTES, &["POST"]) {
            Ok(req) => dispatch(&req, engine, log),
            Err(HttpError::MethodNotAllowed) => (405, "method not allowed".to_string()),
            Err(HttpError::PayloadTooLarge) => (413, "payload too large".to_string()),
            Err(HttpError::BadRequest) => (400, "bad request".to_string()),
            // The peer closed or timed out mid-request: nothing to answer.
            Err(HttpError::Io) => return,
        }
    };
    write_response(
        &stream,
        status,
        &[("Content-Type", "application/json"), ("Allow", "POST")],
        body.as_bytes(),
    );
}
