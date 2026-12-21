//! The cancel policy, and that both platforms go through it.

use std::time::Duration;

#[cfg(windows)]
use interprocess::local_socket::prelude::*;

use super::*;
#[cfg(windows)]
use crate::daemon::socket::{bind, connect_stream};
#[cfg(windows)]
use crate::daemon::tests::client_test_socket;

/// The Windows watchdog cancels I/O the connection threads cannot interrupt
/// themselves. Cancelling the *send* handle the moment shutdown is set aborts
/// a flush of an already-committed response — the platform-specific half of
/// the same lost-response bug. Writes are cut only after the drain grace, or
/// on the pre-existing idle / stuck-write conditions. Reads are not free to
/// go first either, because both cancels land on one handle; that half is
/// `a_shutdown_read_cancel_waits_for_the_write_it_would_take_with_it`.
#[test]
fn shutdown_alone_does_not_cancel_an_in_flight_write() {
    let now = Instant::now();
    let just_now = Some(now - Duration::from_millis(1));
    assert!(
        !send_cancel_due(just_now, false, false, now),
        "a fresh shutdown must let a committed response finish flushing"
    );
    assert!(
        send_cancel_due(Some(now - CLIENT_SEND_TIMEOUT), false, false, now),
        "the drain grace is bounded, not unlimited"
    );
    assert!(
        send_cancel_due(None, true, false, now),
        "an idle client is still cut without waiting for shutdown"
    );
    assert!(
        send_cancel_due(None, false, true, now),
        "a stuck write is still cut without waiting for shutdown"
    );
}

/// The other half of that restraint, and the one that was missing.
///
/// `send_cancel_due` guarded the *send* handle, but on Windows the read and
/// the write are the same handle, so the read-cancel above it was cutting
/// committed responses on `stopping` alone — within one 100 ms tick, five
/// seconds before the drain grace it was supposed to honour. The predicate
/// only means something if the read waits too.
#[test]
fn a_shutdown_read_cancel_waits_for_the_write_it_would_take_with_it() {
    assert!(
        !recv_cancel_due(true, true, false),
        "a teardown that would abort an in-flight write must wait: the frame \
         on the wire may be a response whose transaction already committed, \
         and the client cannot tell a truncated one from a failure"
    );
    assert!(
        recv_cancel_due(true, false, false),
        "with no write in flight the cancel costs nothing and must not be \
         delayed — this is the common case, and the teardown bound depends \
         on it firing on the next tick"
    );
    assert!(
        recv_cancel_due(true, true, true),
        "once the write has forfeited its grace (idle, stuck, or the drain \
         window elapsed) the read goes with it, so the wait is bounded by \
         CLIENT_SEND_TIMEOUT rather than open-ended"
    );
    assert!(
        !recv_cancel_due(false, false, true),
        "nothing wants teardown, so nothing is cancelled — `may_cut_write` \
         widens when the read may go, never why"
    );
}

/// The read-cancel must reach `CancelIoEx` through [`recv_cancel_due`], not
/// past it.
///
/// Dropping the gate and calling `recv_teardown_due` straight — the shape
/// this replaces — leaves every test green; `-D warnings` does catch it,
/// but only on Windows and only as "function is never used", which says
/// nothing about the committed response that just went missing. One line of
/// source scan buys the real sentence, in the idiom
/// `both_platform_teardown_paths_consult_the_shared_policy` already uses.
#[test]
fn the_watchdog_cancels_the_read_only_through_the_shared_gate() {
    let production = include_str!("../watchdog.rs");
    let watchdog = production
        .split_once("fn start_connection_watchdog(")
        .expect("the Windows watchdog is still called that")
        .1
        .split_once("\nfn ")
        .map_or("", |(body, _)| body);

    let gate = watchdog
        .find("recv_cancel_due(")
        .expect("the watchdog must ask `recv_cancel_due` before cancelling the read");
    let cancel = watchdog
        .find("cancel_io(recv_handle)")
        .expect("the watchdog still cancels the read somewhere");
    assert!(
        gate < cancel,
        "the read-cancel must be gated by `recv_cancel_due`, not merely \
         preceded by it: on Windows that one syscall aborts the in-flight \
         write too, so cancelling on `stopping` alone discards a response \
         whose transaction already committed"
    );
}

