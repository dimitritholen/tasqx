//! When a connection stops waiting for its client, and the Windows thread that
//! cuts I/O a named pipe cannot time out.

#[cfg(windows)]
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(windows)]
use std::sync::Arc;
#[cfg(windows)]
use std::thread;
#[cfg(windows)]
use std::time::Duration;
#[cfg(any(windows, test))]
use std::time::Instant;

#[cfg(windows)]
use interprocess::local_socket::{RecvHalf, SendHalf};

#[cfg(windows)]
use super::conn_state::ConnectionIoState;
#[cfg(any(windows, test))]
use super::conn_state::CLIENT_SEND_TIMEOUT;

#[cfg(windows)]
const CLIENT_WATCHDOG_INTERVAL: Duration = Duration::from_millis(100);

/// The thread that cuts a connection's blocked I/O on Windows, where a named
/// pipe has no timeouts of its own. It ends when the connection sets `done`.
#[cfg(windows)]
pub(super) fn start_connection_watchdog(
    recv: &RecvHalf,
    send: &SendHalf,
    shutdown: &Arc<AtomicBool>,
    state: &Arc<ConnectionIoState>,
) -> thread::JoinHandle<()> {
    use std::os::windows::io::{AsHandle, AsRawHandle};

    let RecvHalf::NamedPipe(recv) = recv;
    let SendHalf::NamedPipe(send) = send;
    let recv_handle = recv.as_handle().as_raw_handle() as usize;
    let send_handle = send.as_handle().as_raw_handle() as usize;
    let shutdown = shutdown.clone();
    let state = state.clone();
    crate::log::spawn(move || {
        let mut shutdown_since: Option<Instant> = None;
        while !state.done.load(Ordering::Acquire) {
            let now = Instant::now();
            let stopping = shutdown.load(Ordering::Relaxed);
            if stopping && shutdown_since.is_none() {
                shutdown_since = Some(now);
            }
            let idle = state.idle(now);
            // Whether the *write* may be cut. Asked first because on this
            // platform it also governs the read: see below.
            let may_cut_write =
                send_cancel_due(shutdown_since, idle, state.write_timed_out(now), now);
            // Cancelling the *read* is what unblocks the reader loop so the
            // connection can wind down at all, and an aborted read destroys
            // nothing: the request it was waiting for was never dispatched.
            // Windows has no `SO_RCVTIMEO` equivalent for named pipes — the
            // `set_recv_timeout` call in `handle_conn` is `#[cfg(unix)]` — so a
            // blocked read here ends only when the peer does something (closing
            // its end raises `ERROR_BROKEN_PIPE`) or when we cancel it. A client
            // parked on a truncated frame does neither, which is why the
            // dead-writer case has to be part of the condition on this side too
            // and not merely in the reader's timeout arm.
            if recv_cancel_due(
                recv_teardown_due(stopping, idle, state.write_failed()),
                state.write_in_flight(),
                may_cut_write,
            ) {
                cancel_io(recv_handle);
            }
            // A write is the opposite. Cancelling it mid-flush throws away a
            // response whose transaction already committed — the same
            // lost-response bug the writer's old pre-write shutdown check had,
            // reintroduced one layer down. Shutdown therefore only cancels
            // writes after the drain grace, while an idle client or a stuck
            // write is still cut immediately.
            //
            // This second call is now the only one that can end a write, which
            // is what makes the sentence above true rather than merely
            // intended: `recv_cancel_due` gates the read-cancel on the same
            // answer, because both cancels land on the same handle.
            //
            // A *failed* write is deliberately absent from this condition.
            // [`ConnectionIoState::write_failed`] is set only after
            // [`ConnectionIoState::end_write`], so whenever it is true there is
            // no in-flight write left on this handle for `CancelIoEx` to abort:
            // adding it would buy nothing and would widen a predicate whose
            // entire job is restraint about committed responses.
            if may_cut_write {
                cancel_io(send_handle);
            }
            thread::sleep(CLIENT_WATCHDOG_INTERVAL);
        }
    })
}

/// Whether the connection watchdog may cancel an in-flight *write*.
///
/// Compiled under `test` on every platform on purpose: the Windows watchdog is
/// its only caller, but the policy it encodes — shutdown alone must not abort a
/// committed response — is exactly the thing that silently regresses, and it has
/// to stay assertable on the platforms that cannot run the watchdog at all.
///
/// The shutdown grace is [`CLIENT_SEND_TIMEOUT`] rather than a constant of its
/// own so both platforms answer to one bound: a healthy client drains in
/// microseconds (the read is cancelled immediately, which ends the reader loop,
/// drops `out_tx` and lets the writer finish), and a client that has stopped
/// reading is cut at the same 5 s deadline Unix `SO_SNDTIMEO` would impose.
#[cfg(any(windows, test))]
fn send_cancel_due(
    shutdown_since: Option<Instant>,
    idle: bool,
    write_timed_out: bool,
    now: Instant,
) -> bool {
    idle || write_timed_out
        || shutdown_since.is_some_and(|since| now.duration_since(since) >= CLIENT_SEND_TIMEOUT)
}

