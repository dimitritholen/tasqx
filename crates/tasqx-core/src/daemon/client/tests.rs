//! Connecting, waiting for a push, and hanging up.

#[cfg(windows)]
use std::sync::mpsc;
#[cfg(windows)]
use std::thread;

use serde_json::json;

use super::*;
#[cfg(windows)]
use crate::daemon::socket::{bind, connect_stream};
use crate::daemon::stand_in::scripted_daemon;
use crate::daemon::tests::{client_test_socket, with_deadline};

/// A dropped [`Conn`] reaches the server as EOF even while interprocess's
/// linger pool is stuck, which is what frees the daemon's admission slot.
///
/// The pool is stalled on purpose first: a server end that wrote a line its
/// client never reads is dirty at drop (the local-socket flush is a no-op on
/// Windows), so the pool's `FlushFileBuffers` on it waits for that client.
/// Before the `Drop for Conn` a dropped client queued behind it, and on CI
/// the probe connection of `wait_until_serving` kept one of the 64 slots
/// for as long as the excess-clients test ran (#1168).
#[cfg(windows)]
#[test]
fn a_dropped_client_reaches_the_server_as_eof_while_the_linger_pool_is_stuck() {
    let stall_socket = client_test_socket("linger-stall");
    let stall_listener = bind(&stall_socket).expect("bind");
    let unread_client = thread::spawn({
        let socket = stall_socket.clone();
        move || connect_stream(&socket).expect("connect")
    });
    let mut stalled = stall_listener.accept().expect("accept");
    let unread_client = unread_client.join().expect("client thread");
    writeln!(stalled, "never read").expect("write");
    drop(stalled);

    let socket = client_test_socket("linger-bypass");
    let listener = bind(&socket).expect("bind");
    let client = thread::spawn({
        let socket = socket.clone();
        move || {
            let mut conn = try_connect(&socket).expect("connect");
            conn.send_line("ping").expect("send");
            conn.read_line().expect("read").expect("an answer");
        }
    });
    let mut server = BufReader::new(listener.accept().expect("accept"));
    let mut line = String::new();
    server.read_line(&mut line).expect("the request");
    writeln!(server.get_mut(), "pong").expect("answer");
    client.join().expect("client thread");

    let (eof_tx, eof_rx) = mpsc::channel();
    thread::spawn(move || {
        line.clear();
        let _ = eof_tx.send(server.read_line(&mut line).map_err(|e| e.kind()));
    });
    let eof = eof_rx.recv_timeout(Duration::from_secs(5));
    // Unstalls the pool for every other test in this binary.
    drop(unread_client);
    assert_eq!(
        eof,
        Ok(Ok(0)),
        "the dropped client's pipe must close at drop, not wait in the linger pool"
    );
}

/// A push that starts and never ends is not a quiet daemon. The wait for one
/// to start has no limit, the rest of it has the reply deadline, and past
/// that the connection is spent: the next frame's start is lost.
#[test]
fn a_push_that_stops_half_way_ends_at_the_deadline() {
    let socket = client_test_socket("half-push");
    let server = scripted_daemon(&socket, 1, |_, _| {
        Some(vec![
            json!({ "ok": true }),
            json!({ "event": "task.changed" }),
            json!(r#"{"event":"task.cha"#),
        ])
    })
    .expect("bind");
    let (whole, half, again, took) = with_deadline("half a push", move || {
        let mut conn = try_connect(&socket).expect("connect");
        conn.subscribe().expect("subscribe");
        conn.reply_deadline = Some(Duration::from_millis(200));
        let whole = matches!(conn.next_frame(), Ok(Some(Frame::Event(_))));
        let started = Instant::now();
        assert!(conn.wait_frame(Duration::from_secs(4)).expect("wait"));
        let half = conn.next_frame().err().map(|e| e.kind());
        let took = started.elapsed();
        (whole, half, conn.wait_frame(Duration::ZERO).is_err(), took)
    });
    server.join().expect("server thread");
    assert!(whole, "a whole push is read as before");
    assert_eq!(half, Some(io::ErrorKind::TimedOut));
    assert!(again, "the connection is spent");
    assert!(took >= Duration::from_millis(200) && took < Duration::from_secs(2));
}

/// A wait that runs out says so and costs nothing: the connection still
/// answers, a push that came later is still read whole, and the end of the
/// connection ends a wait at once.
#[test]
fn a_wait_for_a_push_ends_on_time_and_leaves_the_connection_usable() {
    let socket = client_test_socket("wait-frame");
    let server = scripted_daemon(&socket, 1, |_, request| match request["method"].as_str() {
        Some("task.list") => Some(vec![
            json!({ "ok": true, "result": 1 }),
            json!({ "event": "task.changed", "data": { "op": "add" } }),
        ]),
        _ => None,
    })
    .expect("bind");
    with_deadline("wait_frame", {
        move || {
            let mut conn = try_connect(&socket).expect("connect");
            for _ in 0..3 {
                let started = Instant::now();
                assert!(!conn.wait_frame(Duration::from_millis(60)).expect("wait"));
                assert!(started.elapsed() >= Duration::from_millis(60));
            }
            let answer = conn.request("task.list", &json!({})).expect("still usable");
            assert_eq!(answer["result"], 1);
            assert!(conn.wait_frame(Duration::from_secs(4)).expect("wait"));
            assert!(matches!(conn.next_frame(), Ok(Some(Frame::Event(_)))));
            conn.send_line(r#"{"method":"hang.up"}"#).expect("send");
            let started = Instant::now();
            let ended = conn.wait_frame(Duration::from_secs(4));
            assert!(!matches!(ended, Ok(false)), "the end is news: {ended:?}");
            assert!(started.elapsed() < Duration::from_secs(2));
        }
    });
    server.join().expect("server thread");
}

/// #42's third check, recorded as a test: on Windows `try_connect` WAITS
/// while every pipe instance is taken (interprocess 2.4.2's local-socket
/// connect is `ConnectWaitMode::Unbounded`, a `WaitNamedPipeW(FOREVER)` on
/// `ERROR_PIPE_BUSY`), and returns once the instance goes away. The daemon's
/// accept loop never takes the engine mutex, so a wedged engine does not
/// starve it of instances; this pins why that loop must stay lock-free.
#[cfg(windows)]
#[test]
fn try_connect_waits_while_every_pipe_instance_is_busy() {
    let socket = client_test_socket("busy-instances");
    let listener = bind(&socket).expect("bind");
    // Takes the one instance the listener has; nothing ever accepts it.
    let first = connect_stream(&socket).expect("first client");
    let (tx, rx) = mpsc::channel();
    thread::spawn({
        let socket = socket.clone();
        move || {
            let _ = tx.send(try_connect(&socket).is_some());
        }
    });
    assert!(
        rx.recv_timeout(Duration::from_millis(1000)).is_err(),
        "a connect with every instance busy waits rather than failing fast"
    );
    drop(listener);
    drop(first);
    assert_eq!(
        rx.recv_timeout(Duration::from_secs(5)),
        Ok(false),
        "the wait ends, unconnected, once the pipe is gone"
    );
}
