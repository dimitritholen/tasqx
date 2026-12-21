//! What a daemon writes down about itself: the component that stopped it, its
//! retirement marker and its log lines.

use crate::support::{
    fatal_message, ok, serve_result, start_daemon_observing_failure, start_daemon_observing_result,
    unique_dir, unique_target, SLOW_NOT_BROKEN,
};
use serde_json::json;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;
use tasqx_core::daemon;
use tasqx_core::log::Logger;
use tasqx_core::Engine;

#[test]
fn background_store_failure_stops_the_daemon_with_context() {
    let (db, sock) = unique_target();
    let (shutdown, result_rx, server) = start_daemon_observing_failure(&db, &sock, false);

    let breaker = Engine::open(&db).expect("open breaker connection");
    breaker
        .conn()
        .execute_batch("DROP TABLE events")
        .expect("damage event schema");
    drop(breaker);

    let message = fatal_message(&result_rx, &shutdown, server);
    // Deliberately an OR, not two tests. Losing `events` wholesale breaks the
    // poller's `pump` AND every read the reminder tick makes (`max_event_rowid`,
    // `reminded_keys` inside `rebuild`, its own `pump`); the two threads race for
    // the single-slot fatal channel and either may win. The isolation trick used
    // by the test in `attribution` — damage one *column* only one component
    // reads — has no counterpart here: poller and scheduler read the same
    // columns of the same two tables.
    assert!(
        message.contains("event poller") || message.contains("reminder scheduler"),
        "failure must identify the background component: {message}"
    );
    let _ = std::fs::remove_file(&db);
}

/// D74's tombstone half: an idle retirement — and only an idle retirement —
/// records itself where [`daemon::DaemonOptions::retired_marker`] said to,
/// naming the socket, the store and the instant, so the first command after
/// the transition can report that its target changed instead of switching
/// silently (#246's sixty-second fuse, #255's missing announcement).
#[test]
fn an_idle_retirement_records_itself_where_the_options_said_to() {
    let (db, sock) = unique_target();
    let marker = std::env::temp_dir().join(format!(
        "tasqx-test-retired-{}-{}",
        std::process::id(),
        sock.replace(['\\', '/', ':'], "_")
    ));
    let _ = std::fs::remove_file(&marker);
    let (shutdown, result_rx, server) = start_daemon_observing_result(
        &db,
        &sock,
        daemon::DaemonOptions {
            idle_timeout: Some(Duration::from_millis(400)),
            retired_marker: Some(marker.clone()),
            ..Default::default()
        },
    );

    let outcome = serve_result(&result_rx, Duration::from_secs(20));
    shutdown.store(true, Ordering::Relaxed);
    server.join().expect("server thread");
    outcome
        .expect("an idle daemon must return from serve")
        .expect("idle shutdown is an ordinary stop");

    let body = std::fs::read_to_string(&marker).expect("the retirement must be recorded");
    assert!(
        body.lines().any(|l| l == format!("socket {sock}")),
        "the marker must record the address it retired from, verbatim: {body}"
    );
    let recorded = body
        .lines()
        .find_map(|l| l.strip_prefix("store "))
        .expect("the marker must record the store the daemon owned");
    assert_eq!(
        std::fs::canonicalize(recorded).expect("the recorded store must exist"),
        std::fs::canonicalize(&db).expect("the fixture db exists"),
        "the recorded store must be the daemon's own file: {body}"
    );
    assert!(
        body.lines().any(|l| l.starts_with("retired ")),
        "the marker must record when, so a late reader is not told an old \
         transition as news: {body}"
    );

    let _ = std::fs::remove_file(&marker);
    let _ = std::fs::remove_file(&db);
}

/// The restraint that makes the tombstone meaningful: a Ctrl-C is the
/// operator's own act, and a daemon stopped that way leaves no note — a marker
/// written on every stop would make the retirement report a lie about
/// transitions nobody needs announced.
#[test]
fn a_ctrl_c_stop_leaves_no_retirement_marker() {
    let (db, sock) = unique_target();
    let marker = std::env::temp_dir().join(format!(
        "tasqx-test-ctrlc-{}-{}",
        std::process::id(),
        sock.replace(['\\', '/', ':'], "_")
    ));
    let _ = std::fs::remove_file(&marker);
    let (shutdown, result_rx, server) = start_daemon_observing_result(
        &db,
        &sock,
        daemon::DaemonOptions {
            retired_marker: Some(marker.clone()),
            ..Default::default()
        },
    );

    // The Ctrl-C path: the flag, not the idle clock.
    shutdown.store(true, Ordering::Relaxed);
    serve_result(&result_rx, Duration::from_secs(20))
        .expect("a flagged daemon must return from serve")
        .expect("a clean stop");
    server.join().expect("server thread");

    assert!(
        !marker.exists(),
        "a deliberate stop must not be recorded as a retirement"
    );
    let _ = std::fs::remove_file(&db);
}

#[derive(Default)]
struct CollectingLogger {
    entries: Mutex<Vec<(String, String)>>,
}

impl CollectingLogger {
    fn entries(&self) -> Vec<(String, String)> {
        self.entries.lock().unwrap().clone()
    }
}

