//! `tokens.recompute` on a task with more rows than one spend can have: a
//! self-report beside an automated row, or a duplicate from each reopen.

use crate::common::{count, engine};
use crate::support::{
    b4, done_payload, pin_created, pin_done, scratch_dir, seed_self_report_row, task_uuid,
};
use serde_json::json;
use tasqx_core::dispatch;

/// Decision 1: one task never mixes channels. Pre-TOCTOU-fix history can hold
/// BOTH a log-parse and a self-report row for one task; the recompute resolves
/// the conflict toward the caller's own report. The result shape choice: this
/// is the distinct `channel_conflict` action with `after: null` — the task's
/// log-parse rows are removed outright, and its real spend is the self-report,
/// which is not this verb's to restate.
#[test]
fn recompute_resolves_a_channel_conflict_toward_the_self_report() {
    let e = engine();
    let t = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();
    e.task_done(&json!({ "ref": t, "client": "claude-code",
                 "transcript_path": "/no/such/transcript.jsonl" }))
        .unwrap();
    e.token_attribute(&json!({
        "ref": t, "source": "log-parse", "tool": "claude-code", "confidence": "medium",
        "samples": 1, "input_tokens": 1000, "output_tokens": 2000,
    }))
    .unwrap();
    // The same task later self-reported through the other door (token.add) —
    // seeded directly (#208 now refuses this through the API; see
    // `seed_self_report_row`).
    seed_self_report_row(&e, &task_uuid(&e, &t), "claude-code", 111, 222);

    let r = dispatch(&e, "tokens.recompute", &json!({ "dry_run": false })).unwrap();
    let entry = &r["tasks"][0];
    assert_eq!(entry["action"], "channel_conflict", "{r}");
    assert_eq!(entry["before"], b4(1000, 2000));
    assert!(entry["after"].is_null(), "{r}");
    assert_eq!(r["totals"], json!({ "before": 3000, "after": 0 }));

    // The log-parse rows are gone outright — not recomputed, not downgraded —
    // and the self-report row is untouched.
    assert_eq!(
        count(
            &e,
            "SELECT COUNT(*) FROM token_usage WHERE source='log-parse'"
        ),
        0
    );
    let self_report_input: i64 = e
        .conn()
        .query_row(
            "SELECT input_tokens FROM token_usage WHERE source = 'self-report'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(self_report_input, 111);
}

/// #220: the `channel_conflict` arm deletes the task's log-parse rows outright
/// and used to record only `{"action":"channel_conflict","samples":0}` — no
/// measurement id, no counts. Compare the rich payload a live bank writes
/// (`recompute_replace`'s `usage` branch: source, tool, confidence, totals,
/// measurement) — an applied repair here recorded strictly less right beside
/// it, and the deleted row is unrecoverable from the store once it is gone.
#[test]
fn recompute_channel_conflict_event_records_the_removed_measurement() {
    let e = engine();
    let t = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();
    e.task_done(&json!({ "ref": t, "client": "claude-code",
                 "transcript_path": "/no/such/transcript.jsonl" }))
        .unwrap();
    e.token_attribute(&json!({
        "ref": t, "source": "log-parse", "tool": "claude-code", "confidence": "medium",
        "samples": 1, "input_tokens": 1000, "output_tokens": 2000,
    }))
    .unwrap();
    let measurement_id: String = e
        .conn()
        .query_row(
            "SELECT id FROM token_usage WHERE source = 'log-parse'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    // The same task later self-reported through the other door (token.add) —
    // seeded directly (#208 now refuses this through the API; see
    // `seed_self_report_row`).
    seed_self_report_row(&e, &task_uuid(&e, &t), "claude-code", 111, 222);

    dispatch(&e, "tokens.recompute", &json!({ "dry_run": false })).unwrap();

    let payload: String = e
        .conn()
        .query_row(
            "SELECT payload FROM events WHERE op = 'tokens.attributed' ORDER BY rowid DESC LIMIT 1",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let v: serde_json::Value = serde_json::from_str(&payload).unwrap();
    assert_eq!(v["action"], "channel_conflict", "{v}");
    let measurements = v["measurements"]
        .as_array()
        .unwrap_or_else(|| panic!("no `measurements` in the removal event: {v}"));
    assert_eq!(measurements.len(), 1, "{v}");
    assert_eq!(measurements[0]["id"], measurement_id, "{v}");
    assert_eq!(measurements[0]["input_tokens"], 1000, "{v}");
    assert_eq!(measurements[0]["output_tokens"], 2000, "{v}");
}

/// The recompute's stored-row read maps `tool` and all four buckets too;
/// four distinct counts so a swapped column shows in the removal event.
#[test]
fn recompute_channel_conflict_event_records_all_four_buckets_and_the_tool() {
    let e = engine();
    let t = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();
    e.task_done(&json!({ "ref": t, "client": "claude-code",
                 "transcript_path": "/no/such/transcript.jsonl" }))
        .unwrap();
    e.token_attribute(&json!({
        "ref": t, "source": "log-parse", "tool": "tool-z", "confidence": "medium",
        "samples": 1, "input_tokens": 5, "output_tokens": 9,
        "cache_read_tokens": 7, "cache_creation_tokens": 11,
    }))
    .unwrap();
    seed_self_report_row(&e, &task_uuid(&e, &t), "claude-code", 111, 222);

    dispatch(&e, "tokens.recompute", &json!({ "dry_run": false })).unwrap();

    let payload: String = e
        .conn()
        .query_row(
            "SELECT payload FROM events WHERE op = 'tokens.attributed' ORDER BY rowid DESC LIMIT 1",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let v: serde_json::Value = serde_json::from_str(&payload).unwrap();
    let m = &v["measurements"][0];
    assert_eq!(m["tool"], "tool-z", "{v}");
    assert_eq!(m["confidence"], "medium", "{v}");
    assert_eq!(m["input_tokens"], 5, "{v}");
    assert_eq!(m["output_tokens"], 9, "{v}");
    assert_eq!(m["cache_read_tokens"], 7, "{v}");
    assert_eq!(m["cache_creation_tokens"], 11, "{v}");
}

/// Task #81's shape: a reopen + re-complete banked the same window twice, so
/// one task holds two log-parse rows for one spend. The per-task
/// delete-all-then-reinsert collapses them to the one recomputed survivor.
#[test]
fn recompute_collapses_reopen_duplicates_to_one_row() {
    let dir = scratch_dir("dup");
    let transcript = dir.join("sess-3.jsonl");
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
        "samples": 1, "input_tokens": 1000, "output_tokens": 2000,
    }))
    .unwrap();
    // Reopen + re-complete: a fresh done past the old marker re-enters the
    // attribution queue, and the second bank duplicates the first.
    e.task_reopen(&json!({ "ref": t })).unwrap();
    e.task_done(&json!({ "ref": t, "client": "claude-code", "transcript_path": path }))
        .unwrap();
    pin_done(&e, &t_id, "2026-07-25T10:00:00Z", &path);
    e.token_attribute(&json!({
        "ref": t, "source": "log-parse", "tool": "claude-code", "confidence": "medium",
        "samples": 1, "input_tokens": 1000, "output_tokens": 2000,
    }))
    .unwrap();
    assert_eq!(
        count(
            &e,
            "SELECT COUNT(*) FROM token_usage WHERE source='log-parse'"
        ),
        2,
        "the seeded duplicate must exist for this test to prove anything"
    );

    let r = dispatch(&e, "tokens.recompute", &json!({ "dry_run": false })).unwrap();
    let entry = &r["tasks"][0];
    assert_eq!(entry["action"], "recomputed", "{r}");
    assert_eq!(
        entry["before"],
        b4(2000, 4000),
        "both duplicate rows summed"
    );
    assert_eq!(entry["after"], b4(1000, 2000), "one survivor");
    assert_eq!(
        count(
            &e,
            "SELECT COUNT(*) FROM token_usage WHERE source='log-parse'"
        ),
        1
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// The general shape of #81, where the two duplicate rows do NOT happen to
/// hold the identical total: the first claim covers only its own cycle's
/// sample, the second (post-reopen) claim's window widens back to the task's
/// first-ever start (`WindowScan`/`pending_attributions_located` window a task by its
/// earliest `start` and latest `done`, not per re-open cycle) and re-sums
/// BOTH samples, double-banking the first. Unlike
/// `recompute_collapses_reopen_duplicates_to_one_row`, no stored row equals
/// the recomputed total here, which is exactly the shape the old per-row
/// equality filter mishandled: with nothing CONTESTED and no row matching,
/// it fell to the keep-and-downgrade arm and left the double-count standing
/// (confidence merely downgraded to `low`) instead of collapsing it.
#[test]
fn recompute_collapses_reopen_duplicates_even_when_no_row_matches_the_total() {
    let dir = scratch_dir("dup-widened");
    let transcript = dir.join("sess-4.jsonl");
    std::fs::write(
        &transcript,
        "{\"timestamp\":\"2026-07-25T09:47:00.000Z\",\"message\":{\"id\":\"a\",\"usage\":{\"input_tokens\":1000,\"output_tokens\":2000}}}\n\
         {\"timestamp\":\"2026-07-25T09:55:00.000Z\",\"message\":{\"id\":\"b\",\"usage\":{\"input_tokens\":500,\"output_tokens\":800}}}\n",
    )
    .unwrap();
    let path = transcript.to_string_lossy().into_owned();

    let e = engine();
    let t = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();
    let t_id = task_uuid(&e, &t);
    pin_created(&e, &t_id, "2026-07-25T09:40:00Z");

    // Cycle 1: done at 09:50, its window [09:40, 09:50] sees only sample "a".
    e.task_done(&json!({ "ref": t, "client": "claude-code", "transcript_path": path }))
        .unwrap();
    pin_done(&e, &t_id, "2026-07-25T09:50:00Z", &path);
    e.token_attribute(&json!({
        "ref": t, "source": "log-parse", "tool": "claude-code", "confidence": "medium",
        "samples": 1, "input_tokens": 1000, "output_tokens": 2000,
    }))
    .unwrap();

    // Reopen + re-complete: the window's START stays pinned at the task's
    // ORIGINAL creation (#81 — a reopen restarts measurement at the first
    // interval, not the reopen instant), so cycle 2's window is
    // [09:40, 10:00] and sees BOTH samples — re-banking "a" a second time
    // alongside the genuinely-new "b".
    e.task_reopen(&json!({ "ref": t })).unwrap();
    e.task_done(&json!({ "ref": t, "client": "claude-code", "transcript_path": path }))
        .unwrap();
    e.conn()
        .execute(
            "UPDATE events SET payload = ?1 WHERE entity_id = ?2 AND op = 'done' \
             AND rowid = (SELECT MAX(rowid) FROM events WHERE entity_id = ?2 AND op = 'done')",
            (done_payload("2026-07-25T10:00:00Z", &path), t_id.as_str()),
        )
        .unwrap();
    e.token_attribute(&json!({
        "ref": t, "source": "log-parse", "tool": "claude-code", "confidence": "medium",
        "samples": 2, "input_tokens": 1500, "output_tokens": 2800,
    }))
    .unwrap();

    assert_eq!(
        count(
            &e,
            "SELECT COUNT(*) FROM token_usage WHERE source='log-parse'"
        ),
        2,
        "the seeded duplicate must exist for this test to prove anything"
    );

    let r = dispatch(&e, "tokens.recompute", &json!({ "dry_run": false })).unwrap();
    let entry = &r["tasks"][0];
    assert_eq!(
        entry["before"],
        b4(2500, 4800),
        "both rows summed: sample a counted in cycle 1 AND again in cycle 2's widened window"
    );
    assert_eq!(
        entry["action"], "recomputed",
        "the duplicate must collapse, not merely downgrade in place: {r}"
    );
    assert_eq!(
        entry["after"],
        b4(1500, 2800),
        "each sample counted exactly once across both claim events"
    );
    assert_eq!(
        count(
            &e,
            "SELECT COUNT(*) FROM token_usage WHERE source='log-parse'"
        ),
        1
    );

    let _ = std::fs::remove_dir_all(&dir);
}