/// Whether the watchdog may cancel the blocked *read* right now.
///
/// This exists because on Windows a cancel cannot be aimed. `Stream::split()`
/// hands back two halves that share one `RawPipeStream` — interprocess 2.4.2
/// `os/windows/named_pipe/stream/impl.rs:35` is `(self.raw.refclone(),
/// self.raw)`, and `as_handle` returns `self.raw.get().as_handle()` for both —
/// so `recv_handle` and `send_handle` are the same value, and
/// `CancelIoEx(h, NULL)` aborts every pending operation on it, reads and writes
/// alike. `handle_identity_is_what_the_cancel_policy_assumes` pins that.
///
/// So the read-cancel was quietly cancelling writes too, and the restraint
/// [`send_cancel_due`] exists to enforce — shutdown alone must not abort a
/// response whose transaction already committed — was unreachable on the only
/// platform that runs it. Ctrl-C set the flag; within one
/// [`CLIENT_WATCHDOG_INTERVAL`] tick the read-cancel fired on `stopping` alone
/// and took the in-flight `WriteFile` with it, and the client read a truncated
/// frame for a mutation that had landed. That is precisely the "applied" versus
/// "not applied" distinction the shutdown refusal envelope is built to keep.
///
/// The fix is not to hesitate about tearing down — it is to wait for the one
/// moment when cancelling costs nothing. A write in flight is the only thing on
/// this handle worth protecting, so the read-cancel holds until either there is
/// no write in flight (the common case: a healthy client's write completes in
/// microseconds, so this is the very next tick) or the write has forfeited its
/// grace anyway, which is exactly what `may_cut_write` already decides. The
/// wait is therefore bounded by [`CLIENT_SEND_TIMEOUT`], not open-ended: a
/// stuck write is cut at 5 s and the read goes with it.
#[cfg(any(windows, test))]
fn recv_cancel_due(want_teardown: bool, write_in_flight: bool, may_cut_write: bool) -> bool {
    want_teardown && (!write_in_flight || may_cut_write)
}

/// Whether this connection should stop waiting for the client to send anything.
///
/// The two platforms reach this policy through different machinery, so it lives
/// in one function rather than twice. Both used to spell the condition out
/// inline as `shutdown || idle`, in two places that have to agree — which is
/// exactly the shape that gets fixed on one platform only.
///
/// The machinery differs, but the *arm* does not. On Unix a reader parked in a
/// read wakes on the `CLIENT_IO_POLL_TIMEOUT` recv timeout and asks this
/// question directly. On Windows there is no recv timeout at all (the
/// `set_recv_timeout` call in `handle_conn` is `#[cfg(unix)]`), so the watchdog
/// asks it first and cancels the blocked read; `CancelIoEx` completes that read
/// with `ERROR_OPERATION_ABORTED`, which Rust maps to
/// `io::ErrorKind::TimedOut` — so it surfaces in the very same timeout arm,
/// which asks again and breaks. Windows therefore consults this function twice
/// per teardown, and that reader arm is load-bearing on both platforms rather
/// than being the Unix half of anything.
///
/// `write_failed` is the third reason and the least obvious one. The other two
/// are about *us* being finished with the client; this one is about the client
/// being unable to tell us anything ever again. Its writer thread died mid-frame
/// (`SO_SNDTIMEO` on Unix, a watchdog `CancelIoEx` on Windows), so the client is
/// parked reading a truncated line and will not send the next request. The
/// reader would notice the closed channel on its own — but only on its next
/// `out_tx.send`, and that needs a request the client is no longer in a position
/// to send. Without this reason the wait therefore runs to
/// `CLIENT_IDLE_TIMEOUT`: 15 minutes of a held admission slot, a registered
/// subscription, and silence at the client.
pub(super) fn recv_teardown_due(shutting_down: bool, idle: bool, write_failed: bool) -> bool {
    shutting_down || idle || write_failed
}

#[cfg(windows)]
pub(super) fn cancel_io(raw_handle: usize) {
    use windows_sys::Win32::Foundation::HANDLE;
    use windows_sys::Win32::System::IO::CancelIoEx;

    // SAFETY: the handle outlives every call made with it. A daemon connection
    // owns its handle until its watchdog joins. A client `Conn` owns its handle
    // for as long as its reply ticket is armed, because `Conn::request_as` drops
    // the ticket before it returns, and the ticket's drop takes the watchdog's
    // lock, which every cancel holds. A null OVERLAPPED pointer asks Windows to
    // cancel every pending operation on the handle.
    let _ = unsafe { CancelIoEx(raw_handle as HANDLE, std::ptr::null()) };
}

#[cfg(test)]
mod tests;
