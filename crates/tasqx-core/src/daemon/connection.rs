//! One admitted connection, from its first frame to its last.

use std::io::{self, BufReader};
use std::panic::{self, AssertUnwindSafe};
use std::sync::atomic::Ordering;
use std::sync::{mpsc, Arc};
#[cfg(unix)]
use std::time::Duration;
use std::time::Instant;

use interprocess::local_socket::prelude::*;
use interprocess::local_socket::Stream;
use serde_json::{json, Map, Value};

use super::admission::ClientPermit;
use super::conn_state::ConnectionIoState;
#[cfg(unix)]
use super::conn_state::CLIENT_SEND_TIMEOUT;
use super::envelopes::{
    internal_error_envelope, recompute_refusal_envelope, unavailable_envelope, SHUTTING_DOWN,
};
use super::events::pump;
use super::frame::{read_frame_capped, MAX_FRAME_BYTES};
use super::hub::OUT_QUEUE_CAP;
use super::shared::{report_fatal, Shared};
use super::watchdog::recv_teardown_due;
#[cfg(windows)]
use super::watchdog::start_connection_watchdog;

#[cfg(unix)]
const CLIENT_IO_POLL_TIMEOUT: Duration = Duration::from_secs(30);

/// One connection: a reader loop (this thread) + a writer thread draining a
/// single channel, so responses and pushes never interleave.
pub(super) fn handle_conn(stream: Stream, sh: Shared, _permit: ClientPermit) {
    // The accept loop's listener is nonblocking, and BSD-derived kernels
    // (macOS) hand every accepted socket the listener's O_NONBLOCK flag —
    // Linux does not, and interprocess's `Accept` mode only ever sets the
    // flag on accepted streams, never clears it. A stream left nonblocking
    // turns both SO_* timeouts below into no-ops and the first reply larger
    // than the socket buffer (8 KiB on macOS) into a mid-frame WouldBlock
    // that kills the writer thread, leaving the client hanging on a truncated
    // frame. Restore the blocking contract explicitly instead of assuming the
    // platform did. (The dead writer no longer strands the *connection* until
    // the idle deadline — `recv_teardown_due` below ends it at the next poll —
    // but the truncated reply is still a reply the client never gets.)
    #[cfg(unix)]
    if stream.set_nonblocking(false).is_err()
        || stream
            .set_recv_timeout(Some(CLIENT_IO_POLL_TIMEOUT))
            .is_err()
        || stream.set_send_timeout(Some(CLIENT_SEND_TIMEOUT)).is_err()
    {
        return;
    }
    let (recv, send) = stream.split();
    let io_state = Arc::new(ConnectionIoState::new());
    #[cfg(windows)]
    let watchdog = start_connection_watchdog(&recv, &send, &sh.shutdown, &io_state);
    // Bounded queue: a subscriber that stops reading can't grow memory without
    // bound (see OUT_QUEUE_CAP). Responses use the blocking `send` (only ever
    // stalls this one connection); broadcasts use non-blocking `try_send`.
    let (out_tx, out_rx) = mpsc::sync_channel::<String>(OUT_QUEUE_CAP);

    // Why the writer must not consult `sh.shutdown`, and why only one of its two
    // exits is reported back through the connection's state: see [`writer_loop`].
    // The spawn goes through `io_state` rather than a cloned local so the writer
    // cannot end up reporting into a state nobody reads — see [`spawn_writer`].
    //
    // [`spawn_writer`]: ConnectionIoState::spawn_writer
    let writer = io_state.spawn_writer(send, out_rx);

    let mut sub_id: Option<u64> = None;
    let mut reader = BufReader::new(recv);
    let mut line = String::new();
    let mut frame_bytes = Vec::new();
    loop {
        line.clear();
        match read_frame_capped(&mut reader, &mut frame_bytes, &mut line, MAX_FRAME_BYTES) {
            Ok(0) => break, // EOF: client closed.
            Ok(_) => {
                io_state.record_activity();
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                // Observe shutdown *before* dispatching, not only on a read
                // timeout further down. Otherwise a request that arrived after
                // Ctrl-C is still committed to SQLite while the daemon is
                // winding down, and the client can no longer tell "applied" from
                // "not applied". Refusing up front makes the answer true: this
                // request did not run, retry against the next daemon.
                if sh.shutdown.load(Ordering::Relaxed) {
                    let refusal = unavailable_envelope(SHUTTING_DOWN);
                    // Queued, not written here: the writer owns the send half.
                    // It drains what is already queued before exiting, so this
                    // frame still reaches the socket. A send error only means
                    // the client is already gone — we are closing regardless.
                    let _ = out_tx.send(format!("{refusal}\n"));
                    break;
                }
                // `subscribe` is a transport-level verb, not a core method: it
                // registers this connection for pushes and acks.
                if let Some(ack) = try_subscribe(trimmed, &sh, &out_tx, &mut sub_id) {
                    if out_tx.send(ack).is_err() {
                        break;
                    }
                    continue;
                }
                // `tokens.recompute` parses transcripts, which must never
                // happen under the daemon's global engine lock (one hung
                // `open()` would wedge every client) — refused HERE, before
                // the lock is even taken, naming the in-process invocation
                // (D50 Decision 3).
                if let Some(refusal) = recompute_refusal_envelope(trimmed) {
                    let out = format!("{refusal}\n");
                    if out_tx.send(out).is_err() {
                        break;
                    }
                    continue;
                }
                let (resp, may_have_written) = answer(&sh, trimmed);
                let out = format!("{}\n", serde_json::to_string(&resp).unwrap_or_default());
                if out_tx.send(out).is_err() {
                    break;
                }
                // Low-latency push for a write we just committed. Every request
                // that took the engine pumps, reads included: the shared
                // watermark makes a pump that finds no new rows a no-op, so a
                // read classifier would only be a second verb table to keep in
                // step with `dispatch::PARAMS`. One that did not take it does not
                // wait for it here either (D379): what somebody else wrote is for
                // their pump, or for the poller.
                let pumped = if may_have_written { pump(&sh) } else { Ok(()) };
                if let Err(e) = pumped {
                    report_fatal(&sh, "event pump", &e);
                    break;
                }
            }
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
                ) =>
            {
                // The one moment a reader parked in a read gets to look at
                // anything — so it is where a dead writer has to be noticed.
                // This arm is NOT Unix-only despite the recv timeout that names
                // it being `#[cfg(unix)]`: on Windows the watchdog's
                // `CancelIoEx` completes the pending read with
                // `ERROR_OPERATION_ABORTED`, which Rust maps to `TimedOut`, so
                // the cancel lands right here and this `break` is what actually
                // ends the connection on that platform too. The `Ok(_)` arm
                // above would notice the dead writer as well, when its
                // `out_tx.send` hit the closed channel — but only if the client
                // sends another request, and it is stuck on the frame the failed
                // write truncated.
                let stopping = sh.shutdown.load(Ordering::Relaxed);
                if recv_teardown_due(
                    stopping,
                    io_state.idle(Instant::now()),
                    io_state.write_failed(),
                ) {
                    // A teardown that shutdown caused must not end in a bare
                    // EOF. On Windows the watchdog's cancel can beat the
                    // client's frame to this arm, so a request already on the
                    // wire was never read — without a parting refusal the
                    // client cannot tell "not applied, retry" from "applied
                    // and the answer was lost", which is the distinction D5's
                    // envelope exists to keep (the #58 flake, and 3 of #245's
                    // 130 hand-driven rounds). Suppressed for subscribers:
                    // `watch` already treats the close itself as the message
                    // ("daemon closed the connection", exit 1), and a stray
                    // refusal frame would reach its renderer instead.
                    if stopping && sub_id.is_none() {
                        let refusal = unavailable_envelope(SHUTTING_DOWN);
                        let _ = out_tx.send(format!("{refusal}\n"));
                    }
                    break;
                }
            }
            Err(_) => break,
        }
    }

    if let Some(id) = sub_id {
        sh.hub.unregister(id);
    }
    drop(out_tx); // closes the channel → writer thread exits.
    let _ = writer.join();
    io_state.done.store(true, Ordering::Release);
    #[cfg(windows)]
    let _ = watchdog.join();
}

