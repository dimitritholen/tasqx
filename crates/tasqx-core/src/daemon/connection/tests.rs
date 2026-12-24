//! What a client reads when the daemon stops under it.

use std::thread;
use std::time::Duration;

use super::*;
use crate::daemon::admission::Admission;
use crate::daemon::client::{try_connect, Frame};
use crate::daemon::events::poll_loop;
use crate::daemon::lock_recover;
use crate::daemon::socket::bind;
use crate::daemon::sync_host::tests::Fake;
use crate::daemon::tests::{client_test_socket, shared, with_deadline};
use crate::engine::Engine;

fn task_count(sh: &Shared) -> i64 {
    lock_recover(&sh.engine)
        .conn()
        .query_row("SELECT COUNT(*) FROM tasks", [], |r| r.get(0))
        .unwrap()
}

/// Serve exactly one connection through the real [`handle_conn`], so the
/// reader loop, the writer thread and the shutdown flag are the production
/// ones rather than a scripted stand-in.
fn serve_one_conn(socket: &str, sh: Shared) -> thread::JoinHandle<()> {
    let listener = bind(socket).expect("bind one-connection server");
    thread::spawn(move || {
        let stream = listener.accept().expect("accept one-connection client");
        let permit = Arc::new(Admission::new(1))
            .try_acquire()
            .expect("admission permit");
        handle_conn(stream, sh, permit);
    })
}

/// Shutdown must not turn a mutation into a *silent* one. The reader only
/// noticed the flag on a read timeout, so a request that arrived after
/// Ctrl-C was dispatched and committed — and then the writer's pre-write
/// shutdown check dropped the response, leaving the client with a bare EOF
/// (`daemon transport error`) for a write that actually landed.
#[test]
fn a_request_arriving_after_shutdown_is_refused_instead_of_committed_unanswered() {
    let socket = client_test_socket("shutdown-refusal");
    let sh = shared(Engine::open_in_memory().unwrap());
    sh.shutdown.store(true, Ordering::Relaxed);
    let server = serve_one_conn(&socket, sh.clone());

    let mut conn = try_connect(&socket).expect("connect to shutting-down daemon");
    let outcome = with_deadline("task.add after shutdown", move || {
        conn.request("task.add", &json!({ "title": "ship it" }))
    });

    let err = outcome.expect_err("a shutting-down daemon must refuse, not stay silent");
    assert_eq!(
        err.kind(),
        io::ErrorKind::ConnectionRefused,
        "the refusal must be a transport-level unavailability, got {err:?}"
    );
    assert!(
        err.to_string().contains("shutting down"),
        "the client must be told why: {err}"
    );
    assert_eq!(
        task_count(&sh),
        0,
        "a refused request must never have been dispatched"
    );

    server.join().expect("connection thread");
}

/// A connection that shutdown tears down before a request frame is READ
/// must still hear the refusal envelope before EOF.
///
/// Windows-gated because the mechanism is: the watchdog cancels the parked
/// read within a tick of the flag flipping, and the reader used to break
/// straight out of its timeout arm with nothing said — so a request already
/// on the wire was never read and the client got a bare EOF (#58's flake,
/// and the bare-EOF rounds of #245's hand reproduction). On Unix a parked
/// reader wakes only on the 30-second recv timeout, which no test should
/// sit through; an arriving frame wakes it and the top-of-loop refusal
/// answers, so the cancel-beats-frame race does not exist there.
#[cfg(windows)]
#[test]
fn a_shutdown_teardown_sends_the_refusal_before_eof() {
    let socket = client_test_socket("shutdown-teardown");
    let sh = shared(Engine::open_in_memory().unwrap());
    let server = serve_one_conn(&socket, sh.clone());

    let mut conn = try_connect(&socket).expect("connect before shutdown");
    // Let the server's reader park in its read before the flag flips, so
    // the teardown arm — not the top-of-loop check — is what must answer.
    thread::sleep(Duration::from_millis(50));
    sh.shutdown.store(true, Ordering::Relaxed);

    let frame = with_deadline("refusal on shutdown teardown", move || conn.next_frame())
        .expect("no read error")
        .expect("the teardown must say why before closing, never a bare EOF");
    match frame {
        Frame::Response(v) => {
            assert_eq!(
                v.pointer("/error/code").and_then(Value::as_str),
                Some("unavailable"),
                "the parting frame must be the shutdown refusal: {v}"
            );
            assert!(
                v.get("id").is_none(),
                "the refusal is transport-level and must stay id-less: {v}"
            );
        }
        Frame::Event(v) => panic!("the refusal must be a response frame, got event {v}"),
    }

    server.join().expect("connection thread");
}

