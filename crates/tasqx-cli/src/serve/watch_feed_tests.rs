//! `watch`'s connection, against a daemon that says exactly what each test
//! needs it to: hang up on the list, refuse the subscription, say nothing.

use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tasqx_core::daemon;
use tasqx_core::test_support::{scripted_daemon, set_reply_deadline};

use super::watch::Update;
use super::watch_connection::{watch_feed, watch_first, watch_reconnect};
use super::watch_run::watch_draws;

fn socket(label: &str) -> String {
    let name = format!("tasqx-watch-{label}-{}", std::process::id());
    if cfg!(windows) {
        name
    } else {
        std::env::temp_dir()
            .join(name + ".sock")
            .to_string_lossy()
            .into_owned()
    }
}

/// Dial until the scripted daemon is back from its last client.
fn dial(socket: &str) -> daemon::Conn {
    (0..100)
        .find_map(|_| {
            daemon::try_connect(socket).or_else(|| {
                std::thread::sleep(Duration::from_millis(20));
                None
            })
        })
        .expect("connect")
}

fn yes() -> Option<Vec<Value>> {
    Some(vec![json!({ "ok": true, "result": {} })])
}

/// A queue answer that says which one it is.
fn list(n: usize) -> Option<Vec<Value>> {
    Some(vec![json!({ "ok": true, "result": { "n": n } })])
}

fn is(request: &Value, method: &str) -> bool {
    request["method"] == method
}

/// [`watch_feed`] on its own thread, as `watch_screen` starts it.
fn feed(conn: Option<daemon::Conn>, socket: &str, refresh: Duration) -> Receiver<Update> {
    let (tx, rx) = channel();
    let socket = socket.to_string();
    std::thread::spawn(move || watch_feed(conn, &socket, "@working", refresh, &tx));
    rx
}

/// The next update as one word, or a failed test rather than a hung one.
fn next(rx: &Receiver<Update>) -> String {
    match rx
        .recv_timeout(Duration::from_secs(8))
        .expect("the feed never said anything")
    {
        Update::Queue { result, dropped: 0 } => format!("queue {}", result["n"]),
        Update::Queue { result, dropped } => format!("queue {} dropped {dropped}", result["n"]),
        Update::Lost => "lost".into(),
        Update::Refused(e) => format!("refused {e}"),
    }
}

const NEVER: Duration = Duration::from_secs(3600);

/// A daemon that dies under the very first read ended `watch` with an error,
/// where the same death a second later was retried. A refused filter is
/// still an answer.
#[test]
fn a_connection_lost_on_the_first_read_is_retried_and_a_refusal_is_not() {
    let at = socket("first");
    let _server = scripted_daemon(&at, 3, |conn, request| match conn {
        _ if is(request, "subscribe") => yes(),
        0 => None,
        1 => Some(vec![json!({ "ok": false, "error": "bogus" })]),
        _ => list(2),
    })
    .unwrap();
    let subscribed = || {
        let mut conn = dial(&at);
        conn.subscribe().unwrap();
        conn
    };
    assert!(watch_first(subscribed(), "@working").unwrap().is_none());
    let refused = watch_first(subscribed(), "@working").map(|_| ());
    assert_eq!(refused, Err("daemon error: \"bogus\"".into()));
    // What `watch_screen` then starts the feed with.
    assert_eq!(next(&feed(None, &at, NEVER)), "queue 2");
}

/// A daemon that takes the subscription and drops the list request drove the
/// loop with no delay at all: the backoff started over at each subscribe.
#[test]
fn the_backoff_lasts_until_a_subscription_and_a_list_have_both_worked() {
    let at = socket("backoff");
    let _server = scripted_daemon(&at, 5, |conn, request| match conn {
        _ if is(request, "subscribe") => yes(),
        0..=3 => None,
        n => list(n),
    })
    .unwrap();
    let mut waits = Vec::new();
    let (_conn, result) = watch_reconnect(&at, "@working", |d| {
        waits.push(d.as_millis());
        std::thread::sleep(Duration::from_millis(20));
    })
    .unwrap();
    assert_eq!(result["n"], 4);
    assert!(waits.len() >= 4, "one wait per failure: {waits:?}");
    assert_eq!(waits[..4], [200, 400, 800, 1600]);
}

