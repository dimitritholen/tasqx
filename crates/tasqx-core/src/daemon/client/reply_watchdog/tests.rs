//! The cancel reaches I/O that starts late.

use std::sync::mpsc;
use std::thread;

use interprocess::local_socket::prelude::*;
use interprocess::local_socket::RecvHalf;

use super::*;
use crate::daemon::client::reply_watchdog;
use crate::daemon::socket::{bind, connect_stream};
use crate::daemon::tests::client_test_socket;

/// The watchdog's cancel is sticky: a read that starts after the deadline
/// already passed, and after the first cancel found nothing to cancel, is
/// still cancelled while the ticket stays armed.
#[cfg(windows)]
#[test]
fn an_expired_ticket_cancels_io_that_starts_after_its_first_cancel() {
    use std::io::Read;
    use std::os::windows::io::{AsHandle, AsRawHandle};

    let socket = client_test_socket("sticky-cancel");
    let listener = bind(&socket).expect("bind");
    let client = connect_stream(&socket).expect("connect");
    let _server = listener.accept().expect("accept");
    let (mut recv, _send) = client.split();
    let handle = {
        let RecvHalf::NamedPipe(r) = &recv;
        r.as_handle().as_raw_handle() as usize
    };
    let ticket = reply_watchdog::arm(handle, Instant::now()).expect("watchdog");
    thread::sleep(Duration::from_millis(150));
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut byte = [0u8; 1];
        let outcome = recv.read(&mut byte).map_err(|e| e.kind());
        drop(ticket);
        let _ = tx.send(outcome);
    });
    assert!(
        matches!(rx.recv_timeout(Duration::from_secs(3)), Ok(Err(_))),
        "a read started after the first cancel must still be cancelled"
    );
}
