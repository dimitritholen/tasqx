//! `tokens.recompute`'s backfill through `locate` (D188, #817).
//!
//! A self-reported task with NO log-parse row of its own is out of
//! `classify_task`'s `stored`-keyed scope entirely; these tests exercise the
//! separate `locate` path `token_recompute` runs for exactly that gap. Here: which
//! tasks it takes, and what `--apply` writes for them.

use crate::common::{count, engine};
use crate::support::{
    b4c, claude_line, complete_task_call, compute_attribution, pending_entries, pin_created,
    pin_done_client_only, scratch_dir, task_uuid, with_isolated_home, LOCATE_ENV,
};
use serde_json::json;
use tasqx_core::{dispatch, Engine};

/// A self-reported, done task with no log-parse row and no explicit
/// `transcript_path` — a `locate` candidate — with a Claude Code session file
/// under `dir` holding its own `tasqx_complete_task` call plus one usage line,
/// both timestamped inside `[window_start, window_end]`
/// (`2026-07-24T10:00:00Z..10:10:00Z`).
fn seeded_locate_candidate(dir: &std::path::Path) -> (Engine, i64, String) {
    let e = engine();
    let sid = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"]
        .as_i64()
        .unwrap();
    e.task_done(&json!({
        "ref": sid, "client": "claude-code", "input_tokens": 50, "output_tokens": 90,
    }))
    .unwrap();
    let uuid = task_uuid(&e, &json!(sid));
    pin_created(&e, &uuid, "2026-07-24T10:00:00Z");
    pin_done_client_only(&e, &uuid, "2026-07-24T10:10:00Z", "claude-code");

    let proj = dir.join("projects").join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::write(
        proj.join("sess-1.jsonl"),
        format!(
            "{}\n{}\n",
            claude_line("2026-07-24T10:05:00Z", "m1", 400, 105_000, 43_000_000, 0),
            complete_task_call("2026-07-24T10:09:30Z", "m2", sid),
        ),
    )
    .unwrap();

    (e, sid, uuid)
}

