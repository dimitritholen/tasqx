//! Daemon transport: a long-lived local-socket server over the *same* dispatch
//! table the one-shot CLI uses (DESIGN.md §2, "One API, two transports").
//!
//! The daemon holds **no** task logic. It binds a local socket — a Unix domain
//! socket on Linux/macOS, a Windows named pipe on Windows (via `interprocess`)
//! — accepts many concurrent clients (thread-per-connection, blocking I/O),
//! and runs every newline-delimited JSON request envelope through
//! [`crate::handle_envelope`], writing back the correlated response envelope.
//!
//! Concurrency model (deliberately runtime-free — no tokio):
//!  * One shared [`Engine`] behind a `Mutex`. The lock is held **only** around
//!    `handle_envelope` (the dispatch), never across socket I/O, so slow or
//!    idle clients never serialize each other. Reads share it too: a read
//!    beside a slow read waits for it, and a second engine for reads was
//!    measured and declined (D276).
//!  * Per connection: a reader thread pulls request lines; a dedicated writer
//!    thread owns the send half and drains a single `mpsc` channel. Every
//!    outbound line — responses *and* event pushes — funnels through that one
//!    channel, so a notification can never interleave with an in-flight
//!    response on the same connection. Windows adds one watchdog thread per
//!    admitted client because named pipes expose no native I/O timeouts; the
//!    global admission cap bounds all three thread classes. On shutdown the
//!    reader refuses further requests with a transport-level `unavailable`
//!    frame and the writer drains what is already queued, so stopping the
//!    daemon can never commit a mutation it then fails to answer.
//!  * Live event push (§2, §6a): a client sends `{"method":"subscribe"}` and
//!    thereafter receives unsolicited `{"event":"task.changed",...}` frames. A
//!    subscriber whose bounded queue overflows is told so — a
//!    `task.changed.gap` frame naming the number of lost events precedes the
//!    next one it can receive — because for a non-redrawing consumer a silent
//!    drop is unrecoverable.
//!    Change detection is unified through a single watermark over the
//!    append-only `events` rowid: mutations that arrive through the daemon are
//!    pumped immediately after commit, and a background poller (~400 ms) picks
//!    up EXTERNAL one-shot writes from another process on the same DB. Both
//!    paths advance the same watermark under one lock, so every event is
//!    broadcast exactly once regardless of which path observes it first.
//!  * Reminders (§9): a third thread owns the [`ReminderScheduler`](crate::scheduler::ReminderScheduler) min-heap and
//!    the notifier. A ripe reminder writes its `reminded` event and is pumped
//!    like any other — so the reminder's verification surface is the ordinary
//!    event stream, not the OS notification. See `reminder_loop` (private: the
//!    thread body is an implementation detail of [`serve`], not a surface).
//!  * Idle shutdown (D5, opt-in): with no admitted client, no subscriber and no
//!    work in hand, a daemon may exit on its own after
//!    [`DaemonOptions::idle_timeout`]. It is a *server* clock, unrelated to the
//!    per-connection `CLIENT_IDLE_TIMEOUT`, and it stops the daemon through the
//!    same shutdown flag Ctrl-C sets — never `exit`. The decision itself is
//!    pure predicates — `server_busy`, `idle_shutdown_due` and the two "is this
//!    work" helpers they consume (private, like the loops above: the policy is
//!    assertable in-crate, not a surface). What counts as work is *traffic*,
//!    never *configuration*: an OTLP receiver that is bound but silent does not
//!    keep the daemon alive, only an export that actually arrives does.

use std::io;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, MutexGuard};

use crate::engine::Engine;
use crate::log::Deferring;

mod admission;
mod client;
mod conn_state;
mod connection;
mod drain;
mod envelopes;
mod error_transition;
mod events;
mod frame;
mod hub;
mod idle;
mod options;
#[cfg(windows)]
mod pipe_owner;
mod reach;
mod refused;
mod reminders;
mod server;
mod shared;
mod socket;
#[cfg(feature = "test-support")]
mod stand_in;
mod sync_host;
#[cfg(test)]
mod tests;
mod token_attribution;
mod watchdog;

pub(crate) use admission::Admission;
pub use admission::MAX_CONCURRENT_CLIENTS;
pub use client::{connect, try_connect, Conn, Frame};
pub use options::DaemonOptions;
pub use reach::Unreachable;
use server::serve_scoped;
#[cfg(feature = "test-support")]
pub(crate) use stand_in::{scripted_daemon, silent_daemon};
pub use sync_host::SyncHost;

/// Lock a mutex, recovering the guard even if a previous holder panicked while
/// holding it. A single panicked dispatch must never permanently wedge the
/// daemon for every other client (DESIGN §2: "a client must never crash the
/// daemon"); the worst case is one operation observing partially-updated state,
/// which is strictly better than a poisoned lock that panics every future
/// acquisition.
fn lock_recover<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Bind `socket` and serve until `shutdown` is set, delivering reminders through
/// the always-safe log backend (`notify::LogNotifier`). Consumes the [`Engine`]. Blocking; run it on
/// its own thread.
///
/// The log backend is the default on purpose: `serve` is what tests and CI call,
/// and neither should ever grow an OS-notification dependency. A caller that
/// wants native toasts opts in through [`DaemonOptions::notifier`] and [`serve_with_options`].
pub fn serve(engine: Engine, socket: &str, shutdown: Arc<AtomicBool>) -> io::Result<()> {
    serve_with_options(engine, socket, shutdown, DaemonOptions::default())
}

/// [`serve`], with all optional behaviours injected via [`DaemonOptions`] — the
/// seam the CLI uses to honour both `[notify] enabled` (§9) and `[tokens]
/// enabled` (#17).
pub fn serve_with_options(
    engine: Engine,
    socket: &str,
    shutdown: Arc<AtomicBool>,
    mut options: DaemonOptions,
) -> io::Result<()> {
    // The configured sink is never called while the daemon holds a lock
    // (D281): `Deferring` holds a line logged inside a `log::deferred`
    // section and delivers it on the same thread once the section's guards
    // have dropped, in order, a panic in the sink contained.
    options.logger = Arc::new(Deferring::new(options.logger));
    let sink = options.logger.clone();
    crate::log::with_sink(sink, || serve_scoped(engine, socket, shutdown, options))
}
