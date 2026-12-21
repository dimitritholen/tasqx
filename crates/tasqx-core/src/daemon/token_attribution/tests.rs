//! What a tick measures. When it tries a task again is in `rebuild_and_retry`.

use serde_json::{json, Value};

use super::*;
use crate::daemon::tests::{add_task, shared, CLIENT_TEST_SEQ};

mod rebuild_and_retry;

fn attr_test_dir(label: &str) -> std::path::PathBuf {
    let n = CLIENT_TEST_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("tasqx-attr-{label}-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A Claude Code transcript with two in-window assistant lines (110 input,
/// 220 output between them) and one far-future line that any real window
/// excludes.
fn transcript(in_window_ts: &str) -> String {
    [
        format!(
            r#"{{"timestamp":"{in_window_ts}","message":{{"id":"a","model":"claude-opus-4-8","usage":{{"input_tokens":10,"output_tokens":20,"cache_read_input_tokens":3,"cache_creation_input_tokens":4}}}}}}"#
        ),
        format!(
            r#"{{"timestamp":"{in_window_ts}","message":{{"id":"b","model":"claude-opus-4-8","usage":{{"input_tokens":100,"output_tokens":200,"cache_read_input_tokens":0,"cache_creation_input_tokens":0}}}}}}"#
        ),
        r#"{"timestamp":"2099-01-01T00:00:00Z","message":{"id":"c","usage":{"input_tokens":9999,"output_tokens":9999}}}"#.to_string(),
    ]
    .join("\n")
}

fn complete(sh: &Shared, params: Value) {
    let g = lock_recover(&sh.engine);
    g.task_done(&params).unwrap();
}

fn count(sh: &Shared, sql: &str) -> i64 {
    let g = lock_recover(&sh.engine);
    g.conn().query_row(sql, [], |r| r.get(0)).unwrap()
}

const N_MEASUREMENTS: &str = "SELECT COUNT(*) FROM token_usage";

const N_ATTRIBUTED: &str = "SELECT COUNT(*) FROM events WHERE op = 'tokens.attributed'";

#[test]
fn attribution_tick_measures_a_completed_task_from_its_transcript() {
    let sh = shared(Engine::open_in_memory().unwrap());
    let dir = attr_test_dir("happy");
    // Claude Code names each transcript `<session-id>.jsonl`; naming the file
    // for the completion's session id is a verified correlation => HIGH.
    let path = dir.join("sess-1.jsonl");

    let id = add_task(&sh, "ship it");
    // Capture an instant AFTER creation and write the transcript at it; the
    // completion below closes the window at a later `now()`, so the sample is
    // provably inside [created, completed].
    let in_window = crate::clock::now().to_string();
    std::fs::write(&path, transcript(&in_window)).unwrap();
    complete(
        &sh,
        json!({
            "ref": id,
            "client": "claude-code",
            "session_id": "sess-1",
            "transcript_path": path.to_string_lossy(),
        }),
    );

    let mut errors = ErrorTransition::default();
    let mut retries = HashMap::new();
    let seen = attribution_tick(
        &sh,
        -1,
        crate::clock::now(),
        &attribution::attribute_one,
        &mut errors,
        &mut retries,
    )
    .unwrap();
    assert_ne!(seen, -1, "a clean tick adopts a real watermark");

    assert_eq!(count(&sh, N_MEASUREMENTS), 1, "one measurement stored");
    assert_eq!(count(&sh, N_ATTRIBUTED), 1, "one tokens.attributed marker");
    let (source, input, output, conf) = {
        let g = lock_recover(&sh.engine);
        g.conn()
            .query_row(
                "SELECT source, input_tokens, output_tokens, confidence FROM token_usage",
                [],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, i64>(1)?,
                        r.get::<_, i64>(2)?,
                        r.get::<_, String>(3)?,
                    ))
                },
            )
            .unwrap()
    };
    assert_eq!(source, "log-parse");
    assert_eq!(input, 110, "only the two in-window lines counted");
    assert_eq!(output, 220);
    assert_eq!(
        conf, "high",
        "explicit path + session id => high confidence"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// D247 (#4190): `tasqx work` puts `session_id` + `client` on the start
/// event only, and the user completes with a plain `tasqx done`. Both work
/// sessions are measured by the tick, each exactly once, a concurrent
/// Claude session in the same window is not, and `tokens.recompute`
/// leaves the one measurement as it is.
#[test]
fn a_plain_done_is_measured_from_every_work_session_since_the_previous_done() {
    let _guard = crate::tokens::DISCOVERY_ENV
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let sh = shared(Engine::open_in_memory().unwrap());
    let dir = attr_test_dir("work-sessions");
    let proj = dir.join("projects").join("proj");
    std::fs::create_dir_all(&proj).unwrap();

    let id = add_task(&sh, "work it");
    let start = |session: &str| {
        let g = lock_recover(&sh.engine);
        g.task_start(&json!({ "ref": id, "session_id": session, "client": "claude" }))
            .unwrap();
    };
    start("work-s1");
    {
        let g = lock_recover(&sh.engine);
        g.task_stop(&json!({ "ref": id })).unwrap();
    }
    start("work-s2");
    let in_window = crate::clock::now().to_string();
    let line = |msg: &str, input: u64| {
        format!(
            r#"{{"timestamp":"{in_window}","message":{{"id":"{msg}","usage":{{"input_tokens":{input},"output_tokens":1}}}}}}"#
        )
    };
    std::fs::write(proj.join("work-s1.jsonl"), line("m1", 100)).unwrap();
    std::fs::write(proj.join("work-s2.jsonl"), line("m2", 20)).unwrap();
    // Another Claude session running at the same time, on other work.
    std::fs::write(proj.join("other.jsonl"), line("m3", 3)).unwrap();
    complete(&sh, json!({ "ref": id }));

    let input_sum = |sh: &Shared| {
        count(
            sh,
            "SELECT COALESCE(SUM(input_tokens), 0) FROM token_usage WHERE source = 'log-parse'",
        )
    };
    crate::attribution::tests::with_isolated_roots(&dir, || {
        let mut errors = ErrorTransition::default();
        let mut retries = HashMap::new();
        for _ in 0..2 {
            attribution_tick(
                &sh,
                -1,
                crate::clock::now(),
                &attribution::attribute_one,
                &mut errors,
                &mut retries,
            )
            .unwrap();
        }
        assert_eq!(count(&sh, N_MEASUREMENTS), 1, "one measurement, once");
        assert_eq!(input_sum(&sh), 120, "both sessions, not the other one");

        let g = lock_recover(&sh.engine);
        g.token_recompute(&json!({ "dry_run": false })).unwrap();
    });
    assert_eq!(count(&sh, N_MEASUREMENTS), 1, "recompute keeps it once");
    assert_eq!(input_sum(&sh), 120, "recompute keeps both sessions");

    let _ = std::fs::remove_dir_all(&dir);
}

/// #218: enabling `tokens`/`otlp` on a store with months of history makes
/// EVERY unattributed completion pending on the first tick — 17
/// measurements and 430M tokens were banked with three lines of log
/// output, none mentioning it, while `tokens.recompute` (which only
/// downgrades a confidence field) is dry-run by default and prints a
/// per-task delta. `attribution_summary_line` is the pure half of the
/// fix: `attribution_tick` calls it once per tick and, when it comes back
/// `Some`, that is the line that goes to stderr — so a backlog banked in
/// one tick is announced instead of silent, without touching which
/// completions are eligible (the daemon-downtime catch-up this module's
/// header documents as free must keep working unbounded).
#[test]
fn attribution_summary_line_names_the_count_and_tokens_when_anything_was_attributed() {
    assert_eq!(
        attribution_summary_line(0, 0, false),
        None,
        "a tick that measured nothing has nothing to announce"
    );
    assert_eq!(
        attribution_summary_line(17, 430_169_017, true),
        Some("attributed 17 completions (430169017 tokens, confidence low)".to_string())
    );
    assert_eq!(
        attribution_summary_line(1, 500, false),
        Some("attributed 1 completion (500 tokens)".to_string()),
        "singular count, and no confidence note when nothing was low"
    );
}

#[test]
fn a_reopen_and_re_complete_is_attributed_again_not_suppressed_by_the_old_marker() {
    let sh = shared(Engine::open_in_memory().unwrap());
    let dir = attr_test_dir("reopen");

    let id = add_task(&sh, "ship it");

    // First completion + attribution: one measurement, one marker.
    let first_path = dir.join("sess-1.jsonl");
    std::fs::write(&first_path, transcript(&crate::clock::now().to_string())).unwrap();
    complete(
        &sh,
        json!({
            "ref": id,
            "client": "claude-code",
            "session_id": "sess-1",
            "transcript_path": first_path.to_string_lossy(),
        }),
    );
    let mut errors = ErrorTransition::default();
    let mut retries = HashMap::new();
    attribution_tick(
        &sh,
        -1,
        crate::clock::now(),
        &attribution::attribute_one,
        &mut errors,
        &mut retries,
    )
    .unwrap();
    assert_eq!(count(&sh, N_MEASUREMENTS), 1, "first completion attributed");
    assert_eq!(count(&sh, N_ATTRIBUTED), 1);

    // Reopen (bug found), do more work, complete again with a fresh session.
    {
        let g = lock_recover(&sh.engine);
        g.task_reopen(&json!({ "ref": id })).unwrap();
    }
    let second_path = dir.join("sess-2.jsonl");
    std::fs::write(&second_path, transcript(&crate::clock::now().to_string())).unwrap();
    complete(
        &sh,
        json!({
            "ref": id,
            "client": "claude-code",
            "session_id": "sess-2",
            "transcript_path": second_path.to_string_lossy(),
        }),
    );

    // The stale marker must NOT suppress the post-reopen session: the new
    // `done` sits past the old marker, so the tick re-attributes.
    attribution_tick(
        &sh,
        -1,
        crate::clock::now(),
        &attribution::attribute_one,
        &mut errors,
        &mut retries,
    )
    .unwrap();
    assert_eq!(
        count(&sh, N_MEASUREMENTS),
        2,
        "the post-reopen session is attributed, not silently lost"
    );
    assert_eq!(count(&sh, N_ATTRIBUTED), 2, "a fresh marker per completion");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_second_tick_is_an_idempotent_no_op() {
    let sh = shared(Engine::open_in_memory().unwrap());
    let dir = attr_test_dir("idem");
    let path = dir.join("session.jsonl");
    let id = add_task(&sh, "ship it");
    let in_window = crate::clock::now().to_string();
    std::fs::write(&path, transcript(&in_window)).unwrap();
    complete(
        &sh,
        json!({ "ref": id, "client": "claude-code", "transcript_path": path.to_string_lossy() }),
    );

    let mut errors = ErrorTransition::default();
    let mut retries = HashMap::new();
    let now = crate::clock::now();
    let seen = attribution_tick(
        &sh,
        -1,
        now,
        &attribution::attribute_one,
        &mut errors,
        &mut retries,
    )
    .unwrap();
    assert_eq!(count(&sh, N_MEASUREMENTS), 1);
    // A second tick must not duplicate the row or the marker.
    let seen2 = attribution_tick(
        &sh,
        seen,
        now,
        &attribution::attribute_one,
        &mut errors,
        &mut retries,
    )
    .unwrap();
    assert_eq!(count(&sh, N_MEASUREMENTS), 1, "no duplicate measurement");
    assert_eq!(count(&sh, N_ATTRIBUTED), 1, "no duplicate marker");
    // Once everything settles the tick is a pure no-op.
    assert_eq!(
        attribution_tick(
            &sh,
            seen2,
            now,
            &attribution::attribute_one,
            &mut errors,
            &mut retries
        )
        .unwrap(),
        seen2,
        "a settled tick neither rebuilds nor writes"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_unknown_client_terminates_with_a_zero_sample_marker() {
    let sh = shared(Engine::open_in_memory().unwrap());
    let id = add_task(&sh, "cursor work");
    // Cursor has no local logs and no parser: a correlation is present, so
    // the task is a candidate, but attribution finds nothing to store.
    complete(&sh, json!({ "ref": id, "client": "cursor" }));

    let mut errors = ErrorTransition::default();
    let mut retries = HashMap::new();
    attribution_tick(
        &sh,
        -1,
        crate::clock::now(),
        &attribution::attribute_one,
        &mut errors,
        &mut retries,
    )
    .unwrap();

    assert_eq!(
        count(&sh, N_MEASUREMENTS),
        0,
        "no measurement for an unknown tool"
    );
    assert_eq!(
        count(&sh, N_ATTRIBUTED),
        1,
        "but a marker so the task terminates"
    );
    // The marker records samples:0, not spend.
    let payload: String = {
        let g = lock_recover(&sh.engine);
        g.conn()
            .query_row(
                "SELECT payload FROM events WHERE op = 'tokens.attributed'",
                [],
                |r| r.get(0),
            )
            .unwrap()
    };
    assert!(payload.contains("\"samples\":0"), "{payload}");
}

#[test]
fn the_first_tick_catches_up_tasks_completed_before_the_loop_started() {
    let sh = shared(Engine::open_in_memory().unwrap());
    let dir = attr_test_dir("catchup");
    // Two tasks completed with correlation while no daemon (no tick) ran.
    let a = add_task(&sh, "task a");
    let b = add_task(&sh, "task b");
    let in_window = crate::clock::now().to_string();
    let pa = dir.join("a.jsonl");
    let pb = dir.join("b.jsonl");
    std::fs::write(&pa, transcript(&in_window)).unwrap();
    std::fs::write(&pb, transcript(&in_window)).unwrap();
    complete(
        &sh,
        json!({ "ref": a, "client": "claude-code", "transcript_path": pa.to_string_lossy() }),
    );
    complete(
        &sh,
        json!({ "ref": b, "client": "claude-code", "transcript_path": pb.to_string_lossy() }),
    );

    // The very first tick (seen = -1) is the whole-store catch-up scan.
    let mut errors = ErrorTransition::default();
    let mut retries = HashMap::new();
    attribution_tick(
        &sh,
        -1,
        crate::clock::now(),
        &attribution::attribute_one,
        &mut errors,
        &mut retries,
    )
    .unwrap();
    assert_eq!(
        count(&sh, N_MEASUREMENTS),
        2,
        "both backlog tasks attributed"
    );
    assert_eq!(count(&sh, N_ATTRIBUTED), 2);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_human_completion_without_correlation_is_never_attributed() {
    let sh = shared(Engine::open_in_memory().unwrap());
    let id = add_task(&sh, "just done");
    // `tasqx done 1` — no client, no session, no transcript.
    complete(&sh, json!({ "ref": id }));

    let mut errors = ErrorTransition::default();
    let mut retries = HashMap::new();
    let seen = attribution_tick(
        &sh,
        -1,
        crate::clock::now(),
        &attribution::attribute_one,
        &mut errors,
        &mut retries,
    )
    .unwrap();
    assert_ne!(seen, -1, "nothing failed");
    assert_eq!(
        count(&sh, N_ATTRIBUTED),
        0,
        "no correlation => not a candidate"
    );
}
