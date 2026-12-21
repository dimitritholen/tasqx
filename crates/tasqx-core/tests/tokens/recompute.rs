//! `tokens.recompute` (D50 Decision 3: one-shot history repair): the row it
//! removes, the row it rewrites, and the rows it leaves alone.

use crate::common::{count, engine};
use crate::support::{
    b4, b4c, bank_live, claude_line, event_payload_for, pin_created, pin_done, scratch_dir,
    stored_buckets, task_uuid, with_isolated_home, LOCATE_ENV,
};
use serde_json::json;
use std::path::PathBuf;
use tasqx_core::{dispatch, Engine, ErrorCode};

/// The live store's `019f98a4` shape: Y's window is a strict subset of X's
/// over one transcript, and pre-D50 ticks banked the same 1000/2000 line on
/// BOTH tasks (X also caught line "b", which only its window covers). The
/// seeded markers carry NO sample_ids — the pre-upgrade marker shape whose
/// claims the recompute must rebuild and backfill.
fn seeded_double_count() -> (Engine, PathBuf, serde_json::Value, serde_json::Value) {
    seeded_double_count_with(0, 0, 0, 0)
}

/// The same shape, with a cache volume on each transcript line and in each
/// seeded marker. The four counts are line "a"'s and line "b"'s cache read and
/// cache creation; the markers are seeded with their sums, exactly as a
/// pre-D50 tick that summed the same lines would have banked them.
///
/// Built with [`serde_json`] rather than written out as a literal for the same
/// reason [`done_payload`] is: the lines now vary per caller, and a `format!`
/// of JSON is a quoting bug waiting to happen.
fn seeded_double_count_with(
    a_cache_read: i64,
    a_cache_creation: i64,
    b_cache_read: i64,
    b_cache_creation: i64,
) -> (Engine, PathBuf, serde_json::Value, serde_json::Value) {
    let dir = scratch_dir("pair");
    let transcript = dir.join("sess-1.jsonl");
    std::fs::write(
        &transcript,
        format!(
            "{}\n{}\n",
            claude_line(
                "2026-07-25T09:47:00.000Z",
                "a",
                1000,
                2000,
                a_cache_read,
                a_cache_creation
            ),
            claude_line(
                "2026-07-25T09:55:00.000Z",
                "b",
                500,
                600,
                b_cache_read,
                b_cache_creation
            ),
        ),
    )
    .unwrap();
    let path = transcript.to_string_lossy().into_owned();

    let e = engine();
    let x = e.task_add(&json!({ "title": "X" })).unwrap()["short_id"].clone();
    let y = e.task_add(&json!({ "title": "Y" })).unwrap()["short_id"].clone();
    // Y is started; X never is — X's window_start falls back to `created`.
    e.task_start(&json!({ "ref": y })).unwrap();
    e.task_done(&json!({ "ref": y, "client": "claude-code", "transcript_path": path }))
        .unwrap();
    e.task_done(&json!({ "ref": x, "client": "claude-code", "transcript_path": path }))
        .unwrap();
    let (x_id, y_id) = (task_uuid(&e, &x), task_uuid(&e, &y));
    pin_created(&e, &x_id, "2026-07-25T09:40:00Z");
    e.conn()
        .execute(
            "UPDATE events SET payload = ?1 WHERE entity_id = ?2 AND op = 'start'",
            (r#"{"interval_started":"2026-07-25T09:46:53Z"}"#, &y_id),
        )
        .unwrap();
    pin_done(&e, &x_id, "2026-07-25T10:01:44Z", &path);
    pin_done(&e, &y_id, "2026-07-25T09:49:37Z", &path);

    // The pre-D50 double-count, X banked first: both windows summed line "a"
    // at full value, neither marker carries sample_ids.
    e.token_attribute(&json!({
        "ref": x, "source": "log-parse", "tool": "claude-code", "confidence": "medium",
        "samples": 2, "input_tokens": 1500, "output_tokens": 2600,
        "cache_read_tokens": a_cache_read + b_cache_read,
        "cache_creation_tokens": a_cache_creation + b_cache_creation,
    }))
    .unwrap();
    e.token_attribute(&json!({
        "ref": y, "source": "log-parse", "tool": "claude-code", "confidence": "medium",
        "samples": 1, "input_tokens": 1000, "output_tokens": 2000,
        "cache_read_tokens": a_cache_read, "cache_creation_tokens": a_cache_creation,
    }))
    .unwrap();
    (e, dir, x, y)
}

#[test]
fn recompute_dry_run_reports_the_delta_and_writes_nothing() {
    let (e, dir, x, y) = seeded_double_count();
    let rows_before = count(&e, "SELECT COUNT(*) FROM token_usage");
    let events_before = count(&e, "SELECT COUNT(*) FROM events");

    // No params at all: dry-run is the DEFAULT — the safe direction for the
    // one verb in the API built to delete measurement rows.
    let r = dispatch(&e, "tokens.recompute", &json!({})).unwrap();
    assert_eq!(r["dry_run"], true, "{r}");

    let tasks = r["tasks"].as_array().unwrap();
    assert_eq!(tasks.len(), 2, "{r}");
    // Deterministic order: ascending original marker rowid — X banked first.
    assert_eq!(tasks[0]["task"], x);
    assert_eq!(tasks[1]["task"], y);
    assert_eq!(tasks[0]["action"], "recomputed");
    assert_eq!(tasks[0]["before"], b4(1500, 2600));
    assert_eq!(
        tasks[0]["after"],
        b4(500, 600),
        "X keeps only the uncontested line"
    );
    assert_eq!(tasks[1]["action"], "recomputed");
    assert_eq!(tasks[1]["before"], b4(1000, 2000));
    assert_eq!(
        tasks[1]["after"],
        b4(0, 0),
        "the subset window loses everything"
    );
    assert_eq!(r["totals"], json!({ "before": 7100, "after": 1100 }));

    // Dry-run writes NOTHING: same rows, same events.
    assert_eq!(count(&e, "SELECT COUNT(*) FROM token_usage"), rows_before);
    assert_eq!(count(&e, "SELECT COUNT(*) FROM events"), events_before);

    // And because nothing was written, a second dry-run reports the SAME delta.
    let again = dispatch(&e, "tokens.recompute", &json!({})).unwrap();
    assert_eq!(again, r);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn recompute_removes_the_double_counted_subset_window() {
    // Held for the whole test: the third pass below turns Y into a `locate`
    // candidate (#819 — no log-parse row survives, and Y's client maps to
    // Claude Code), so it must run under an isolated HOME like every other
    // locate test, never the real one.
    let _guard = LOCATE_ENV.lock().unwrap_or_else(|e| e.into_inner());
    let (e, dir, x, y) = seeded_double_count();

    let dry = dispatch(&e, "tokens.recompute", &json!({})).unwrap();
    let r = dispatch(&e, "tokens.recompute", &json!({ "dry_run": false })).unwrap();
    assert_eq!(r["dry_run"], false);
    // Apply performs exactly the plan the dry-run printed.
    assert_eq!(r["tasks"], dry["tasks"]);
    assert_eq!(r["totals"], dry["totals"]);

    // The subset window (Y) lost its rows; the superset (X) keeps only the
    // uncontested remainder.
    let (x_id, y_id) = (task_uuid(&e, &x), task_uuid(&e, &y));
    let x_rows = count(
        &e,
        &format!("SELECT COUNT(*) FROM token_usage WHERE task_id='{x_id}' AND source='log-parse'"),
    );
    assert_eq!(x_rows, 1);
    let (input, output, confidence): (i64, i64, String) = e
        .conn()
        .query_row(
            "SELECT input_tokens, output_tokens, confidence FROM token_usage \
             WHERE task_id = ?1 AND source = 'log-parse'",
            [&x_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!((input, output), (500, 600));
    assert_eq!(confidence, "medium");
    assert_eq!(
        count(
            &e,
            &format!(
                "SELECT COUNT(*) FROM token_usage WHERE task_id='{y_id}' AND source='log-parse'"
            )
        ),
        0
    );

    // The NEW marker backfills the sample ids the surviving measurement
    // consumed; the pre-upgrade marker stays in the append-only log.
    let markers_of_x = count(
        &e,
        &format!("SELECT COUNT(*) FROM events WHERE entity_id='{x_id}' AND op='tokens.attributed'"),
    );
    assert_eq!(
        markers_of_x, 2,
        "old marker kept as provenance, new one added"
    );
    let v = event_payload_for(&e, &x_id, "tokens.attributed");
    assert_eq!(v["sample_ids"], json!(["b"]), "{v}");

    // A third pass over the repaired store: X is unchanged. Y — no log-parse
    // rows left, done, client mapping to Claude Code — is now a `locate`
    // candidate too (#819: scope no longer requires a self-report), but the
    // fixture's transcript carries no `tasqx_complete_task` call for Y, so it
    // is `skipped`, not `locate`, and nothing is written or added to the
    // totals.
    let after = with_isolated_home(&dir, || {
        dispatch(&e, "tokens.recompute", &json!({})).unwrap()
    });
    let tasks = after["tasks"].as_array().unwrap();
    assert_eq!(tasks.len(), 2, "{after}");
    let x_entry = tasks
        .iter()
        .find(|t| t["task"] == x)
        .unwrap_or_else(|| panic!("task X in report: {after}"));
    assert_eq!(x_entry["action"], "unchanged");
    let y_entry = tasks
        .iter()
        .find(|t| t["task"] == y)
        .unwrap_or_else(|| panic!("task Y in report: {after}"));
    assert_eq!(y_entry["action"], "skipped", "{after}");
    assert_eq!(after["totals"], json!({ "before": 1100, "after": 1100 }));

    let _ = std::fs::remove_dir_all(&dir);
}

/// The cache buckets are volume too, and the recompute REWRITES the row it
/// keeps. Every other recompute fixture in this suite spends input and output
/// only, so `cache_read_tokens` and `cache_creation_tokens` were compared
/// 0 == 0 on both sides of every before/after in the suite: a `classify_task`
/// that re-derived the two counts it could see and handed the recomputed
/// `NewTokenUsage` a hard zero for the other two passed all of them, including
/// `recompute_removes_the_double_counted_subset_window`, which reads the
/// surviving row straight out of `token_usage`. `--apply` is a one-way door
/// (undo refuses `tokens.attributed`), so cache volume dropped here is gone.
#[test]
fn recompute_carries_the_cache_buckets_into_the_rewritten_row() {
    // Line "a" spends 30/40 of cache, line "b" 70/80 — four distinct numbers,
    // so a bucket read out of the wrong slot cannot still compare equal.
    let (e, dir, x, y) = seeded_double_count_with(30, 40, 70, 80);

    // Dry == apply is already pinned by
    // `recompute_removes_the_double_counted_subset_window`, so this asserts
    // the plan straight off the one applying call.
    let r = dispatch(&e, "tokens.recompute", &json!({ "dry_run": false })).unwrap();
    let tasks = r["tasks"].as_array().unwrap();
    assert_eq!(tasks.len(), 2, "{r}");
    assert_eq!(tasks[0]["task"], x);
    assert_eq!(tasks[0]["action"], "recomputed", "{r}");
    assert_eq!(tasks[0]["before"], b4c(1500, 2600, 100, 120), "{r}");
    assert_eq!(
        tasks[0]["after"],
        b4c(500, 600, 70, 80),
        "X keeps the uncontested line WITH its cache volume, not a zeroed pair: {r}"
    );
    assert_eq!(tasks[1]["task"], y);
    assert_eq!(tasks[1]["action"], "recomputed", "{r}");
    assert_eq!(tasks[1]["before"], b4c(1000, 2000, 30, 40), "{r}");
    assert_eq!(tasks[1]["after"], b4c(0, 0, 0, 0), "{r}");
    // The totals are the FOUR-bucket sums, not input+output: 4320 + 3070
    // before, and line "b"'s 1250 after.
    assert_eq!(r["totals"], json!({ "before": 7390, "after": 1250 }), "{r}");

    // The report is not the store: the surviving row is read back by column.
    let x_id = task_uuid(&e, &x);
    assert_eq!(
        stored_buckets(&e, "task_id = ?1 AND source = 'log-parse'", [&x_id]),
        b4c(500, 600, 70, 80),
        "the rewritten row carries all four buckets"
    );

    // And the marker the apply appended restates the same four, so an
    // operator reading the event log sees what was banked.
    let v = event_payload_for(&e, &x_id, "tokens.attributed");
    assert_eq!(v["totals"], b4c(500, 600, 70, 80), "{v}");

    let _ = std::fs::remove_dir_all(&dir);
}

/// A pre-upgrade bank (no recorded sample ids) whose totals, confidence and
/// tool already equal the re-derived measurement is NOT `unchanged`: the
/// recompute must rewrite it once so the ids get recorded, and only then is it
/// stable. Without the id conjunct the row reads as unchanged and nothing is
/// ever backfilled.
#[test]
fn recompute_backfills_sample_ids_onto_an_otherwise_identical_bank() {
    let dir = scratch_dir("backfill");
    let transcript = dir.join("sess-bf.jsonl");
    std::fs::write(
        &transcript,
        format!(
            "{}\n",
            claude_line("2026-07-25T09:47:00.000Z", "bf", 800, 900, 0, 0)
        ),
    )
    .unwrap();
    let path = transcript.to_string_lossy().into_owned();

    let e = engine();
    let t = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();
    e.task_done(&json!({ "ref": t, "client": "claude-code", "transcript_path": path }))
        .unwrap();
    let id = task_uuid(&e, &t);
    pin_created(&e, &id, "2026-07-25T09:40:00Z");
    pin_done(&e, &id, "2026-07-25T10:00:00Z", &path);
    // No `session_id` on the done, so the re-derived confidence is medium and
    // matches this row exactly; the only difference is the missing ids.
    e.token_attribute(&json!({
        "ref": t, "source": "log-parse", "tool": "claude-code", "confidence": "medium",
        "samples": 1, "input_tokens": 800, "output_tokens": 900,
    }))
    .unwrap();

    let action = |dry_run: bool| {
        let r = dispatch(&e, "tokens.recompute", &json!({ "dry_run": dry_run })).unwrap();
        r["tasks"][0]["action"].as_str().unwrap().to_string()
    };
    assert_eq!(
        action(true),
        "recomputed",
        "ids are missing, so not unchanged"
    );
    assert_eq!(action(false), "recomputed");
    let payload: String = e
        .conn()
        .query_row(
            "SELECT payload FROM events WHERE op = 'tokens.attributed' ORDER BY rowid DESC LIMIT 1",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let v: serde_json::Value = serde_json::from_str(&payload).unwrap();
    assert_eq!(v["sample_ids"], json!(["bf"]), "{v}");
    assert_eq!(action(true), "unchanged", "the backfilled bank is stable");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn recompute_never_touches_self_report_or_otel_rows() {
    let dir = scratch_dir("sources");
    let transcript = dir.join("sess-2.jsonl");
    std::fs::write(
        &transcript,
        r#"{"timestamp":"2026-07-25T09:47:00.000Z","message":{"id":"c","usage":{"input_tokens":100,"output_tokens":200}}}"#,
    )
    .unwrap();
    let path = transcript.to_string_lossy().into_owned();

    let e = engine();
    let a = e.task_add(&json!({ "title": "A" })).unwrap()["short_id"].clone();
    e.task_done(&json!({ "ref": a, "client": "claude-code", "transcript_path": path }))
        .unwrap();
    let a_id = task_uuid(&e, &a);
    pin_created(&e, &a_id, "2026-07-25T09:40:00Z");
    pin_done(&e, &a_id, "2026-07-25T10:00:00Z", &path);
    // A wrong pre-D50 bank, plus an otel measurement on the same task.
    e.token_attribute(&json!({
        "ref": a, "source": "log-parse", "tool": "claude-code", "confidence": "high",
        "samples": 1, "input_tokens": 999, "output_tokens": 999,
    }))
    .unwrap();
    e.token_add(&json!({
        "ref": a, "tool": "claude-code", "source": "otel", "confidence": "high",
        "input_tokens": 42, "output_tokens": 7,
    }))
    .unwrap();
    // A second task measured purely by self-report: out of scope entirely.
    let b = e.task_add(&json!({ "title": "B" })).unwrap()["short_id"].clone();
    e.task_done(&json!({ "ref": b, "tool": "cursor", "input_tokens": 5, "output_tokens": 5 }))
        .unwrap();

    let r = dispatch(&e, "tokens.recompute", &json!({ "dry_run": false })).unwrap();
    let tasks = r["tasks"].as_array().unwrap();
    assert_eq!(tasks.len(), 1, "only the log-parse task is in scope: {r}");
    assert_eq!(tasks[0]["task"], a);
    // The bank no longer matches the transcript and nothing is contested:
    // only contest removes tokens (D50 as amended), so the wrong counts are
    // kept and distrusted rather than rewritten.
    assert_eq!(tasks[0]["action"], "downgraded");
    assert_eq!(tasks[0]["after"], b4(999, 999));

    // The log-parse row was kept, confidence-stripped...
    let (input, output, confidence): (i64, i64, String) = e
        .conn()
        .query_row(
            "SELECT input_tokens, output_tokens, confidence FROM token_usage \
             WHERE source = 'log-parse'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!((input, output), (999, 999));
    assert_eq!(confidence, "low");
    // ...while the otel and self-report rows survive untouched.
    let otel_input: i64 = e
        .conn()
        .query_row(
            "SELECT input_tokens FROM token_usage WHERE source = 'otel'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(otel_input, 42);
    let self_report_input: i64 = e
        .conn()
        .query_row(
            "SELECT input_tokens FROM token_usage WHERE source = 'self-report'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(self_report_input, 5);

    let _ = std::fs::remove_dir_all(&dir);
}

/// An accurate, uncontested, already-claimed measurement is left alone: no
/// row churn, no new marker, action `unchanged`.
#[test]
fn recompute_leaves_an_accurate_uncontested_measurement_alone() {
    let dir = scratch_dir("same");
    let transcript = dir.join("sess-4.jsonl");
    std::fs::write(
        &transcript,
        r#"{"timestamp":"2026-07-25T09:47:00.000Z","message":{"id":"a","usage":{"input_tokens":1000,"output_tokens":2000}}}"#,
    )
    .unwrap();
    let path = transcript.to_string_lossy().into_owned();

    let e = engine();
    let t = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();
    e.task_done(&json!({ "ref": t, "client": "claude-code", "transcript_path": path }))
        .unwrap();
    let t_id = task_uuid(&e, &t);
    pin_created(&e, &t_id, "2026-07-25T09:40:00Z");
    pin_done(&e, &t_id, "2026-07-25T10:00:00Z", &path);
    e.token_attribute(&json!({
        "ref": t, "source": "log-parse", "tool": "claude-code", "confidence": "medium",
        "samples": 1, "input_tokens": 1000, "output_tokens": 2000, "sample_ids": ["a"],
    }))
    .unwrap();
    let row_id_before: String = e
        .conn()
        .query_row("SELECT id FROM token_usage", [], |row| row.get(0))
        .unwrap();
    let events_before = count(&e, "SELECT COUNT(*) FROM events");

    let r = dispatch(&e, "tokens.recompute", &json!({ "dry_run": false })).unwrap();
    assert_eq!(r["tasks"][0]["action"], "unchanged", "{r}");
    assert_eq!(r["totals"], json!({ "before": 3000, "after": 3000 }));

    // No writes at all: the row was not even rewritten in place.
    let row_id_after: String = e
        .conn()
        .query_row("SELECT id FROM token_usage", [], |row| row.get(0))
        .unwrap();
    assert_eq!(row_id_after, row_id_before);
    assert_eq!(count(&e, "SELECT COUNT(*) FROM events"), events_before);

    let _ = std::fs::remove_dir_all(&dir);
}

/// `dry_run` guards the one destructive verb in the API, so a value that is
/// not a boolean is refused — never coerced, never silently defaulted.
#[test]
fn recompute_refuses_a_non_boolean_dry_run() {
    let e = engine();
    let err = dispatch(&e, "tokens.recompute", &json!({ "dry_run": "false" })).unwrap_err();
    assert_eq!(err.code, ErrorCode::BadRequest);
    assert!(err.message.contains("dry_run"), "{}", err.message);
    // The params gate applies like everywhere else.
    let err = dispatch(&e, "tokens.recompute", &json!({ "apply": true })).unwrap_err();
    assert_eq!(err.code, ErrorCode::BadRequest);
    assert!(err.message.contains("apply"), "{}", err.message);
}

/// Two implementations of one figure, checked against each other over all four
/// buckets: the live tick (`compute_attribution` → `token_attribute`) and
/// `tokens.recompute`'s own re-derivation of the same window. Every other
/// `bank_live` fixture here spends input and output only, so a bucket dropped
/// on EITHER side still compared 0 == 0 and the recompute still answered
/// `unchanged` — the one action that asserts the two agree.
#[test]
fn a_live_bank_and_a_recompute_agree_on_all_four_buckets() {
    let dir = scratch_dir("four-buckets");
    let transcript = dir.join("sess-5.jsonl");
    // Both lines sit inside `bank_live`'s [10:00, 10:30] window, and every one
    // of the eight counts is distinct: a bucket crossed with another shows up
    // as a wrong number rather than a coincidence.
    std::fs::write(
        &transcript,
        format!(
            "{}\n{}\n",
            claude_line("2026-07-25T10:10:00.000Z", "p", 100, 200, 300, 400),
            claude_line("2026-07-25T10:20:00.000Z", "q", 10, 20, 30, 40),
        ),
    )
    .unwrap();

    let e = engine();
    let t = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();
    bank_live(&e, &t, &transcript);

    // What the live tick banked, through the ordinary read surface.
    let got = dispatch(&e, "task.get", &json!({ "ref": t })).unwrap();
    let tokens = got["tokens"].as_array().unwrap();
    assert_eq!(tokens.len(), 1, "one measurement for one window: {got}");
    assert_eq!(tokens[0]["source"], "log-parse", "{got}");
    assert_eq!(tokens[0]["input_tokens"], 110, "{got}");
    assert_eq!(tokens[0]["output_tokens"], 220, "{got}");
    assert_eq!(
        tokens[0]["cache_read_tokens"], 330,
        "the live tick must carry the transcript's cache reads: {got}"
    );
    assert_eq!(
        tokens[0]["cache_creation_tokens"], 440,
        "…and its cache creation: {got}"
    );

    // What the recompute makes of the same window: identical, bucket for
    // bucket, which is the whole content of `unchanged`. Dry == apply is
    // already pinned by `recompute_removes_the_double_counted_subset_window`,
    // so this asserts off the one applying call.
    let rows_before = count(&e, "SELECT COUNT(*) FROM token_usage");
    let applied = dispatch(&e, "tokens.recompute", &json!({ "dry_run": false })).unwrap();
    let entries = applied["tasks"].as_array().unwrap();
    assert_eq!(entries.len(), 1, "{applied}");
    assert_eq!(
        entries[0]["action"], "unchanged",
        "the two implementations must agree: {applied}"
    );
    assert_eq!(entries[0]["before"], b4c(110, 220, 330, 440), "{applied}");
    assert_eq!(entries[0]["after"], b4c(110, 220, 330, 440), "{applied}");
    assert_eq!(
        count(&e, "SELECT COUNT(*) FROM token_usage"),
        rows_before,
        "an unchanged task is no row churn"
    );
    assert_eq!(
        stored_buckets(&e, "source = 'log-parse'", []),
        b4c(110, 220, 330, 440),
        "the stored row is untouched"
    );

    let _ = std::fs::remove_dir_all(&dir);
}