impl Logger for CollectingLogger {
    fn log(&self, component: &str, message: &str) {
        self.entries
            .lock()
            .unwrap()
            .push((component.to_string(), message.to_string()));
    }
}

#[test]
fn a_daemon_writes_its_log_lines_through_the_configured_logger() {
    let (db, sock) = unique_target();
    let logger = Arc::new(CollectingLogger::default());
    let (shutdown, result_rx, server) = start_daemon_observing_result(
        &db,
        &sock,
        daemon::DaemonOptions {
            logger: logger.clone(),
            ..Default::default()
        },
    );

    shutdown.store(true, Ordering::Relaxed);
    serve_result(&result_rx, Duration::from_secs(20))
        .expect("a flagged daemon must return from serve")
        .expect("a clean stop");
    server.join().expect("server thread");

    let entries = logger.entries();
    let want_msg = format!("listening on {sock} (Ctrl-C to stop)");
    assert!(
        entries
            .iter()
            .any(|(component, msg)| component == "daemon" && msg == &want_msg),
        "expected daemon listening log entry, got: {entries:?}"
    );
    // The `tasqx daemon: ` prefix the default sink adds is `log::format_line`'s,
    // which is crate-private (D283) and pinned by log.rs's own unit tests.
    let _ = std::fs::remove_file(&db);
}

/// A two-turn Codex rollout whose second `last_token_usage` disagrees with
/// the cumulative delta: the drift case `tokens::codex` warns about.
fn mismatched_codex_rollout(ts: &str) -> String {
    let line = |total: (u64, u64, u64, u64), last: (u64, u64, u64, u64)| {
        let block = |t: (u64, u64, u64, u64)| {
            format!(
                r#"{{"input_tokens":{},"cached_input_tokens":{},"output_tokens":{},"reasoning_output_tokens":0,"total_tokens":{}}}"#,
                t.0, t.1, t.2, t.3
            )
        };
        format!(
            r#"{{"timestamp":"{ts}","type":"event_msg","payload":{{"type":"token_count","info":{{"total_token_usage":{},"last_token_usage":{}}}}}}}"#,
            block(total),
            block(last)
        )
    };
    format!(
        "{}\n{}\n",
        line((100, 10, 5, 105), (100, 10, 5, 105)),
        line((300, 20, 13, 313), (999, 0, 999, 1998)),
    )
}

/// Codex review of #367: the drift warning went straight to stderr during
/// daemon attribution, past `DaemonOptions::logger`, and its stderr line had
/// gained a `tasqx tokens: ` prefix it never had. It reaches the configured
/// sink, and the line the default sink would write is the legacy one, byte
/// for byte.
#[test]
fn a_codex_drift_warning_during_attribution_reaches_the_configured_logger() {
    let (db, sock) = unique_target();
    let dir = unique_dir("codex-drift");
    let path = dir.join("rollout-drift.jsonl");
    let logger = Arc::new(CollectingLogger::default());
    let (shutdown, result_rx, server) = start_daemon_observing_result(
        &db,
        &sock,
        daemon::DaemonOptions {
            logger: logger.clone(),
            tokens_enabled: true,
            ..Default::default()
        },
    );
    let mut c = daemon::try_connect(&sock).expect("connect");
    let add = c.request("task.add", &json!({ "title": "drift" })).unwrap();
    let id = ok(&add)["short_id"].as_i64().unwrap();
    std::fs::write(
        &path,
        mismatched_codex_rollout(&tasqx_core::datetime::now()),
    )
    .unwrap();
    ok(&c
        .request(
            "task.done",
            &json!({
                "ref": id,
                "client": "codex",
                "transcript_path": path.to_string_lossy(),
            }),
        )
        .unwrap());

    let want = format!(
        "codex token-count drift in {}: Δtotal CodexUsage {{ input: 200, cached: 10, output: 8, total: 208 }} \
         != last_token_usage CodexUsage {{ input: 999, cached: 0, output: 999, total: 1998 }}; \
         using the authoritative delta",
        path.display()
    );
    let deadline = std::time::Instant::now() + SLOW_NOT_BROKEN;
    let drift = loop {
        let found = logger
            .entries()
            .into_iter()
            .find(|(_, msg)| msg.starts_with("codex token-count drift"));
        if let Some(found) = found {
            break found;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "no drift warning reached the configured logger: {:?}",
            logger.entries()
        );
        thread::sleep(Duration::from_millis(20));
    };
    // The empty component is what makes the default sink write the line
    // bare, with no `tasqx <component>: ` prefix: the legacy stderr bytes.
    assert_eq!(
        drift.0, "",
        "the drift line keeps its legacy unprefixed form"
    );
    assert_eq!(drift.1, want);

    shutdown.store(true, Ordering::Relaxed);
    serve_result(&result_rx, SLOW_NOT_BROKEN)
        .expect("a flagged daemon must return from serve")
        .expect("a clean stop");
    server.join().expect("server thread");
    let _ = std::fs::remove_file(&db);
    let _ = std::fs::remove_dir_all(&dir);
}
