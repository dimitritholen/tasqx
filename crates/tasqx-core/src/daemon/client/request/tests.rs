//! A request ends with its own answer, a refusal or its deadline.

use std::io::{BufRead, BufReader, Write};
use std::sync::mpsc;

use interprocess::local_socket::prelude::*;

use super::*;
use crate::daemon::client::try_connect;
use crate::daemon::envelopes::unavailable_envelope;
use crate::daemon::socket::{bind, cleanup};
use crate::daemon::stand_in::scripted_daemon;
use crate::daemon::tests::{client_test_socket, with_deadline};
use crate::error::ApiError;

/// A daemon that accepts and then never answers must not hang the client:
/// before the reply deadline, `request` blocked in `read_line` for ever, so
/// a wedged daemon (a deadlock, a long tick under the engine mutex) hung
/// every routed command with it (#42, D296).
#[test]
fn a_request_to_a_daemon_that_never_answers_fails_at_its_deadline() {
    let socket = client_test_socket("never-answers");
    let listener = bind(&socket).expect("bind");
    let client = thread::spawn({
        let socket = socket.clone();
        move || {
            let mut conn = try_connect(&socket).expect("connect");
            conn.reply_deadline = Some(Duration::from_millis(300));
            let started = Instant::now();
            let outcome = conn.request("task.list", &json!({}));
            (outcome, started.elapsed())
        }
    });
    // Held, never read from or written to: a daemon that took the
    // connection and then stopped.
    let _server = listener.accept().expect("accept");
    let (outcome, waited) = joined_within(client, Duration::from_secs(5))
        .expect("the request must give up at its deadline, not hang");

    let err = outcome.expect_err("a daemon that never answers is an error");
    assert_eq!(err.kind(), io::ErrorKind::TimedOut);
    let message = err.to_string();
    for part in [
        "did not answer in 0.3s",
        "--no-daemon",
        "$TASQX_DB",
        "watch",
    ] {
        assert!(
            message.contains(part),
            "the error names the wait and the remedies ({part}): {message}"
        );
    }
    assert!(
        waited >= Duration::from_millis(300) && waited < Duration::from_secs(3),
        "gave up after {waited:?}"
    );
}

/// Join `client` or give up after `limit`, so a regression that hangs the
/// client fails the test instead of wedging the run.
fn joined_within<T: Send + 'static>(client: thread::JoinHandle<T>, limit: Duration) -> Option<T> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let _ = tx.send(client.join().expect("client thread"));
    });
    rx.recv_timeout(limit).ok()
}

/// A timed-out connection is spent. The abandoned read may have stopped
/// inside a frame, so a late answer arriving afterwards must not be read as
/// the next reply or the next push, and nothing more is sent on it.
#[test]
fn a_timed_out_connection_neither_sends_again_nor_reads_the_late_answer() {
    let socket = client_test_socket("spent");
    let listener = bind(&socket).expect("bind");
    let (timed_out_tx, timed_out_rx) = mpsc::channel();
    let (late_tx, late_rx) = mpsc::channel();
    let client = thread::spawn({
        let socket = socket.clone();
        move || {
            let mut conn = try_connect(&socket).expect("connect");
            conn.reply_deadline = Some(Duration::from_millis(200));
            let first = conn.request("task.list", &json!({})).map_err(|e| e.kind());
            timed_out_tx.send(()).expect("signal");
            late_rx.recv().expect("the late answer is on the wire");
            let started = Instant::now();
            let second = conn.request("task.list", &json!({})).map_err(|e| e.kind());
            let frame = match conn.next_frame() {
                Ok(Some(Frame::Event(_))) => "event",
                Ok(Some(Frame::Response(_))) => "response",
                Ok(None) => "eof",
                Err(e) if e.kind() == io::ErrorKind::TimedOut => "timed out",
                Err(_) => "other error",
            };
            (first.err(), second.err(), frame, started.elapsed())
        }
    });
    let mut server = BufReader::new(listener.accept().expect("accept"));
    let mut line = String::new();
    server.read_line(&mut line).expect("the first request");
    timed_out_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("the first request times out");
    writeln!(server.get_mut(), "{}", json!({ "id": 1, "ok": true })).expect("late answer");
    writeln!(server.get_mut(), "{}", json!({ "event": "task.changed" })).expect("push");
    late_tx.send(()).expect("signal");
    let (first, second, frame, took) =
        joined_within(client, Duration::from_secs(5)).expect("the spent connection hung");
    assert_eq!(first, Some(io::ErrorKind::TimedOut));
    assert_eq!(
        second,
        Some(io::ErrorKind::TimedOut),
        "a spent connection refuses"
    );
    assert_eq!(
        frame, "timed out",
        "nothing is read from a spent connection"
    );
    assert!(
        took < Duration::from_secs(1),
        "the refusals are prompt: {took:?}"
    );
    // The client's close arrives as EOF, or on Linux as a reset, because
    // it closes with the late answer still unread in its receive buffer.
    // Either way no byte of a second request may come first.
    line.clear();
    let after = server.read_line(&mut line).map_err(|e| e.kind());
    assert!(
        matches!(after, Ok(0) | Err(io::ErrorKind::ConnectionReset)) && line.is_empty(),
        "no second request reached the daemon: {after:?} {line:?}"
    );
}

