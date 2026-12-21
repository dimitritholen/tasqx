//! How a writer ends, what it reports, and when a silent client is idle.

use std::io;

use super::*;
use crate::daemon::hub::OUT_QUEUE_CAP;
use crate::daemon::tests::with_deadline;
use crate::daemon::watchdog::recv_teardown_due;

/// A send half that fails its first write, standing in for the real thing:
/// `SO_SNDTIMEO` firing mid-frame on Unix, or the watchdog's `CancelIoEx` on
/// a stuck write on Windows. Both surface to [`writer_loop`] as exactly this
/// — an `Err` out of `write_all` with the frame only partly on the wire.
struct FailingSink;

impl Write for FailingSink {
    fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
        Err(io::Error::new(io::ErrorKind::TimedOut, "send timed out"))
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// A send half whose bytes stay observable after the writer thread has taken
/// ownership of it and exited. [`ConnectionIoState::spawn_writer`] consumes
/// the send half exactly as `handle_conn` hands over the real one, so a bare
/// `Vec<u8>` could not be read back afterwards.
#[derive(Clone)]
struct SharedSink(Arc<Mutex<Vec<u8>>>);

impl SharedSink {
    fn new() -> Self {
        Self(Arc::new(Mutex::new(Vec::new())))
    }

    fn written(&self) -> String {
        String::from_utf8(lock_recover(&self.0).clone()).expect("frames are UTF-8")
    }
}

impl Write for SharedSink {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        lock_recover(&self.0).extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// The zombie connection. When the writer died on a write error the reader
/// only found out on its next `out_tx.send(...)` — which needs the client to
/// send another request, and a client parked on the truncated frame sends
/// nothing. So the connection lived on: an admission slot and a hub
/// subscription held for the full 15-minute idle deadline, on both
/// platforms (Unix waited out its 30 s poll arm, Windows had no recv timeout
/// at all and waited for the watchdog's idle check).
///
/// `tx` is deliberately still alive across the call: had the loop not left
/// on the write error it would still be parked in `recv`, and the deadline
/// reports that as a failure rather than hanging the suite.
///
/// Spawned through [`ConnectionIoState::spawn_writer`] — production's own
/// spawn — rather than by calling [`writer_loop`] with a state built here,
/// so what is asserted afterwards is the state the reader and the watchdog
/// would actually read. A writer reporting into an orphan state is the one
/// way this fix can be inert while every other check still passes.
#[test]
fn a_writer_that_dies_on_a_write_error_tears_the_connection_down_before_idle() {
    let state = Arc::new(ConnectionIoState::new());
    let (tx, rx) = mpsc::sync_channel::<String>(OUT_QUEUE_CAP);
    tx.send("{\"ok\":true}\n".to_string())
        .expect("queue a response for the writer");

    let writer = state.spawn_writer(FailingSink, rx);
    with_deadline(
        "writer draining onto a socket that stopped accepting",
        move || writer.join().expect("the writer thread must not panic"),
    );

    assert!(
        state.write_failed(),
        "a write error is the writer's terminal exit and must be recorded; \
         nothing else on either platform can observe the dead writer"
    );
    assert!(
        lock_recover(&state.write_started).is_none(),
        "the failure must be recorded only after end_write, so no watchdog \
         can read it as a write still in flight"
    );
    // The decision the Unix reader arm and the Windows watchdog both make.
    assert!(
        recv_teardown_due(false, false, state.write_failed()),
        "the dead writer alone must end the wait — with neither shutdown \
         nor the 15-minute idle deadline to lean on, it is the only signal \
         there is"
    );
    drop(tx);
}

/// The other exit, which must NOT set the flag. `handle_conn` ends every
/// healthy connection by dropping `out_tx` and joining the writer, so a flag
/// set on both paths would mark every connection that ever closed as a
/// failed writer — and the teardown signal would mean nothing.
///
/// Doubles as the guard on the drain contract the shutdown refusal envelope
/// depends on: a frame already queued when the channel closes still reaches
/// the socket before the loop returns.
#[test]
fn the_clean_wind_down_is_not_reported_as_a_failed_writer() {
    let state = Arc::new(ConnectionIoState::new());
    let (tx, rx) = mpsc::sync_channel::<String>(OUT_QUEUE_CAP);
    tx.send("{\"ok\":true}\n".to_string())
        .expect("queue a response for the writer");
    drop(tx); // exactly what handle_conn does once its reader loop breaks.

    let sink = SharedSink::new();
    let writer = state.spawn_writer(sink.clone(), rx);
    with_deadline("writer draining a closed queue", move || {
        writer.join().expect("the writer thread must not panic")
    });

    assert_eq!(
        sink.written(),
        "{\"ok\":true}\n",
        "a frame queued before the channel closed must still be flushed"
    );
    assert!(
        !state.write_failed(),
        "the reader dropping out_tx is the healthy end of every connection, \
         not a write failure"
    );
    assert!(
        !recv_teardown_due(false, false, state.write_failed()),
        "a clean wind-down must not ask live connections to tear themselves \
         down"
    );
}

#[test]
fn idle_deadline_expires_at_the_boundary() {
    let started = std::time::Instant::now();
    assert!(!idle_expired(
        started,
        started + CLIENT_IDLE_TIMEOUT - Duration::from_millis(1)
    ));
    assert!(idle_expired(started, started + CLIENT_IDLE_TIMEOUT));
}
