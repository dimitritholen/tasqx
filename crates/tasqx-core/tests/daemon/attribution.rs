//! Token attribution over the daemon (§10, #17).

use crate::support::{
    fatal_message, ok, serve_result, start_daemon_observing_failure, start_daemon_observing_result,
    start_daemon_with_options, subscribe_events, unique_dir, unique_target, wait_for_op,
    wait_for_op_within,
};
use serde_json::json;
use std::sync::atomic::Ordering;
use std::thread;
use std::time::Duration;
use tasqx_core::daemon;
use tasqx_core::{dispatch, Engine};

/// A Claude Code transcript with two in-window lines (110 input / 220 output)
/// and one far-future line every real window excludes.
fn transcript(in_window_ts: &str) -> String {
    [
        format!(
            r#"{{"timestamp":"{in_window_ts}","message":{{"id":"a","model":"claude-opus-4-8","usage":{{"input_tokens":10,"output_tokens":20,"cache_read_input_tokens":0,"cache_creation_input_tokens":0}}}}}}"#
        ),
        format!(
            r#"{{"timestamp":"{in_window_ts}","message":{{"id":"b","model":"claude-opus-4-8","usage":{{"input_tokens":100,"output_tokens":200,"cache_read_input_tokens":0,"cache_creation_input_tokens":0}}}}}}"#
        ),
        r#"{"timestamp":"2099-01-01T00:00:00Z","message":{"id":"c","usage":{"input_tokens":9999,"output_tokens":9999}}}"#.to_string(),
    ]
    .join("\n")
}

/// The headless verification surface for attribution: a correlated completion,
/// with `[tokens] enabled`, must reach a `watch` subscriber as an ordinary
/// `tokens.attributed` push and leave a stored `log-parse` measurement on the
/// task — with no OS transport and no client `expected_rev` bump.
#[test]
fn a_correlated_completion_yields_a_stored_measurement_and_a_push() {
    let (db, sock) = unique_target();
    let dir = unique_dir("push");
    // Claude Code names each transcript `<session-id>.jsonl`; naming the fixture
    // for the completion's session id makes this a *verified* correlation => HIGH.
    let path = dir.join("sess-1.jsonl");

    let shutdown =
        start_daemon_with_options(&db, &sock, daemon::DaemonOptions::default().notifier, true);
    let rx = subscribe_events(&sock);
    let mut c = daemon::try_connect(&sock).expect("connect");

    let add = c
        .request("task.add", &json!({ "title": "ship it" }))
        .unwrap();
    let id = ok(&add)["short_id"].as_i64().unwrap();

    // An instant captured after creation and before completion is provably
    // inside the task's [created, completed] window.
    let in_window = tasqx_core::datetime::now();
    std::fs::write(&path, transcript(&in_window)).unwrap();

    let done = c
        .request(
            "task.done",
            &json!({
                "ref": id,
                "client": "claude-code",
                "session_id": "sess-1",
                "transcript_path": path.to_string_lossy(),
            }),
        )
        .unwrap();
    let rev_after_done = ok(&done);
    let _ = rev_after_done; // completion succeeds; attribution runs afterwards.

    // Async attribution lands on the event stream.
    let evt = wait_for_op(&rx, "tokens.attributed");
    assert_eq!(evt["data"]["short_id"], json!(id));

    // The measurement is stored and visible on task.get.
    let got = c.request("task.get", &json!({ "ref": id })).unwrap();
    let result = ok(&got);
    let tokens = result["tokens"].as_array().expect("tokens array");
    assert_eq!(tokens.len(), 1, "exactly one measurement, got {tokens:?}");
    assert_eq!(tokens[0]["source"], json!("log-parse"));
    assert_eq!(tokens[0]["input_tokens"], json!(110), "in-window only");
    assert_eq!(tokens[0]["output_tokens"], json!(220));
    assert_eq!(tokens[0]["confidence"], json!("high"));

    shutdown.store(true, Ordering::Relaxed);
    let _ = std::fs::remove_file(&db);
    let _ = std::fs::remove_dir_all(&dir);
}