/// A daemon that answers `subscribe` with a refusal has registered nobody:
/// no push will come and nothing will end the wait for one. Read as
/// success, it left `watch` calling a dead feed live.
#[test]
fn a_refused_subscribe_is_an_error() {
    let socket = client_test_socket("subscribe-refused");
    let server = scripted_daemon(&socket, 1, |_, _| {
        Some(vec![
            json!({ "ok": false, "error": { "message": "no feed here" } }),
        ])
    })
    .expect("bind");
    let mut conn = try_connect(&socket).expect("connect");
    let err = conn
        .subscribe()
        .expect_err("a refusal is not a subscription");
    assert!(err.to_string().contains("no feed here"), "{err}");
    drop(conn);
    server.join().expect("server thread");
}

/// The deadline is one instant for the whole request, not an allowance
/// per read. A daemon that drips a reply a byte at a time without ever
/// finishing it must not keep the client waiting past the deadline: on
/// Unix each read used to get the whole remaining time again.
#[test]
fn a_reply_dripped_a_byte_at_a_time_still_ends_at_the_deadline() {
    let socket = client_test_socket("drip");
    let listener = bind(&socket).expect("bind");
    let client = thread::spawn({
        let socket = socket.clone();
        move || {
            let mut conn = try_connect(&socket).expect("connect");
            conn.reply_deadline = Some(Duration::from_millis(400));
            let started = Instant::now();
            let outcome = conn.request("task.list", &json!({})).map_err(|e| e.kind());
            (outcome.err(), started.elapsed())
        }
    });
    let mut server = BufReader::new(listener.accept().expect("accept"));
    let mut line = String::new();
    server.read_line(&mut line).expect("the request");
    thread::spawn(move || {
        let out = server.get_mut();
        if out.write_all(br#"{"id":1,"ok":tr"#).is_err() {
            return;
        }
        for _ in 0..40 {
            thread::sleep(Duration::from_millis(100));
            if out.write_all(b" ").is_err() {
                return;
            }
        }
    });
    let (err, waited) = joined_within(client, Duration::from_secs(8)).expect("the client hung");
    assert_eq!(err, Some(io::ErrorKind::TimedOut));
    assert!(
        waited < Duration::from_millis(1500),
        "a dripped reply held the client for {waited:?}, past its 400 ms deadline"
    );
}

/// A deadline that passes between two I/O calls, here while the request
/// sits between its send and its first read, still ends the next call.
/// The Windows watchdog used to cancel once, find nothing pending, and
/// forget the ticket, so the read that followed waited for ever.
#[test]
fn a_deadline_that_passes_between_two_io_calls_still_ends_the_next_one() {
    let socket = client_test_socket("between-calls");
    let listener = bind(&socket).expect("bind");
    let client = thread::spawn({
        let socket = socket.clone();
        move || {
            let mut conn = try_connect(&socket).expect("connect");
            conn.reply_deadline = Some(Duration::from_millis(200));
            conn.pause_after_send = Some(Duration::from_millis(500));
            conn.request("task.list", &json!({}))
                .map_err(|e| e.kind())
                .err()
        }
    });
    let _server = listener.accept().expect("accept");
    assert_eq!(
        joined_within(client, Duration::from_secs(5)).expect("the read after the pause hung"),
        Some(io::ErrorKind::TimedOut)
    );
}