/// Frames already queued when shutdown lands must still reach the socket.
/// The writer dequeued a line, saw the flag, and broke *before* writing it —
/// so the last response of every daemon stop was discarded even though the
/// transaction behind it had already committed.
#[test]
fn frames_queued_before_shutdown_are_flushed_not_discarded() {
    let socket = client_test_socket("shutdown-drain");
    let sh = shared(Engine::open_in_memory().unwrap());
    let server = serve_one_conn(&socket, sh.clone());

    let mut conn = try_connect(&socket).expect("connect subscriber");
    let (ready_tx, ready_rx) = mpsc::channel();
    let (frame_tx, frame_rx) = mpsc::channel();
    thread::spawn(move || {
        conn.subscribe().expect("subscribe ack");
        ready_tx.send(()).expect("hand the test its cue");
        let _ = frame_tx.send(conn.next_frame());
    });
    ready_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("subscribe must be acked");

    // Ctrl-C, then a frame that was already committed to the queue: the
    // ordering the daemon hits on every stop with in-flight work.
    sh.shutdown.store(true, Ordering::Relaxed);
    let notif = json!({
        "tasqx": crate::API_VERSION,
        "event": "task.changed",
        "data": { "op": "add", "short_id": 7 },
    });
    sh.hub.broadcast(&format!("{notif}\n"));

    let frame = frame_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("a queued frame must still be written during shutdown")
        .expect("no read error")
        .expect("no EOF before the queued frame");
    assert!(
        matches!(frame, Frame::Event(ref e) if e["data"]["short_id"] == 7),
        "the queued event must arrive intact"
    );

    server.join().expect("connection thread");
}

/// D357: an import by path does its file work before it asks for the engine
/// lock, so one that is refused over its files answers while another client
/// holds the store.
#[test]
fn an_import_reads_its_folder_while_another_call_holds_the_engine() {
    let socket = client_test_socket("import-before-lock");
    let sh = shared(Engine::open_in_memory().unwrap());
    let server = serve_one_conn(&socket, sh.clone());
    let mut conn = try_connect(&socket).expect("connect");
    let gone = std::env::temp_dir().join("tasqx-import-before-lock-no-such-folder");

    let held = lock_recover(&sh.engine);
    let answer = with_deadline("memory.import of a missing folder", move || {
        let answer = conn.request("memory.import", &json!({ "path": gone.to_str().unwrap() }));
        drop(conn);
        answer
    });
    drop(held);
    let answer = answer.expect("the refusal arrives while the lock is held");
    assert_eq!(answer["error"]["code"], "bad_request", "{answer}");
    sh.shutdown.store(true, Ordering::Relaxed);
    let _ = server.join();
}

/// D379: how sync stands is known without the engine, and that holds for the
/// next request on the same connection too. An event that such an answer does
/// not push comes with the next look of the poller.
#[test]
fn what_needs_no_engine_does_not_wait_for_it_afterwards_and_loses_no_event() {
    let socket = client_test_socket("no-engine");
    let mut sh = shared(Engine::open_in_memory().unwrap());
    sh.sync = Some(Arc::new(Fake::default()));
    let server = serve_one_conn(&socket, sh.clone());
    let mut conn = try_connect(&socket).expect("connect");

    let taken = lock_recover(&sh.engine);
    taken.task_add(&json!({ "title": "Meanwhile" })).unwrap();
    let mut conn = with_deadline("the methods of the host", move || {
        conn.subscribe().expect("subscribe ack");
        for (method, params) in [
            ("sync.status", json!({})),
            ("sync.start", json!({})),
            ("sync.automatic", json!({ "on": true })),
            ("sync.status", json!({})),
        ] {
            conn.request(method, &params).expect(method);
        }
        conn
    });
    drop(taken);

    let (poller, stop) = (sh.clone(), Arc::clone(&sh.shutdown));
    let poller = thread::spawn(move || poll_loop(poller, stop));
    let frame = with_deadline("the event of the task", move || conn.next_frame());
    let Ok(Some(Frame::Event(told))) = frame else {
        panic!("no event came");
    };
    assert_eq!(told["data"]["op"], "add", "{told}");
    sh.shutdown.store(true, Ordering::Relaxed);
    poller.join().expect("poller");
    server.join().expect("connection thread");
}