/// Answer one request, and say whether it took the engine.
///
/// Lock ONLY around dispatch; never across the socket write, nor while a file of
/// a memory doc is waited for (D357, D370). A panic inside dispatch is caught and
/// turned into a per-client `internal` error: it must never take down the daemon
/// (and the poison-recovering lock keeps a mid-panic guard drop from wedging
/// every other client). A line the engine logs while it holds the lock (the Codex
/// parser, say) is delivered once the guard is gone (D281).
fn answer(sh: &Shared, line: &str) -> (Value, bool) {
    crate::log::deferred(|| {
        panic::catch_unwind(AssertUnwindSafe(|| sh.answer(line)))
            .unwrap_or_else(|_| (internal_error_envelope(line), true))
    })
}

/// If `line` is a `subscribe` request, register the connection and return an
/// ack envelope line; otherwise `None`. With `sync` it is told of each sync too
/// (D379), which the ack repeats: an older daemon does not.
pub(super) fn try_subscribe(
    line: &str,
    sh: &Shared,
    out_tx: &mpsc::SyncSender<String>,
    sub_id: &mut Option<u64>,
) -> Option<String> {
    let v: Value = serde_json::from_str(line).ok()?;
    if v.get("method").and_then(Value::as_str) != Some("subscribe") {
        return None;
    }
    let registered = *sub_id.get_or_insert_with(|| sh.hub.register(out_tx.clone()));
    let mut result = json!({ "subscribed": true });
    if v.pointer("/params/sync") == Some(&Value::Bool(true)) {
        sh.hub.tell_of_syncs(registered);
        result["sync"] = json!(true);
    }
    let id = v.get("id").cloned().unwrap_or(Value::Null);
    let mut m = Map::new();
    m.insert("tasqx".into(), json!(crate::API_VERSION));
    if !id.is_null() {
        m.insert("id".into(), id);
    }
    m.insert("ok".into(), json!(true));
    m.insert("result".into(), result);
    Some(format!("{}\n", Value::Object(m)))
}

#[cfg(test)]
mod tests;