/// A reply the client already holds is not returned once the deadline has
/// passed: one queued in `pending_responses` or one sitting in the read
/// buffer is reached without another read, so no transport check sees the
/// deadline. `order` is how the daemon sends the two answers, in one write.
fn second_reply_after_its_deadline(label: &str, order: [u64; 2]) -> Option<io::ErrorKind> {
    let socket = client_test_socket(label);
    let listener = bind(&socket).expect("bind");
    let client = thread::spawn({
        let socket = socket.clone();
        move || {
            let mut conn = try_connect(&socket).expect("connect");
            conn.request("task.list", &json!({}))
                .expect("the first answer");
            conn.reply_deadline = Some(Duration::from_millis(100));
            conn.pause_after_send = Some(Duration::from_millis(400));
            let second = conn.request("task.list", &json!({})).map_err(|e| e.kind());
            let spent = conn.request("task.list", &json!({})).map_err(|e| e.kind());
            (second.err(), spent.err())
        }
    });
    let mut server = BufReader::new(listener.accept().expect("accept"));
    let mut line = String::new();
    server.read_line(&mut line).expect("the first request");
    let both: String = order
        .iter()
        .map(|id| format!("{}\n", json!({ "id": id, "ok": true })))
        .collect();
    server
        .get_mut()
        .write_all(both.as_bytes())
        .expect("both answers");
    let (second, spent) = joined_within(client, Duration::from_secs(5)).expect("the client hung");
    assert_eq!(
        spent,
        Some(io::ErrorKind::TimedOut),
        "the connection is spent after it"
    );
    second
}

#[test]
fn a_queued_reply_is_not_returned_past_its_deadline() {
    assert_eq!(
        second_reply_after_its_deadline("queued", [2, 1]),
        Some(io::ErrorKind::TimedOut)
    );
}

#[test]
fn a_buffered_reply_is_not_returned_past_its_deadline() {
    assert_eq!(
        second_reply_after_its_deadline("buffered", [1, 2]),
        Some(io::ErrorKind::TimedOut)
    );
}

/// #163: a refusal that is already in the socket is the answer, even when
/// the daemon has closed and the request can no longer be sent.
#[test]
fn a_refusal_from_a_daemon_that_already_closed_is_read_past_the_failed_send() {
    let socket = client_test_socket("closed-refusal");
    let listener = bind(&socket).expect("bind");
    let mut conn = try_connect(&socket).expect("connect");
    let mut server = listener.accept().expect("accept");
    writeln!(server, "{}", unavailable_envelope("go away")).expect("refuse");
    drop(server);

    let (first, second) = with_deadline("the refusal", move || {
        let mut ask = || conn.request("core.capabilities", &json!({})).unwrap_err();
        (ask(), ask())
    });
    assert_eq!(first.kind(), io::ErrorKind::ConnectionRefused, "{first}");
    assert_eq!(first.to_string(), "go away");
    // On Windows the plain drop above leaves the pipe open until the
    // refusal is read, so there the first send did not fail.
    if cfg!(unix) {
        assert_eq!(
            (second.kind(), second.to_string()),
            (first.kind(), first.to_string()),
            "a connection whose send failed is not used again"
        );
    }
    cleanup(&socket);
}

/// A failed send does not prove that the daemon stopped writing, so the
/// read after it has a limit of its own.
#[test]
fn the_read_after_a_failed_send_is_short() {
    let socket = client_test_socket("refusal-wait");
    let listener = bind(&socket).expect("bind");
    let mut conn = try_connect(&socket).expect("connect");
    let _silent = listener.accept().expect("accept");
    conn.set_deadline(Some(Instant::now() + Duration::from_secs(60)));
    let error = with_deadline("the read after a failed send", move || {
        conn.refusal_behind(io::Error::from(io::ErrorKind::BrokenPipe))
    });
    assert_eq!(error.kind(), io::ErrorKind::BrokenPipe);
    cleanup(&socket);
}

/// Only the transport's own refusal is one. An id-less `bad_request` is
/// the answer to an earlier malformed line.
#[test]
fn an_id_less_error_that_is_not_unavailable_is_no_refusal() {
    assert!(refusal(&unavailable_envelope("full")).is_some());
    let malformed = crate::dispatch::error_envelope(
        Value::Null,
        &ApiError::bad_request("malformed request envelope"),
    );
    assert!(malformed.get("id").is_none());
    assert!(refusal(&malformed).is_none());
}

/// A deadline too far off for `Instant` to hold means no deadline, not a
/// panic in the addition.
#[test]
fn an_unrepresentable_deadline_waits_unbounded_instead_of_panicking() {
    let socket = client_test_socket("max-deadline");
    let listener = bind(&socket).expect("bind");
    let client = thread::spawn({
        let socket = socket.clone();
        move || {
            let mut conn = try_connect(&socket).expect("connect");
            conn.reply_deadline = Some(Duration::MAX);
            conn.request("task.list", &json!({}))
                .map(|v| v["ok"] == json!(true))
        }
    });
    let mut server = BufReader::new(listener.accept().expect("accept"));
    let mut line = String::new();
    server.read_line(&mut line).expect("the request");
    writeln!(server.get_mut(), "{}", json!({ "id": 1, "ok": true })).expect("answer");
    let outcome = joined_within(client, Duration::from_secs(5)).map(|r| r.map_err(|e| e.kind()));
    assert_eq!(outcome, Some(Ok(true)));
}