/// The premise the whole cancel policy rests on, asserted rather than
/// assumed: on Windows `Stream::split()` does not hand back two handles.
///
/// interprocess 2.4.2 splits by `(self.raw.refclone(), self.raw)` and both
/// halves answer `self.raw.get().as_handle()`, so one `CancelIoEx` reaches
/// reads and writes alike. Every line of [`recv_cancel_due`] is reasoning
/// about that. If a future version ever duplicates the handle for real, the
/// gate becomes an unnecessary delay on shutdown and this fails to say so —
/// which is the only warning a dependency changing underneath a comment
/// will ever give.
#[cfg(windows)]
#[test]
fn handle_identity_is_what_the_cancel_policy_assumes() {
    use std::os::windows::io::{AsHandle, AsRawHandle};

    let socket = client_test_socket("handle-identity");
    let listener = bind(&socket).expect("bind");
    let client = thread::spawn({
        let socket = socket.clone();
        move || connect_stream(&socket).expect("connect")
    });
    let stream = listener.accept().expect("accept");
    let (recv, send) = stream.split();
    let RecvHalf::NamedPipe(recv) = &recv;
    let SendHalf::NamedPipe(send) = &send;

    assert_eq!(
        recv.as_handle().as_raw_handle() as usize,
        send.as_handle().as_raw_handle() as usize,
        "the two halves report one handle, which is why cancelling the read \
         cancels the write — if this ever stops holding, `recv_cancel_due` \
         is holding shutdown back for nothing"
    );
    drop(client.join().expect("client thread"));
}

/// The shared policy behind the Unix reader's poll arm and the Windows
/// watchdog's read-cancel. Each reason has to stand on its own: the defect
/// this replaces was `shutdown || idle` written out inline in both places,
/// where a dead writer was no reason at all.
#[test]
fn each_reason_to_stop_waiting_for_the_client_stands_alone() {
    assert!(
        !recv_teardown_due(false, false, false),
        "a healthy connection keeps waiting for its client's next request"
    );
    assert!(
        recv_teardown_due(true, false, false),
        "shutdown still ends the wait immediately"
    );
    assert!(
        recv_teardown_due(false, true, false),
        "the idle deadline still ends the wait"
    );
    assert!(
        recv_teardown_due(false, false, true),
        "a failed write ends the wait on its own: the client is parked on a \
         truncated frame and will never send the request that would reveal \
         the closed channel"
    );
}

/// A policy nobody consults is not a fix. The defect this branch closes was
/// `shutdown || idle` written out inline in two places — the Unix reader's
/// poll arm and the Windows watchdog's read-cancel — and the failure mode of
/// a one-line fix to a duplicated condition is that it lands on one platform
/// and the other's CI stays green over the hole. `#[cfg(windows)]` means a
/// Linux build cannot even see the watchdog, so `dead_code` only catches
/// losing *both* callers; nothing but this notices losing one.
///
/// Read off the sources themselves rather than restated, in the same shape as
/// the `dispatch/tests.rs` guards: the call sites are the real thing, so the test
/// asks them instead of a hand-copied list.
#[test]
fn both_platform_teardown_paths_consult_the_shared_policy() {
    const CALL: &str = "recv_teardown_due(";
    let production = concat!(
        include_str!("../watchdog.rs"),
        include_str!("../connection.rs")
    );

    let mut sites: Vec<(&str, &str)> = Vec::new();
    let mut at = 0;
    while let Some(offset) = production[at..].find(CALL) {
        let start = at + offset;
        at = start + CALL.len();
        if production[..start].ends_with("fn ") {
            continue; // the definition, not a call.
        }
        let mut depth = 1usize;
        let end = production[at..]
            .char_indices()
            .find_map(|(i, c)| {
                match c {
                    '(' => depth += 1,
                    ')' => depth -= 1,
                    _ => {}
                }
                (depth == 0).then_some(at + i)
            })
            .expect("a call's argument list is parenthesis-balanced");
        // Nearest preceding `fn` line, indentation and visibility allowed:
        // matching only column-0 `fn` would walk past a call that moved into
        // an `impl` block and pin it on the previous top-level function —
        // a guard that names the wrong caller instead of failing.
        let enclosing = production[..start]
            .lines()
            .rev()
            .find_map(|line| {
                let head = line.trim_start();
                let head = head.strip_prefix("pub").map_or(head, |rest| {
                    rest.split_once(')')
                        .map_or(rest, |(_, after)| after)
                        .trim_start()
                });
                head.strip_prefix("fn ")
            })
            .map(|rest| {
                &rest[..rest
                    .find(['<', '('])
                    .expect("a fn signature is followed by its generics or parameters")]
            })
            .expect("every call sits inside a fn");
        sites.push((enclosing, &production[at..end]));
    }

    assert_eq!(
        sites.iter().map(|(f, _)| *f).collect::<Vec<_>>(),
        ["start_connection_watchdog", "handle_conn"],
        "both the Windows watchdog and the reader's poll arm must decide \
         through the shared policy, not re-spell it inline"
    );
    for (caller, args) in &sites {
        let signal = args
            .split(',')
            .map(str::trim)
            .find(|arg| arg.contains("write_failed"))
            .unwrap_or_else(|| {
                panic!(
                    "{caller} passes {args:?}: the dead-writer signal must reach \
                     the policy, or that platform still waits out the idle deadline"
                )
            });
        assert!(
            !signal.starts_with('!'),
            "{caller} passes {signal:?}: a negated signal tells the policy the \
             writer is healthy at exactly the moment it has died"
        );
    }
}
