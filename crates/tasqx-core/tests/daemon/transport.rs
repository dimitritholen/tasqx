//! The socket: requests and replies whole and in order, how many clients and how
//! large a frame, and what a client can ask of a daemon.

use crate::support::{ok, start_daemon, unique_target};
use serde_json::{json, Value};
use std::sync::atomic::Ordering;
use std::sync::Barrier;
use std::thread;
use std::time::Duration;
use tasqx_core::{daemon, handle_envelope, Engine};

#[test]
fn transport_round_trip_initialize_add_list() {
    let (db, sock) = unique_target();
    let shutdown = start_daemon(&db, &sock);
    let mut c = daemon::try_connect(&sock).expect("connect");

    // capabilities == the "initialize" handshake for this transport.
    let caps = c.request("core.capabilities", &json!({})).unwrap();
    assert_eq!(
        caps.get("id"),
        Some(&json!(1)),
        "response correlates request id"
    );
    let r = ok(&caps);
    assert_eq!(r.get("api"), Some(&json!("1")));

    let added = c
        .request("task.add", &json!({ "title": "ship the daemon" }))
        .unwrap();
    assert_eq!(added.get("id"), Some(&json!(2)));
    let short_id = ok(&added).get("short_id").and_then(Value::as_i64).unwrap();
    assert!(short_id >= 1);

    let listed = c
        .request("task.list", &json!({ "filter": "status:pending" }))
        .unwrap();
    assert_eq!(listed.get("id"), Some(&json!(3)));
    let tasks = ok(&listed).get("tasks").and_then(Value::as_array).unwrap();
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0].get("title"), Some(&json!("ship the daemon")));

    shutdown.store(true, Ordering::Relaxed);
    let _ = std::fs::remove_file(&db);
}

#[test]
fn excess_clients_are_refused_without_disrupting_admitted_clients() {
    let (db, sock) = unique_target();
    let shutdown = start_daemon(&db, &sock);
    let mut clients = Vec::with_capacity(daemon::MAX_CONCURRENT_CLIENTS);

    for index in 0..daemon::MAX_CONCURRENT_CLIENTS {
        let mut client = daemon::try_connect(&sock).expect("connect admitted client");
        let response = client.request("core.capabilities", &json!({})).unwrap();
        assert_eq!(response["ok"], true, "admitted client {index}");
        clients.push(client);
    }

    for _ in 0..8 {
        let mut rejected =
            daemon::try_connect(&sock).expect("overload is an accepted-then-refused stream");
        let error = rejected
            .request("core.capabilities", &json!({}))
            .unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::ConnectionRefused);
        assert!(
            error.to_string().contains("client limit"),
            "observable overload: {error}"
        );
    }

    // The daemon never answers a refused request, but a client reads nothing
    // until its whole request is sent. One larger than the transport's buffer
    // (512 bytes on a Windows pipe, 8 KiB on a macOS socket) needs the daemon
    // to take it off the wire, or both sides wait (D327).
    let title = "t".repeat(256 * 1024);
    let error = daemon::try_connect(&sock)
        .expect("overload is an accepted-then-refused stream")
        .request("task.add", &json!({ "title": title }))
        .unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::ConnectionRefused);
    assert!(
        error.to_string().contains("client limit"),
        "observable overload on a large request: {error}"
    );

    let response = clients[0].request("core.capabilities", &json!({})).unwrap();
    assert_eq!(
        response["ok"], true,
        "an existing client must remain usable under overload"
    );

    drop(clients);
    shutdown.store(true, Ordering::Relaxed);
    let _ = std::fs::remove_file(&db);
}

#[cfg(unix)]
#[test]
fn unix_socket_is_owner_only_even_for_a_custom_path() {
    use std::os::unix::fs::PermissionsExt;

    let (db, sock) = unique_target();
    let shutdown = start_daemon(&db, &sock);
    let mode = std::fs::metadata(&sock).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
    shutdown.store(true, Ordering::Relaxed);
    let _ = std::fs::remove_file(&db);
}

#[test]
fn a_reply_larger_than_one_socket_buffer_arrives_whole() {
    let (db, sock) = unique_target();
    let shutdown = start_daemon(&db, &sock);
    let mut c = daemon::try_connect(&sock).expect("connect");

    // 64 tasks × 200-char titles ≈ 14 KiB of `task.list` reply — past the 8 KiB
    // default Unix-socket buffer on macOS (net.local.stream.sendspace), so the
    // reply only arrives whole if the daemon writes across a buffer-full
    // boundary. An accepted stream accidentally left nonblocking (BSD listeners
    // bequeath O_NONBLOCK; Linux does not) fails here on the first WouldBlock:
    // the v0.2.0 release run died with EOF at column 8192 after the 15-minute
    // idle timeout finally closed the half-written connection.
    let title = "t".repeat(200);
    for _ in 0..64 {
        let added = c.request("task.add", &json!({ "title": title })).unwrap();
        assert_eq!(added.get("ok"), Some(&Value::Bool(true)));
    }
    let listed = c
        .request(
            "task.list",
            &json!({ "filter": "status:pending", "limit": 1000 }),
        )
        .unwrap();
    let tasks = ok(&listed).get("tasks").and_then(Value::as_array).unwrap();
    assert_eq!(tasks.len(), 64, "every task survives a multi-buffer reply");

    drop(c);
    shutdown.store(true, Ordering::Relaxed);
    let _ = std::fs::remove_file(&db);
}