/// The deadline belongs to a request, not to the connection: a subscriber
/// that made a request and then waits for pushes waits as long as it takes.
/// A recv timeout left armed on Unix, or a watchdog entry left behind on
/// Windows, would end `watch` one deadline after its `subscribe`.
#[test]
fn the_reply_deadline_does_not_outlive_its_request() {
    let socket = client_test_socket("deadline-scope");
    let listener = bind(&socket).expect("bind");
    let client = thread::spawn({
        let socket = socket.clone();
        move || {
            let mut conn = try_connect(&socket).expect("connect");
            conn.reply_deadline = Some(Duration::from_millis(200));
            conn.request("subscribe", &json!({})).expect("answered");
            let event = conn.next_frame();
            matches!(event, Ok(Some(Frame::Event(_))))
        }
    });
    let mut server = BufReader::new(listener.accept().expect("accept"));
    let mut line = String::new();
    server.read_line(&mut line).expect("the request");
    let id = serde_json::from_str::<Value>(&line).expect("json")["id"].clone();
    writeln!(server.get_mut(), "{}", json!({ "id": id, "ok": true })).expect("answer");
    thread::sleep(Duration::from_millis(700));
    writeln!(server.get_mut(), "{}", json!({ "event": "task.changed" })).expect("push");
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let _ = tx.send(client.join().expect("client thread"));
    });
    assert_eq!(
        rx.recv_timeout(Duration::from_secs(5)),
        Ok(true),
        "a push arriving after the request's deadline is still read"
    );
}

/// Bulk methods carry a longer deadline than ordinary ones, because the
/// daemon really can take minutes over them and cutting the client off
/// would report a failure for a write that then lands.
#[test]
fn bulk_methods_get_the_long_reply_deadline() {
    for method in [
        "store.import",
        "store.export",
        "memory.import",
        "memory.refresh",
        "report.outcomes",
        "report.summary",
    ] {
        assert_eq!(reply_deadline_for(method), BULK_REPLY_DEADLINE, "{method}");
    }
    for method in ["task.list", "core.capabilities", "task.add", "subscribe"] {
        assert_eq!(reply_deadline_for(method), REPLY_DEADLINE, "{method}");
    }
    assert!(BULK_REPLY_DEADLINE > REPLY_DEADLINE);
}

#[test]
fn request_correlates_responses_and_retains_events_for_the_next_refresh() {
    let socket = client_test_socket("retained-event");
    let listener = bind(&socket).expect("bind scripted server");
    let server = thread::spawn(move || {
        let stream = listener.accept().expect("accept scripted client");
        let (recv, mut send) = stream.split();
        let mut reader = BufReader::new(recv);
        let mut line = String::new();

        reader.read_line(&mut line).expect("first request");
        let first: Value = serde_json::from_str(line.trim()).expect("first request JSON");
        let first_id = first["id"].clone();

        writeln!(
            send,
            "{}",
            json!({ "event": "task.changed", "data": { "op": "add", "short_id": 2 } })
        )
        .expect("event");
        writeln!(
            send,
            "{}",
            json!({ "tasqx": crate::API_VERSION, "id": 999, "ok": true, "result": { "tasks": ["wrong response"] } })
        )
        .expect("unrelated response");
        writeln!(
            send,
            "{}",
            json!({ "tasqx": crate::API_VERSION, "id": first_id, "ok": true, "result": { "tasks": ["first"] } })
        )
        .expect("first response");
        send.flush().expect("flush first frames");

        line.clear();
        reader.read_line(&mut line).expect("second request");
        let second: Value = serde_json::from_str(line.trim()).expect("second request JSON");
        writeln!(
            send,
            "{}",
            json!({
                "tasqx": crate::API_VERSION,
                "id": second["id"].clone(),
                "ok": true,
                "result": { "tasks": ["first", "second"] },
            })
        )
        .expect("second response");
        send.flush().expect("flush second response");
    });

    let mut conn = try_connect(&socket).expect("connect scripted client");
    let stale = conn.request("task.list", &json!({})).expect("first list");
    assert_eq!(
        stale["id"], 1,
        "request must ignore a response for another ID"
    );
    assert_eq!(stale["result"]["tasks"], json!(["first"]));

    let retained = conn
        .next_frame()
        .expect("retained frame")
        .expect("event frame");
    assert!(matches!(retained, Frame::Event(ref event) if event["data"]["short_id"] == 2));

    let fresh = conn.request("task.list", &json!({})).expect("second list");
    assert_eq!(fresh["id"], 2);
    assert_eq!(
        fresh["result"]["tasks"],
        json!(["first", "second"]),
        "the retained event drives a refresh whose state includes the second change"
    );

    server.join().expect("scripted server");
    cleanup(&socket);
}