/// With the opt-in OFF (the default), the attribution thread is never spawned:
/// a correlated completion is left un-attributed.
///
/// A negative assertion needs two things a stopwatch cannot give it: the
/// measurement must be unable to land after the read, and the completion must be
/// one that WOULD have been measured, or the test passes on a fixture nothing
/// could have attributed. Both come from sequencing here.
///
/// **Nothing can land after the read.** The opted-out daemon is stopped and
/// JOINED before the store is read, so "no measurement" is a fact about a
/// returned process rather than a race with a running one. No budget defends it
/// and none can invalidate it.
///
/// **The fixture is provably measurable.** After that read, a second daemon with
/// the opt-in ON opens the SAME store and attributes that very completion — the
/// catch-up-on-start rebuild `attribution_loop` documents. That is what makes
/// the emptiness a statement about the gate instead of about the transcript.
///
/// **What is left, and stated rather than hidden.** The one thing no observable
/// outside the process can establish is that a thread which does not exist would
/// have run by now. What bounds it is the daemon's OWN barrier: a second task
/// whose reminder ripens a second after the completion, delivered by this
/// daemon's own reminder loop, in this daemon's own process, under this
/// machine's actual load — where an attribution tick is 500 ms and the first
/// tick rebuilds the pending set from the whole store. It is the idiom
/// `a_restarted_daemon_does_not_refire_an_already_reminded_reminder` uses one
/// screen up, and the inference is between two sibling loops in one process
/// rather than between two machines' worth of scheduling.
///
/// **The usage line is placed inside the window by arithmetic, not by a clock
/// read.** The task's `created` and `completed` are read back out of the store
/// after the completion, and the transcript is stamped with their midpoint, so
/// containment is a property of two stored values rather than of the machine's
/// clock running forward between two reads — which on this machine it does not
/// always do. The first cut stamped the line with a `util::now()` taken between
/// the creation and the completion, and one stress run in 25 caught it: the
/// daemon reported "no usage in window yet" for a file whose lines sat just
/// outside a window nothing could widen, and the poll below timed out on a
/// daemon that was working correctly. What is left of that exposure is named in
/// the assertion beside the arithmetic — if the store itself recorded a
/// completion before its own creation, the window is empty and the test says so
/// in those words instead of blaming attribution.
///
/// #502: the control used to be a *concurrent* second daemon on its own store,
/// whose `tokens.attributed` push was read as a clock for this one. That is an
/// ordering between two independent processes, and the 5 s `wait_for_op` budget
/// riding on it made a loaded runner red — while the coverage job
/// (`cargo llvm-cov --all-targets`) runs this very test under instrumentation.
/// Proving both halves on one store needs no cross-daemon ordering at all.
#[test]
fn attribution_does_not_run_when_the_opt_in_is_off() {
    let (db, sock) = unique_target();
    let dir = unique_dir("off");
    let path = dir.join("session.jsonl");

    // Observed rather than detached: everything below rests on this daemon
    // being demonstrably gone, which is a return value, not an elapsed time.
    let (shutdown, result_rx, server) = start_daemon_observing_result(
        &db,
        &sock,
        daemon::DaemonOptions {
            tokens_enabled: false, // the default, spelled out because it is the subject
            ..Default::default()
        },
    );
    let rx = subscribe_events(&sock);
    let mut c = daemon::try_connect(&sock).expect("connect");

    let add = c
        .request("task.add", &json!({ "title": "ship it" }))
        .unwrap();
    let id = ok(&add)["short_id"].as_i64().unwrap();

    // Completed against a transcript that does not exist yet, which is the real
    // shape and not a convenience: `tasqx done` runs inside the agent turn whose
    // usage it wants to count, and that turn's line is not written until the turn
    // ends (#73), so the daemon reads an absent transcript as "not yet".
    c.request(
        "task.done",
        &json!({
            "ref": id,
            "client": "claude-code",
            "transcript_path": path.to_string_lossy(),
        }),
    )
    .unwrap();

    // The window is read back OUT OF THE STORE and the usage line placed inside
    // it by arithmetic — see the doc comment for why no clock is read here.
    let got = c.request("task.get", &json!({ "ref": id })).unwrap();
    let window = ok(&got);
    let created: jiff::Timestamp = window["created"]
        .as_str()
        .expect("a task carries its created")
        .parse()
        .expect("created parses");
    let completed: jiff::Timestamp = window["completed"]
        .as_str()
        .expect("a completed task carries its completed")
        .parse()
        .expect("completed parses");
    assert!(
        completed > created,
        "the store recorded a completion before its own creation ({created} .. {completed}): \
         the clock stepped backwards mid-test, and no sample timestamp is inside that window"
    );
    let half =
        jiff::SignedDuration::from_nanos((completed.duration_since(created).as_nanos() / 2) as i64);
    std::fs::write(&path, transcript(&(created + half).to_string())).unwrap();

    // The barrier comes last, so the second of background loops it bounds is a
    // second in which everything an attribution pass needs is already in place.
    let at = tasqx_core::clock::now() + jiff::SignedDuration::from_millis(1000);
    let barrier = c
        .request(
            "task.add",
            &json!({ "title": "the barrier", "remind": at.to_string() }),
        )
        .unwrap();
    ok(&barrier);
    wait_for_op_within(&rx, "reminded", Duration::from_secs(30));

    // Stop it and watch it go. Everything after this reads a store nothing is
    // writing to.
    drop(c);
    shutdown.store(true, Ordering::Relaxed);
    serve_result(&result_rx, Duration::from_secs(20))
        .expect("the opted-out daemon must return when it is asked to stop")
        .expect("an asked-for stop is an ordinary stop");
    server.join().expect("server thread");

    let unattributed = {
        let e = Engine::open(&db).expect("open the store the daemon left behind");
        let got = dispatch(&e, "task.get", &json!({ "ref": id })).expect("task.get");
        got["tokens"].as_array().expect("tokens array").len()
    };
    assert_eq!(
        unattributed, 0,
        "attribution must stay off without the opt-in, and the only daemon that \
         could have written one has already returned"
    );

    // The same completion, the same store, the opt-in ON.
    let (_, on_sock) = unique_target();
    let on_shutdown = start_daemon_with_options(
        &db,
        &on_sock,
        daemon::DaemonOptions::default().notifier,
        true,
    );
    let mut on_c = daemon::try_connect(&on_sock).expect("connect the opted-in daemon");
    // Polled, not waited on: the completion was already in the store when this
    // daemon opened it, so its catch-up pass can finish before any subscription
    // could exist. The stored measurement is this half's claim; the push that
    // accompanies it is `a_correlated_completion_yields_a_stored_measurement_and_a_push`'s.
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    let measured = loop {
        let got = on_c.request("task.get", &json!({ "ref": id })).unwrap();
        let tokens = ok(&got)["tokens"].as_array().expect("tokens array").clone();
        if !tokens.is_empty() {
            break tokens;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the opted-in daemon never attributed the completion the opted-out one left, \
             so the fixture above proves nothing"
        );
        thread::sleep(Duration::from_millis(100));
    };
    assert_eq!(
        measured.len(),
        1,
        "exactly one measurement, written by the daemon that was allowed to: {measured:?}"
    );
    assert_eq!(measured[0]["source"], json!("log-parse"));
    assert_eq!(measured[0]["input_tokens"], json!(110), "in-window only");

    on_shutdown.store(true, Ordering::Relaxed);
    let _ = std::fs::remove_file(&db);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A fatal store fault inside the attribution thread must stop the daemon and
/// name **that** component — the supervision contract for the third background
/// thread, which no other test reaches (`serve` leaves
/// `tokens_enabled` false, so the thread is never even spawned).
///
/// Two things make this deterministic:
///
/// 1. **Column-level damage.** `pending_attributions_located` prepares
///    `SELECT entity_id, payload, ts, rowid FROM events`; the poller's `pump`
///    selects `rowid, entity, entity_id, op` and the reminder tick reads
///    `entity_id, payload` (`reminded_keys`) plus the `tasks` columns. So `ts`
///    is read by attribution and by nothing else in the background — removing it
///    kills exactly one thread, and at *prepare* time, so it cannot depend on
///    which rows exist. Dropping a whole table instead would take the poller
///    down first (it ticks every 400ms against attribution's 500ms) and the
///    assertion below would name the wrong component.
/// 2. **A pinned cursor.** A tick short-circuits when the event rowid has not
///    moved, and no further event can be appended once `events` is damaged. The
///    completion below therefore points at a transcript that will never exist:
///    that is the *transient* branch, which leaves the task in the pending set
///    and makes the tick return `-1`, so every subsequent tick rebuilds and
///    reaches the damaged query.
///
/// Not covered on purpose: the `event pump` site in the connection handler. Its
/// mutation is near-redundant — the poller runs the identical `pump` against the
/// same store and reports fatal within ~400ms of any fault the pump can hit.
#[test]
fn attribution_store_failure_stops_the_daemon_naming_token_attribution() {
    let (db, sock) = unique_target();
    let dir = unique_dir("fatal");
    // Deliberately never written: `compute_attribution` treats an absent explicit
    // transcript as transient (it lags the completion hook in real runs) and
    // retries for 24h, which is exactly the "stays pending" state we want.
    let never_flushed = dir.join("never-flushed.jsonl");

    let (shutdown, result_rx, server) = start_daemon_observing_failure(&db, &sock, true);
    let mut c = daemon::try_connect(&sock).expect("connect");
    let add = c
        .request("task.add", &json!({ "title": "pin the pending set" }))
        .unwrap();
    let id = ok(&add)["short_id"].as_i64().unwrap();
    c.request(
        "task.done",
        &json!({
            "ref": id,
            "client": "claude-code",
            "transcript_path": never_flushed.to_string_lossy(),
        }),
    )
    .unwrap();

    let breaker = Engine::open(&db).expect("open breaker connection");
    breaker
        .conn()
        .execute_batch("ALTER TABLE events DROP COLUMN ts")
        .expect("damage the column only attribution reads");
    drop(breaker);

    let message = fatal_message(&result_rx, &shutdown, server);
    assert!(
        message.contains("token attribution"),
        "the fatal must name the attribution component, got: {message}"
    );
    let _ = std::fs::remove_file(&db);
    let _ = std::fs::remove_dir_all(&dir);
}