/// The scripted daemon takes one client at a time, as a full one does: while
/// the timed-out connection stays open, no other gets in.
#[test]
fn a_failed_connection_is_closed_before_the_next_is_opened() {
    let at = socket("closed");
    let _server = scripted_daemon(&at, 2, |conn, request| match conn {
        _ if is(request, "subscribe") => yes(),
        // Took the request and never answers it.
        0 => Some(vec![]),
        n => list(n),
    })
    .unwrap();
    let mut conn = dial(&at);
    conn.subscribe().unwrap();
    set_reply_deadline(&mut conn, Duration::from_millis(100));
    let rx = feed(Some(conn), &at, Duration::ZERO);
    assert_eq!(next(&rx), "lost");
    assert_eq!(next(&rx), "queue 1");
}

/// Half a push and then silence kept the view waiting for the rest of it, live
/// and never read again, the minute's refresh included.
#[test]
fn a_push_that_stops_half_way_is_a_lost_connection() {
    let at = socket("half");
    let _server = scripted_daemon(&at, 2, |conn, request| {
        match (conn, is(request, "subscribe")) {
            (0, true) => {
                let mut frames = yes().unwrap();
                frames.push(json!(r#"{"event":"task.cha"#));
                Some(frames)
            }
            (_, true) => yes(),
            (n, false) => list(n),
        }
    })
    .unwrap();
    let mut conn = dial(&at);
    conn.subscribe().unwrap();
    set_reply_deadline(&mut conn, Duration::from_millis(150));
    let rx = feed(Some(conn), &at, NEVER);
    assert_eq!(next(&rx), "lost");
    assert_eq!(next(&rx), "queue 1");
}

/// A daemon that refuses the subscription and still answers the list looked
/// live and never moved again.
#[test]
fn a_refused_subscription_is_never_shown_as_live() {
    let at = socket("refused");
    let _server = scripted_daemon(&at, 3, |conn, request| {
        match (conn, is(request, "subscribe")) {
            (1, true) => Some(vec![json!({ "ok": false })]),
            (_, true) => yes(),
            (0, false) => None,
            (n, false) => list(n),
        }
    })
    .unwrap();
    let mut conn = dial(&at);
    conn.subscribe().unwrap();
    let rx = feed(Some(conn), &at, Duration::ZERO);
    assert_eq!(next(&rx), "lost");
    assert_eq!(next(&rx), "queue 2", "the second connection has no feed");
}

/// `due.before:tomorrow` over midnight, and the urgency order: the clock
/// changes the answer and nobody pushes. The queue is read again on a clock of
/// its own, over the same connection.
#[test]
fn the_queue_is_read_again_on_a_clock_without_a_push() {
    let at = socket("clock");
    let mut lists = 0;
    let _server = scripted_daemon(&at, 1, move |_, request| {
        if is(request, "subscribe") {
            return yes();
        }
        lists += 1;
        list(lists)
    })
    .unwrap();
    let mut conn = dial(&at);
    conn.subscribe().unwrap();
    let started = Instant::now();
    let rx = feed(Some(conn), &at, Duration::from_millis(150));
    for n in 1..=3 {
        assert_eq!(next(&rx), format!("queue {n}"));
    }
    assert!(started.elapsed() >= Duration::from_millis(450));
}

/// The daemon's count of dropped changes reaches the view (#249).
#[test]
fn a_gap_in_the_pushes_is_counted() {
    let at = socket("gap");
    let _server = scripted_daemon(&at, 1, |_, request| {
        if is(request, "subscribe") {
            let mut frames = yes().unwrap();
            frames.push(json!({ "event": "task.changed", "data": { "op": "gap", "dropped": 3 } }));
            return Some(frames);
        }
        list(1)
    })
    .unwrap();
    let mut conn = dial(&at);
    conn.subscribe().unwrap();
    let rx = feed(Some(conn), &at, NEVER);
    assert_eq!(next(&rx), "queue 1 dropped 3");
}

/// A legacy Windows console has colour (`Caps::ansi`) and still shows a cursor
/// movement as text, so it gets the stream, like a pipe and `TERM=dumb`.
#[test]
fn a_console_that_refuses_vt_gets_the_stream() {
    assert!(watch_draws(true, true, || true));
    assert!(!watch_draws(true, true, || false));
    assert!(!watch_draws(true, false, || true));
    assert!(!watch_draws(false, true, || true));
}