/// One of two clients: a write and a read, 25 times. What the writes answered.
fn adds_and_lists(c: &mut daemon::Conn, client: u64, both: &Barrier) -> Vec<Value> {
    let mut made = Vec::new();
    for i in 0..25u64 {
        let title = json!({ "title": format!("c{client}-t{i}") });
        both.wait(); // Or the writes hardly ever overlap.
        let add = c.request("task.add", &title).unwrap();
        // The response id must equal the request id this client sent:
        // 1,3,5,... (add), 2,4,6,... (list).
        assert_eq!(add["id"], json!(2 * i + 1), "add id correlates");
        assert_eq!(add["ok"], true);

        let pending = json!({ "filter": "status:pending" });
        let list = c.request("task.list", &pending).unwrap();
        assert_eq!(list["id"], json!(2 * i + 2), "list id correlates");
        assert_eq!(list["ok"], true);
        made.push(add);
    }
    made
}

/// D396: whatever the other client wrote in between.
fn each_answer_names_the_step_of_its_own_task(c: &mut daemon::Conn, made: &[Value]) {
    let listed = c.request("event.steps", &json!({ "limit": 50 })).unwrap();
    let steps = ok(&listed)["steps"].as_array().unwrap();
    for answer in made {
        let step = steps.iter().find(|row| row["step"] == answer["step"]);
        let tasks = &step.expect("the step is in the list")["tasks"];
        assert_eq!(tasks[0]["short_id"], ok(answer)["short_id"], "{answer}");
    }
}

#[test]
fn two_clients_concurrent_no_deadlock_and_ids_match() {
    let (db, sock) = unique_target();
    let shutdown = start_daemon(&db, &sock);

    let both = Barrier::new(2);
    let made: Vec<Value> = thread::scope(|s| {
        let clients = [0, 1].map(|n| {
            let (both, sock) = (&both, &sock);
            s.spawn(move || {
                let mut c = daemon::try_connect(sock).expect("connect");
                adds_and_lists(&mut c, n, both)
            })
        });
        let done = clients.map(|c| c.join().expect("client panicked (deadlock/corruption?)"));
        done.into_iter().flatten().collect()
    });

    // Both clients committed 25 adds each → 50 pending tasks, no lost writes.
    let mut c = daemon::try_connect(&sock).expect("connect");
    let listed = c
        .request(
            "task.list",
            &json!({ "filter": "status:pending", "limit": 1000 }),
        )
        .unwrap();
    let n = ok(&listed)
        .get("tasks")
        .and_then(Value::as_array)
        .unwrap()
        .len();
    assert_eq!(n, 50, "all concurrent writes landed exactly once");
    each_answer_names_the_step_of_its_own_task(&mut c, &made);

    shutdown.store(true, Ordering::Relaxed);
    let _ = std::fs::remove_file(&db);
}

fn adds(engine: &Engine, title: &str) -> Value {
    let request = json!({ "tasqx": "1", "method": "task.add", "params": { "title": title } });
    handle_envelope(engine, &request.to_string())
}

/// The same when the other client writes in the one place that two daemon
/// clients hardly ever hit: after the commit and before the answer (D396).
#[test]
fn a_write_right_after_the_commit_is_not_taken_for_ours() {
    let (db, _sock) = unique_target();
    let mut ours = Engine::open(&db).expect("our store");
    let theirs = Engine::open(&db).expect("their store");
    let (tell, told) = std::sync::mpsc::channel();
    let codes = rusqlite::trace::TraceEventCodes::SQLITE_TRACE_PROFILE;
    let after_commit = move |e: rusqlite::trace::TraceEvent<'_>| {
        if let rusqlite::trace::TraceEvent::Profile(done, _) = e {
            if done.sql() == "COMMIT" {
                tell.send(adds(&theirs, "theirs")).expect("the test waits");
            }
        }
    };
    let conn = ours.conn_mut();
    conn.trace_v2(codes, Some(after_commit)).expect("trace");
    let first = adds(&ours, "ours");
    let second = told.try_recv().expect("theirs landed in between");
    assert_eq!((&first["step"], &second["step"]), (&json!(1), &json!(2)));
    drop(ours);
    let _ = std::fs::remove_file(&db);
}

#[test]
fn connect_to_absent_daemon_is_none_and_fast() {
    // No daemon here: the CLI's fallback decision must be immediate, never hang.
    let (_db, sock) = unique_target();
    let t0 = std::time::Instant::now();
    let got = daemon::try_connect(&sock);
    assert!(
        got.is_none(),
        "connecting to a nonexistent socket must yield None"
    );
    assert!(
        t0.elapsed() < Duration::from_secs(2),
        "fallback must be fast, took {:?}",
        t0.elapsed()
    );
}

