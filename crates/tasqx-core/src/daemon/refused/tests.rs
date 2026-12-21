//! A refused client can read why, and none is kept too long.

use std::io::{BufRead, BufReader};
use std::thread;

use super::*;
use crate::daemon::socket::{bind, cleanup, connect_stream};
use crate::daemon::tests::client_test_socket;

/// #163, the daemon's half, with a client that has none of [`Conn`]'s
/// care: it sends a long request after it was refused, and only then reads.
#[test]
fn a_refused_client_can_finish_sending_and_then_read_why() {
    let socket = client_test_socket("refused-hold");
    let listener = bind(&socket).expect("bind");
    let mut client = connect_stream(&socket).expect("connect");
    let mut refused = RefusedClients::default();
    let start = Instant::now();
    refused.refuse(listener.accept().expect("accept"), start);
    refused.drain(start);

    let script = thread::spawn(move || -> io::Result<String> {
        client.write_all(&vec![b'x'; 256 * 1024])?;
        client.write_all(b"\n")?;
        let mut line = String::new();
        BufReader::new(client).read_line(&mut line)?;
        Ok(line)
    });
    while !script.is_finished() && start.elapsed() < Duration::from_secs(20) {
        refused.drain(start);
        thread::sleep(Duration::from_millis(1));
    }
    assert!(script.is_finished(), "the refused client is still sending");
    let line = script.join().unwrap().expect("send, then read");
    assert!(line.contains("client limit"), "{line}");

    refused.drain(start + REFUSED_HOLD);
    assert!(refused.held.is_empty(), "the hold ends at its deadline");
    cleanup(&socket);
}

/// Whether the other end of `client` is closed, asked without reading: a
/// pipe waiting in interprocess's linger pool still takes the byte.
fn peer_closed(client: &mut Stream) -> bool {
    client.write_all(b"x").is_err()
}

/// A refusal nobody reads still ends with the hold, and the daemon's own
/// end does too. On Windows a plain drop hands an unread pipe to a pool
/// that waits for the client without a limit.
#[test]
fn an_unread_refusal_does_not_outlive_its_hold_or_the_daemon() {
    let socket = client_test_socket("refused-unread");
    let listener = bind(&socket).expect("bind");
    let mut refused = RefusedClients::default();
    let now = Instant::now();
    let refuse = |refused: &mut RefusedClients| {
        let client = connect_stream(&socket).expect("connect");
        refused.refuse(listener.accept().expect("accept"), now);
        client
    };

    let mut expired = refuse(&mut refused);
    refused.drain(now + REFUSED_HOLD);
    assert!(peer_closed(&mut expired), "expired, but still open");

    let mut left = refuse(&mut refused);
    drop(refused);
    assert!(peer_closed(&mut left), "the daemon left, but it is open");
    cleanup(&socket);
}

#[test]
fn one_pass_discards_a_bounded_amount_from_a_client() {
    let mut endless = io::repeat(b'x').take(1 << 30);
    assert!(!discard_input(&mut endless), "it is still sending");
    let taken = (1 << 30) - endless.limit();
    assert!(taken <= 16 * 1024, "one pass took {taken} bytes");
}

#[test]
fn refused_connections_are_held_up_to_a_bound() {
    let socket = client_test_socket("refused-bound");
    let listener = bind(&socket).expect("bind");
    let mut refused = RefusedClients::default();
    let now = Instant::now();
    let mut clients = Vec::new();
    for _ in 0..=MAX_REFUSED_HELD {
        clients.push(connect_stream(&socket).expect("connect"));
        refused.refuse(listener.accept().expect("accept"), now);
    }
    assert_eq!(refused.held.len(), MAX_REFUSED_HELD);
    assert!(peer_closed(&mut clients[0]), "evicted, but still open");
    assert!(!peer_closed(&mut clients[1]), "the rest are kept");
    cleanup(&socket);
}
