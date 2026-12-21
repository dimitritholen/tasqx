//! What the threads of one connection tell each other, and the writer thread that
//! drains its queue.

use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use super::lock_recover;

pub(super) const CLIENT_SEND_TIMEOUT: Duration = Duration::from_secs(5);

/// How long ONE connection may hold its admission slot without sending a byte.
///
/// A per-connection deadline, and deliberately not the server-level one D5 asks
/// for: this fires while the daemon is busy serving fifty other clients, and
/// `idle_shutdown_due` fires only when there is no connection left to have a
/// deadline. Conflating them would either tear down live connections at the
/// server timeout or keep the daemon alive because one client is talking.
const CLIENT_IDLE_TIMEOUT: Duration = Duration::from_secs(15 * 60);

fn idle_expired(last_activity: Instant, now: Instant) -> bool {
    now.duration_since(last_activity) >= CLIENT_IDLE_TIMEOUT
}

pub(super) struct ConnectionIoState {
    last_activity: Mutex<Instant>,
    write_started: Mutex<Option<Instant>>,
    pub(super) done: AtomicBool,
    /// Set by [`writer_loop`] when — and *only* when — it stops because a write
    /// to the socket failed.
    ///
    /// Without it a dead writer was invisible to the reader until the reader's
    /// next `out_tx.send(...)`, which needs the client to send another request;
    /// a client left hanging on the half-frame the failed write truncated sends
    /// nothing, so the connection survived as a zombie until the 15-minute
    /// [`CLIENT_IDLE_TIMEOUT`] — holding one of `MAX_CONCURRENT_CLIENTS`
    /// slots and a live hub subscription the whole time, with the client
    /// hearing silence instead of a transport error.
    ///
    /// The distinction from the writer's *other* exit is the entire point: the
    /// channel closing means the reader already finished and dropped `out_tx`,
    /// which is the healthy wind-down of every connection that ever ends. A
    /// flag set on both paths would ask each connection to tear itself down at
    /// the moment it is already tearing itself down — harmless-looking, and it
    /// would make this flag useless as evidence of anything.
    write_failed: AtomicBool,
}

impl ConnectionIoState {
    pub(super) fn new() -> Self {
        Self {
            last_activity: Mutex::new(Instant::now()),
            write_started: Mutex::new(None),
            done: AtomicBool::new(false),
            write_failed: AtomicBool::new(false),
        }
    }

    pub(super) fn record_activity(&self) {
        *lock_recover(&self.last_activity) = Instant::now();
    }

    pub(super) fn idle(&self, now: Instant) -> bool {
        idle_expired(*lock_recover(&self.last_activity), now)
    }

    fn begin_write(&self) {
        *lock_recover(&self.write_started) = Some(Instant::now());
    }

    fn end_write(&self) {
        *lock_recover(&self.write_started) = None;
    }

    #[cfg(windows)]
    pub(super) fn write_timed_out(&self, now: Instant) -> bool {
        lock_recover(&self.write_started)
            .is_some_and(|started| now.duration_since(started) >= CLIENT_SEND_TIMEOUT)
    }

    /// Whether the writer is inside `write_all`/`flush` right now.
    ///
    /// Only the Windows watchdog asks, and it asks because on that platform a
    /// cancel cannot be aimed: see `recv_cancel_due`.
    #[cfg(windows)]
    pub(super) fn write_in_flight(&self) -> bool {
        lock_recover(&self.write_started).is_some()
    }

    fn note_write_failure(&self) {
        self.write_failed.store(true, Ordering::Release);
    }

    pub(super) fn write_failed(&self) -> bool {
        self.write_failed.load(Ordering::Acquire)
    }

    /// Spawn this connection's writer thread against *this* state.
    ///
    /// The wiring is the whole point of the method existing. `handle_conn` used
    /// to clone the `Arc` into a local and hand that to `thread::spawn` itself,
    /// which left one unremarkable line — `let writer_state = io_state.clone()`
    /// — carrying everything: swap it for a fresh `ConnectionIoState` and
    /// [`note_write_failure`] writes to an object nobody reads, both consumers
    /// see `false` forever, and the connection is a zombie for the full
    /// [`CLIENT_IDLE_TIMEOUT`] again. Nothing catches that. Every test builds
    /// its own state, so they all keep passing; both call sites still consult
    /// the policy, so the call-site guard keeps passing; both items are still
    /// used, so `-D warnings` stays quiet. Taking `self` deletes the
    /// substitution instead of guarding it — there is no second state to name.
    ///
    /// [`note_write_failure`]: Self::note_write_failure
    pub(super) fn spawn_writer<W: Write + Send + 'static>(
        self: &Arc<Self>,
        mut send: W,
        out_rx: mpsc::Receiver<String>,
    ) -> thread::JoinHandle<()> {
        let state = self.clone();
        crate::log::spawn(move || writer_loop(&mut send, &out_rx, &state))
    }
}

/// The writer thread's body: drain `out_rx` onto the connection's send half
/// until the queue closes or a write fails, and record in `state` *which of the
/// two* happened.
///
/// It deliberately does NOT consult the shutdown flag. It used to check it after
/// dequeuing a line and break *before* writing, which threw away frames whose
/// transaction had already committed: `handle_conn` releases the engine guard
/// and only then queues the response, so a Ctrl-C landing in that window made
/// the daemon commit the write and answer with a bare EOF (`daemon transport
/// error` client-side — indistinguishable from a failure that never happened).
/// Shutdown is bounded here by the queue emptying instead: the reader stops
/// accepting work the moment it sees the flag, drops `out_tx`, and this loop
/// exits as soon as it has drained what was already queued. A client that has
/// stopped reading is still bounded by the send timeout (`SO_SNDTIMEO` on Unix,
/// the watchdog on Windows).
///
/// The two exits are not interchangeable, which is why only one of them touches
/// [`ConnectionIoState::note_write_failure`]. `recv` returning `Err` means the
/// reader is already gone and closed the channel — the ordinary end of every
/// connection. A write returning `Err` means the reader is still blocked in a
/// read that nothing on the wire will ever satisfy, and it is the only party
/// left that can free the connection's resources; see `recv_teardown_due`.
/// The flag is set *after* [`ConnectionIoState::end_write`], so it can never be
/// observed while a write is still in flight.
///
/// Generic over `W: Write` rather than taking `SendHalf` so both exits are
/// assertable without a socket. The real send timeouts are 5 s and only fire
/// against a client that has genuinely stopped reading, which is not something a
/// test can arrange quickly or deterministically on either platform; a sink that
/// fails its first `write` reproduces the state the daemon ends up in exactly.
fn writer_loop<W: Write>(send: &mut W, out_rx: &mpsc::Receiver<String>, state: &ConnectionIoState) {
    while let Ok(line) = out_rx.recv() {
        state.begin_write();
        let result = send.write_all(line.as_bytes()).and_then(|_| send.flush());
        state.end_write();
        if result.is_err() {
            state.note_write_failure();
            break;
        }
    }
}

#[cfg(test)]
mod tests;
