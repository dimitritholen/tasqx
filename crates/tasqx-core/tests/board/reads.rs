//! The read path and the live event stream.

use crate::support::{api, board_on, cookie, rig, scratch, send};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, TcpStream};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};
use tasqx_core::daemon;

// ---- function: the read path and the live stream -----------------------------

#[test]
fn a_read_envelope_is_forwarded_and_answered() {
    let r = rig();
    let mut c = daemon::try_connect(&r.socket).unwrap();
    c.request("task.add", &json!({ "title": "visible on the board" }))
        .unwrap();
    let rep = api(
        r.port,
        &json!({ "tasqx": "1", "id": "1", "method": "task.list", "params": {} }),
    );
    assert_eq!(rep.status, 200, "{}", rep.body);
    let env: Value = serde_json::from_str(&rep.body).unwrap();
    assert_eq!(env["ok"], json!(true));
    assert_eq!(env["result"]["tasks"][0]["title"], "visible on the board");
}

#[test]
fn a_malformed_envelope_is_a_400_not_a_forward() {
    let r = rig();
    let c = cookie(r.port);
    for body in ["not json", "{}", r#"{"method":7}"#] {
        let rep = send(r.port, "POST", "/api", &[("Cookie", &c)], body);
        assert_eq!(rep.status, 400, "{body}: {}", rep.body);
    }
}

#[test]
fn a_missing_daemon_is_a_503_envelope() {
    let s = scratch();
    let r = board_on(s.socket.clone(), true);
    let rep = api(
        r.port,
        &json!({ "tasqx": "1", "id": "1", "method": "task.list", "params": {} }),
    );
    assert_eq!(rep.status, 503, "{}", rep.body);
    let env: Value = serde_json::from_str(&rep.body).unwrap();
    assert_eq!(env["ok"], json!(false));
}

/// Read SSE lines from `/events` on a thread; each blank-line-terminated event
/// arrives as one string.
fn open_stream(port: u16) -> mpsc::Receiver<String> {
    let mut s = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
    s.write_all(
        format!(
            "GET /events HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nCookie: {}\r\n\r\n",
            cookie(port)
        )
        .as_bytes(),
    )
    .unwrap();
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut reader = BufReader::new(s);
        let mut event = String::new();
        let mut line = String::new();
        while reader.read_line(&mut line).unwrap_or(0) > 0 {
            if line == "\r\n" && event.is_empty() {
                // end of the response head
            } else if line == "\n" {
                if tx.send(std::mem::take(&mut event)).is_err() {
                    return;
                }
            } else {
                event.push_str(&line);
            }
            line.clear();
        }
    });
    rx
}

fn wait_for(rx: &mpsc::Receiver<String>, needle: &str) -> String {
    let deadline = Instant::now() + Duration::from_secs(10);
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        match rx.recv_timeout(left) {
            Ok(ev) if ev.contains(needle) => return ev,
            Ok(_) => {}
            Err(_) => break,
        }
    }
    panic!("no event containing {needle:?} within the deadline");
}

#[test]
fn a_task_change_shows_up_on_the_event_stream() {
    let r = rig();
    let rx = open_stream(r.port);
    wait_for(&rx, r#""online":true"#);

    let mut c = daemon::try_connect(&r.socket).unwrap();
    c.request("task.add", &json!({ "title": "appears live" }))
        .unwrap();
    let ev = wait_for(&rx, "event: task.changed");
    assert!(ev.contains("\"op\":\"add\""), "{ev}");
}