/// D50 Decision 3: `tokens.recompute` parses transcripts, which must never
/// happen under the daemon's global engine lock — the daemon refuses the
/// method at the transport, BEFORE dispatch, naming the in-process
/// invocation. The refusal is a correlated `bad_request` (not a transport
/// drop), and the connection keeps serving normal methods afterwards.
#[test]
fn tokens_recompute_is_refused_over_the_socket_naming_the_in_process_invocation() {
    let (db, sock) = unique_target();
    let shutdown = start_daemon(&db, &sock);
    let mut c = daemon::try_connect(&sock).expect("connect");

    let env = c.request("tokens.recompute", &json!({})).unwrap();
    assert_eq!(
        env.get("ok"),
        Some(&Value::Bool(false)),
        "the daemon must refuse tokens.recompute: {env}"
    );
    assert_eq!(
        env.get("id"),
        Some(&json!(1)),
        "the refusal correlates the request id: {env}"
    );
    let error = env.get("error").expect("error body");
    assert_eq!(error.get("code"), Some(&json!("bad_request")), "{env}");
    let message = error.get("message").and_then(Value::as_str).unwrap_or("");
    assert!(
        message.contains("in-process") && message.contains("--no-daemon"),
        "the refusal must name the in-process invocation, got: {message}"
    );

    // `--apply` polarity makes no difference: the refusal is method-level.
    let env = c
        .request("tokens.recompute", &json!({ "dry_run": false }))
        .unwrap();
    assert_eq!(env.get("ok"), Some(&Value::Bool(false)), "{env}");

    // The connection is still healthy: a normal method dispatches fine.
    let added = c
        .request("task.add", &json!({ "title": "still serving" }))
        .unwrap();
    assert!(ok(&added)["short_id"].as_i64().unwrap() >= 1);

    shutdown.store(true, Ordering::Relaxed);
    let _ = std::fs::remove_file(&db);
}

/// A `core.capabilities` request padded with an ignored field to exactly
/// `total` bytes, newline included.
fn padded_request(total: usize) -> String {
    let bare =
        json!({ "tasqx": "1", "id": 1, "method": "core.capabilities", "params": {}, "pad": "" });
    let pad = total - 1 - bare.to_string().len();
    let mut line =
        json!({ "tasqx": "1", "id": 1, "method": "core.capabilities", "params": {}, "pad": "x".repeat(pad) })
            .to_string();
    line.push('\n');
    assert_eq!(line.len(), total);
    line
}

#[test]
fn a_request_frame_at_the_cap_is_served_and_one_byte_over_ends_the_connection() {
    const CAP: usize = 1 << 20; // DESIGN: a daemon refuses a request frame over 1 MiB.
    let (db, sock) = unique_target();
    let shutdown = start_daemon(&db, &sock);

    let mut c = daemon::try_connect(&sock).expect("connect");
    c.send_line(&padded_request(CAP)).unwrap();
    let reply: Value = serde_json::from_str(&c.read_line().unwrap().expect("a reply")).unwrap();
    assert_eq!(reply.get("ok"), Some(&Value::Bool(true)), "{reply}");

    // One byte over: never dispatched, and the daemon hangs up on this client.
    // (It sends no envelope today; this pins the refusal, not that silence.)
    // The write itself may fail once the daemon has closed on us.
    let _ = c.send_line(&padded_request(CAP + 1));
    while let Ok(Some(l)) = c.read_line() {
        let v: Value = serde_json::from_str(&l).unwrap();
        assert_ne!(v.get("ok"), Some(&Value::Bool(true)), "served: {v}");
    }

    // The refusal is per-connection: the daemon itself is still up.
    let mut again = daemon::try_connect(&sock).expect("reconnect");
    let caps = again.request("core.capabilities", &json!({})).unwrap();
    assert_eq!(caps.get("ok"), Some(&Value::Bool(true)), "{caps}");

    drop((c, again));
    shutdown.store(true, Ordering::Relaxed);
    let _ = std::fs::remove_file(&db);
}

// ---- D74: the store is a read surface of the daemon itself -------------------

/// D74's socket half: any ordinary client can ask a running daemon which store
/// it owns, because `core.capabilities` carries `store`, read off the daemon
/// engine's own connection. Before this no route existed at all — the startup
/// banner did not say it, `config store` deliberately declined to guess (D47),
/// and capabilities did not carry it — so nobody could learn which file a
/// running daemon was writing to (2026-08-31 field test, finding #10).
#[test]
fn a_client_can_ask_a_running_daemon_which_store_it_owns() {
    let (db, sock) = unique_target();
    let shutdown = start_daemon(&db, &sock);

    let mut conn = daemon::try_connect(&sock).expect("connect");
    let response = conn
        .request("core.capabilities", &json!({}))
        .expect("capabilities over the socket");
    let store = response["result"]["store"]
        .as_str()
        .expect("a file-backed daemon must name its store");
    assert_eq!(
        std::fs::canonicalize(store).expect("the named store must exist"),
        std::fs::canonicalize(&db).expect("the fixture db exists"),
        "the daemon must name the file it actually opened, not a guess"
    );

    drop(conn);
    shutdown.store(true, Ordering::Relaxed);
    let _ = std::fs::remove_file(&db);
}
