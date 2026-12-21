//! Ending the connection threads: reaped while serving, waited for at shutdown.

use std::thread;
use std::time::{Duration, Instant};

use super::conn_state::CLIENT_SEND_TIMEOUT;
use crate::log::Logger;

/// How long a stopping daemon waits for its connection threads to finish
/// draining before it gives up on the stragglers and lets the process exit.
///
/// The wait exists because `serve_with_options` used to return the moment the
/// shutdown flag was set, and `run_daemon` then let the process exit — killing
/// every connection thread wherever it stood. A response whose transaction had
/// already committed but was still sitting in `writer_loop`'s queue died with
/// the process, and the client read a bare EOF for a write that landed: exactly
/// the "applied" versus "not applied" confusion D5's refusal envelope exists to
/// prevent, reproduced against the real binary at 2 rounds in 130 (#245).
///
/// Derived from [`CLIENT_SEND_TIMEOUT`] rather than a number of its own because
/// that timeout is what bounds every drain this wait is for: a healthy client's
/// last write completes in microseconds, and a client that has stopped reading
/// has its write cut at the send timeout. The extra second is watchdog and
/// scheduling slack. What can legitimately outlive the deadline is a reader
/// parked in a receive with an *empty* queue (on Unix it wakes only on the
/// 30-second `CLIENT_IO_POLL_TIMEOUT`); it holds no committed work, so
/// abandoning it loses nothing — and the giving-up is announced on stderr
/// because this function cannot prove that from where it stands.
const SHUTDOWN_DRAIN_DEADLINE: Duration = Duration::from_secs(CLIENT_SEND_TIMEOUT.as_secs() + 1);

/// Join every finished connection thread and keep the live ones.
///
/// Called once per accept attempt (~20 ms while idle), so `serve` holds handles
/// proportional to the *current* client count, never to connection history —
/// without this, a daemon serving one client a minute for a month would carry
/// forty-three thousand dead handles into its shutdown drain.
pub(super) fn reap_finished(conns: &mut Vec<thread::JoinHandle<()>>) {
    let mut live = Vec::with_capacity(conns.len());
    for conn in conns.drain(..) {
        if conn.is_finished() {
            let _ = conn.join();
        } else {
            live.push(conn);
        }
    }
    *conns = live;
}

/// Wait for the connection threads to end before `serve` returns, bounded by
/// [`SHUTDOWN_DRAIN_DEADLINE`].
///
/// This is `writer_loop`'s drain discipline made effective: that loop already
/// refuses to drop a queued response on shutdown, but nothing waited for it, so
/// the CLI's process exit killed it mid-flush and the client read a bare EOF
/// for a committed write (#245). The wait is for the flush, not for the client:
/// a connection that outlives the deadline is a reader parked on an empty queue
/// (see [`SHUTDOWN_DRAIN_DEADLINE`]), and abandoning it is announced rather
/// than silent because "nothing was lost" is an inference, not an observation.
pub(super) fn drain_connections(mut conns: Vec<thread::JoinHandle<()>>, logger: &dyn Logger) {
    let deadline = Instant::now() + SHUTDOWN_DRAIN_DEADLINE;
    loop {
        reap_finished(&mut conns);
        if conns.is_empty() {
            return;
        }
        if Instant::now() >= deadline {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    logger.log(
        "daemon",
        &format!(
            "exiting with {} client connection(s) still open after {:?}; \
             a response may not have reached its client",
            conns.len(),
            SHUTDOWN_DRAIN_DEADLINE
        ),
    );
}