/// (a) D188 backfill: a dry-run lists `locate` with the transcript's own
/// buckets; `--apply` appends a fresh HIGH log-parse row beside the untouched
/// self-report, and the task's rolled-up total (`fresh_tokens`, D188's
/// best-confidence aggregation) reads the transcript, not the self-report.
#[test]
fn locate_dry_run_lists_the_transcript_and_apply_supersedes_the_self_report() {
    let dir = scratch_dir("locate-found");
    let _guard = LOCATE_ENV.lock().unwrap_or_else(|e| e.into_inner());
    let (e, sid, uuid) = with_isolated_home(&dir, || seeded_locate_candidate(&dir));

    let dry = with_isolated_home(&dir, || {
        dispatch(&e, "tokens.recompute", &json!({})).unwrap()
    });
    let entry = dry["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["task"] == sid)
        .unwrap_or_else(|| panic!("task #{sid} in report: {dry}"));
    assert_eq!(entry["action"], "locate", "{dry}");
    assert_eq!(entry["before"], b4c(0, 0, 0, 0), "{dry}");
    assert_eq!(entry["after"], b4c(400, 105_000, 43_000_000, 0), "{dry}");
    assert_eq!(
        count(
            &e,
            "SELECT COUNT(*) FROM token_usage WHERE source = 'log-parse'"
        ),
        0,
        "dry-run writes nothing"
    );

    let applied = with_isolated_home(&dir, || {
        dispatch(&e, "tokens.recompute", &json!({ "dry_run": false })).unwrap()
    });
    assert_eq!(applied["tasks"], dry["tasks"], "apply performs the plan");

    let rows: Vec<(String, String, i64, i64)> = {
        let mut stmt = e
            .conn()
            .prepare(
                "SELECT source, confidence, input_tokens, output_tokens FROM token_usage \
                 WHERE task_id = ?1 ORDER BY id",
            )
            .unwrap();
        stmt.query_map([&uuid], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })
        .unwrap()
        .map(Result::unwrap)
        .collect()
    };
    assert_eq!(
        rows,
        vec![
            ("self-report".to_string(), "medium".to_string(), 50, 90),
            ("log-parse".to_string(), "high".to_string(), 400, 105_000),
        ],
        "the self-report stays for audit, superseded by a fresh HIGH row"
    );

    // D188's aggregation: the roll-up counts only the best tier present.
    let got = e.task_get(&json!({ "ref": sid })).unwrap();
    assert_eq!(
        got["fresh_tokens"], 105_400,
        "the transcript's own numbers, not summed with the self-report: {got}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// (b) A second `--apply` over an already-located task is a no-op: the row it
/// wrote last time has no explicit `transcript_path` to re-verify against, so
/// `classify_task`'s generic "missing evidence" fallback must not treat it as
/// drift and downgrade it, nor treat it as a fresh conflict with its own
/// self-report (D188 parity, #817).
#[test]
fn locate_second_apply_is_a_no_op() {
    let dir = scratch_dir("locate-idempotent");
    let _guard = LOCATE_ENV.lock().unwrap_or_else(|e| e.into_inner());
    let (e, sid, uuid) = with_isolated_home(&dir, || seeded_locate_candidate(&dir));
    with_isolated_home(&dir, || {
        dispatch(&e, "tokens.recompute", &json!({ "dry_run": false })).unwrap()
    });
    let rows_after_first = count(
        &e,
        &format!("SELECT COUNT(*) FROM token_usage WHERE task_id='{uuid}'"),
    );

    let second = with_isolated_home(&dir, || {
        dispatch(&e, "tokens.recompute", &json!({ "dry_run": false })).unwrap()
    });
    let entry = second["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["task"] == sid)
        .unwrap_or_else(|| panic!("task #{sid} in second report: {second}"));
    assert_eq!(entry["action"], "unchanged", "{second}");
    assert_eq!(
        count(
            &e,
            &format!("SELECT COUNT(*) FROM token_usage WHERE task_id='{uuid}'")
        ),
        rows_after_first,
        "no row added, and the located HIGH row is not deleted"
    );
    assert_eq!(
        count(
            &e,
            &format!(
                "SELECT COUNT(*) FROM token_usage WHERE task_id='{uuid}' AND source='log-parse' \
                 AND confidence='high'"
            )
        ),
        1,
        "the located row survives untouched"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// (c) Nothing located: `skipped`, with a reason, and nothing written.
#[test]
fn locate_skips_a_self_reported_task_with_no_located_transcript() {
    let dir = scratch_dir("locate-nothing");
    std::fs::create_dir_all(&dir).unwrap(); // isolated root, deliberately empty
    let _guard = LOCATE_ENV.lock().unwrap_or_else(|e| e.into_inner());

    let e = engine();
    let sid = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"]
        .as_i64()
        .unwrap();
    e.task_done(&json!({
        "ref": sid, "client": "claude-code", "input_tokens": 5, "output_tokens": 9,
    }))
    .unwrap();
    let uuid = task_uuid(&e, &json!(sid));
    pin_created(&e, &uuid, "2026-07-24T10:00:00Z");
    pin_done_client_only(&e, &uuid, "2026-07-24T10:10:00Z", "claude-code");

    let r = with_isolated_home(&dir, || {
        dispatch(&e, "tokens.recompute", &json!({ "dry_run": false })).unwrap()
    });
    let entry = r["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["task"] == sid)
        .unwrap_or_else(|| panic!("task #{sid} in report: {r}"));
    assert_eq!(entry["action"], "skipped", "{r}");
    assert!(entry["after"].is_null(), "{r}");
    assert!(
        entry["reason"].as_str().is_some_and(|s| !s.is_empty()),
        "{r}"
    );
    assert_eq!(
        count(
            &e,
            &format!("SELECT COUNT(*) FROM token_usage WHERE task_id='{uuid}'")
        ),
        1,
        "only the original self-report row — nothing written"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// (a, #819) The `locate` candidate set widens past `self_reported`: a done
/// task with NO self-report at all, whose completion tick found no
/// transcript anywhere and terminated it with an EMPTY `tokens.attributed`
/// marker (`found: false` — a pre-D188 binary's shape, or a tick that simply
/// found nothing yet). The live daemon never revisits an attributed task, so
/// a transcript holding this task's own `tasqx_complete_task` call that
/// arrives only AFTER that marker is permanently invisible to it — before
/// #819, `tokens.recompute`'s `locate` scope was keyed on `self_reported` too
/// and never saw this task either. Dry-run must list `locate`; `--apply` must
/// append the HIGH row.
#[test]
fn locate_reaches_a_done_task_with_no_self_report_and_an_empty_terminal_marker() {
    use tasqx_core::test_support::attribute_one;

    let dir = scratch_dir("locate-no-self-report-terminal");
    std::fs::create_dir_all(&dir).unwrap(); // isolated root, deliberately empty at first
    let _guard = LOCATE_ENV.lock().unwrap_or_else(|e| e.into_inner());

    let e = engine();
    let sid = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"]
        .as_i64()
        .unwrap();
    // No `input_tokens`/`output_tokens` at all — no self-report.
    e.task_done(&json!({ "ref": sid, "client": "claude-code" }))
        .unwrap();
    let uuid = task_uuid(&e, &json!(sid));
    pin_created(&e, &uuid, "2026-07-24T10:00:00Z");
    pin_done_client_only(&e, &uuid, "2026-07-24T10:10:00Z", "claude-code");

    // First tick: no transcript exists anywhere, so discovery finds nothing
    // and the tick terminates with an EMPTY marker — no self-report, no
    // log-parse row, nothing measured at all.
    let now: jiff::Timestamp = "2026-07-24T10:15:00Z".parse().unwrap();
    with_isolated_home(&dir, || {
        let pending = pending_entries(&e);
        let pa = pending
            .iter()
            .find(|p| p.short_id == sid)
            .expect("the task is pending attribution");
        let result = compute_attribution(pa, now).expect("compute_attribution");
        assert!(
            !result.found,
            "no transcript exists yet — this tick must terminate empty"
        );
        attribute_one(&e, pa, &result).expect("attribute_one");
    });
    assert_eq!(
        count(
            &e,
            &format!("SELECT COUNT(*) FROM token_usage WHERE task_id='{uuid}'")
        ),
        0,
        "the empty tick wrote only a marker, never a measurement"
    );

    // The transcript arrives AFTER the marker — too late for the live
    // daemon, which never revisits an attributed task.
    let proj = dir.join("projects").join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::write(
        proj.join("sess-1.jsonl"),
        format!(
            "{}\n{}\n",
            claude_line("2026-07-24T10:05:00Z", "m1", 400, 105_000, 0, 0),
            complete_task_call("2026-07-24T10:09:30Z", "m2", sid),
        ),
    )
    .unwrap();

    let dry = with_isolated_home(&dir, || {
        dispatch(&e, "tokens.recompute", &json!({})).unwrap()
    });
    let entry = dry["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["task"] == sid)
        .unwrap_or_else(|| panic!("task #{sid} in report: {dry}"));
    assert_eq!(entry["action"], "locate", "{dry}");
    assert_eq!(entry["before"], b4c(0, 0, 0, 0), "{dry}");
    assert_eq!(entry["after"], b4c(400, 105_000, 0, 0), "{dry}");
    assert_eq!(
        count(
            &e,
            "SELECT COUNT(*) FROM token_usage WHERE source = 'log-parse'"
        ),
        0,
        "dry-run writes nothing"
    );

    let applied = with_isolated_home(&dir, || {
        dispatch(&e, "tokens.recompute", &json!({ "dry_run": false })).unwrap()
    });
    assert_eq!(applied["tasks"], dry["tasks"], "apply performs the plan");

    let (source, confidence, input, output): (String, String, i64, i64) = e
        .conn()
        .query_row(
            "SELECT source, confidence, input_tokens, output_tokens FROM token_usage \
             WHERE task_id = ?1",
            [&uuid],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap();
    assert_eq!(
        (source.as_str(), confidence.as_str(), input, output),
        ("log-parse", "high", 400, 105_000),
        "the located transcript is the only measurement this task ever gets"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// (b, #819) A task that already holds a log-parse row is never a `locate`
/// candidate, self-report or not: `classify_task`'s `stored`-keyed loop
/// already owns it, and folding it into `locate_candidates` too would ask
/// `locate_backfill` to run a second, parallel decision over a task
/// `classify_task` already covers.
#[test]
fn locate_skips_a_done_task_that_already_has_a_log_parse_row() {
    let dir = scratch_dir("locate-already-has-log-parse");
    std::fs::create_dir_all(&dir).unwrap(); // isolated root, deliberately empty
    let _guard = LOCATE_ENV.lock().unwrap_or_else(|e| e.into_inner());

    let e = engine();
    let sid = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"]
        .as_i64()
        .unwrap();
    // No self-report — this is exactly the #819 shape the candidate set now
    // reaches — but a log-parse row ALREADY exists.
    e.task_done(&json!({ "ref": sid, "client": "claude-code" }))
        .unwrap();
    let uuid = task_uuid(&e, &json!(sid));
    pin_created(&e, &uuid, "2026-07-24T10:00:00Z");
    pin_done_client_only(&e, &uuid, "2026-07-24T10:10:00Z", "claude-code");
    e.token_attribute(&json!({
        "ref": sid, "source": "log-parse", "tool": "claude-code", "confidence": "high",
        "samples": 1, "input_tokens": 10, "output_tokens": 20, "sample_ids": ["m1"],
    }))
    .unwrap();

    let r = with_isolated_home(&dir, || {
        dispatch(&e, "tokens.recompute", &json!({ "dry_run": false })).unwrap()
    });
    let entry = r["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["task"] == sid)
        .unwrap_or_else(|| panic!("task #{sid} in report: {r}"));
    assert_ne!(
        entry["action"], "locate",
        "a task with a stored log-parse row is classify_task's, never locate's: {r}"
    );
    assert_eq!(
        count(
            &e,
            &format!("SELECT COUNT(*) FROM token_usage WHERE task_id='{uuid}'")
        ),
        1,
        "unchanged: still exactly the one row it started with"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// (c, #819 review — CodeRabbit finding on PR #152) A task already measured
/// through OTLP is never a `locate` candidate, self-report or not:
/// `rollup_measurements` only ever supersedes a self-report, never an `otel`
/// row, so appending a fresh log-parse HIGH row beside a stored `otel` row
/// would double every roll-up forever (`--apply` is append-only). No self-
/// report here either — this is exactly the shape #819 widened the candidate
/// set to reach — but the stored `otel` row alone must still keep the task
/// out of scope, even with a transcript sitting right there holding its own
/// `tasqx_complete_task` call.
#[test]
fn locate_skips_a_done_task_that_already_has_an_otel_row() {
    let dir = scratch_dir("locate-already-has-otel");
    let _guard = LOCATE_ENV.lock().unwrap_or_else(|e| e.into_inner());

    let e = engine();
    let sid = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"]
        .as_i64()
        .unwrap();
    // No self-report — but an OTLP measurement already covers this spend.
    e.task_done(&json!({ "ref": sid, "client": "claude-code" }))
        .unwrap();
    let uuid = task_uuid(&e, &json!(sid));
    pin_created(&e, &uuid, "2026-07-24T10:00:00Z");
    pin_done_client_only(&e, &uuid, "2026-07-24T10:10:00Z", "claude-code");
    e.token_attribute(&json!({
        "ref": sid, "source": "otel", "tool": "claude-code", "confidence": "high",
        "samples": 1, "input_tokens": 10, "output_tokens": 20, "sample_ids": ["otel-1"],
    }))
    .unwrap();

    // A transcript holding this task's own call sits right there — if the
    // candidate filter ever regresses to "no LOG-PARSE row" alone, this is
    // located and banked beside the otel row.
    let proj = dir.join("projects").join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::write(
        proj.join("sess-1.jsonl"),
        format!(
            "{}\n{}\n",
            claude_line("2026-07-24T10:05:00Z", "m1", 400, 105_000, 0, 0),
            complete_task_call("2026-07-24T10:09:30Z", "m2", sid),
        ),
    )
    .unwrap();

    let r = with_isolated_home(&dir, || {
        dispatch(&e, "tokens.recompute", &json!({ "dry_run": false })).unwrap()
    });
    assert!(
        r["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .all(|t| t["task"] != sid),
        "a task already measured through OTLP is never in scope for `locate`: {r}"
    );
    assert_eq!(
        count(
            &e,
            &format!("SELECT COUNT(*) FROM token_usage WHERE task_id='{uuid}'")
        ),
        1,
        "nothing written beside the original otel row"
    );
    assert_eq!(
        count(
            &e,
            &format!(
                "SELECT COUNT(*) FROM token_usage WHERE task_id='{uuid}' AND source='log-parse'"
            )
        ),
        0,
        "no log-parse row must ever join the otel measurement"
    );

    let _ = std::fs::remove_dir_all(&dir);
}
