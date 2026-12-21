//! `locate` (D188) beside other claims on the same spend: a sample another task
//! consumed, an overlap two tasks share, and a row the live tick banked.

use crate::common::{count, engine};
use crate::support::{
    b4c, claude_line, complete_task_call, compute_attribution, pending_entries, pin_created,
    pin_done_client_only, scratch_dir, task_uuid, with_isolated_home, LOCATE_ENV,
};
use serde_json::json;
use tasqx_core::dispatch;

/// (d) A sample another task already consumed is refused, exactly like the
/// D50 refusal `classify_task`'s own recompute arm honours — even though this
/// task never banked anything before.
#[test]
fn locate_refuses_a_sample_already_consumed_by_another_task() {
    let dir = scratch_dir("locate-consumed");
    let _guard = LOCATE_ENV.lock().unwrap_or_else(|e| e.into_inner());

    let e = engine();

    // A: already holds a HIGH log-parse row that banked sample "m1" — seeded
    // directly, no real transcript needed for A's own half of this fixture.
    let a = e.task_add(&json!({ "title": "A" })).unwrap()["short_id"]
        .as_i64()
        .unwrap();
    e.task_done(&json!({ "ref": a })).unwrap();
    e.token_attribute(&json!({
        "ref": a, "source": "log-parse", "tool": "claude-code", "confidence": "high",
        "samples": 1, "input_tokens": 10, "output_tokens": 20, "sample_ids": ["m1"],
    }))
    .unwrap();

    // B: a `locate` candidate whose only in-window sample is the SAME id.
    let b = e.task_add(&json!({ "title": "B" })).unwrap()["short_id"]
        .as_i64()
        .unwrap();
    e.task_done(&json!({
        "ref": b, "client": "claude-code", "input_tokens": 1, "output_tokens": 1,
    }))
    .unwrap();
    let b_uuid = task_uuid(&e, &json!(b));
    pin_created(&e, &b_uuid, "2026-07-24T10:00:00Z");
    pin_done_client_only(&e, &b_uuid, "2026-07-24T10:10:00Z", "claude-code");

    let proj = dir.join("projects").join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::write(
        proj.join("sess-1.jsonl"),
        format!(
            "{}\n{}\n",
            claude_line("2026-07-24T10:05:00Z", "m1", 400, 105_000, 0, 0),
            complete_task_call("2026-07-24T10:09:30Z", "m2", b),
        ),
    )
    .unwrap();

    let r = with_isolated_home(&dir, || {
        dispatch(&e, "tokens.recompute", &json!({ "dry_run": false })).unwrap()
    });
    let entry = r["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["task"] == b)
        .unwrap_or_else(|| panic!("task #{b} in report: {r}"));
    assert_eq!(entry["action"], "skipped", "{r}");
    assert!(entry["after"].is_null(), "{r}");
    assert_eq!(
        count(
            &e,
            &format!(
                "SELECT COUNT(*) FROM token_usage WHERE task_id='{b_uuid}' AND source='log-parse'"
            )
        ),
        0,
        "the consumed sample must not be re-banked onto B"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// Review finding on #817: the D188 parity guard originally required
/// `self_reported.contains(task_id)`, but the LIVE daemon's own location path
/// (`compute_attribution` via `attribute_one`) writes the identical shape —
/// HIGH, no explicit `transcript_path` — for a task that never self-reported
/// at all, which is the ordinary case once agents stop self-reporting. This
/// drives that real path (not a hand-inserted row): `pending_attributions_located` +
/// `compute_attribution` + `attribute_one`, exactly like a daemon tick, over
/// a task with no self-report and no explicit `transcript_path` — then
/// asserts `tokens.recompute --apply` leaves the HIGH row exactly alone.
#[test]
fn locate_via_the_live_attribution_tick_survives_recompute_apply_with_no_self_report() {
    use tasqx_core::test_support::attribute_one;

    let dir = scratch_dir("locate-live-tick");
    let _guard = LOCATE_ENV.lock().unwrap_or_else(|e| e.into_inner());

    let e = engine();
    let sid = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"]
        .as_i64()
        .unwrap();
    // No `input_tokens`/`output_tokens` at all — no self-report, the shape
    // most tasks will carry once agents stop self-reporting.
    e.task_done(&json!({ "ref": sid, "client": "claude-code" }))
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
            claude_line("2026-07-24T10:05:00Z", "m1", 400, 105_000, 0, 0),
            complete_task_call("2026-07-24T10:09:30Z", "m2", sid),
        ),
    )
    .unwrap();

    let now: jiff::Timestamp = "2026-07-24T10:15:00Z".parse().unwrap();
    with_isolated_home(&dir, || {
        let pending = pending_entries(&e);
        let pa = pending
            .iter()
            .find(|p| p.short_id == sid)
            .expect("the task is pending attribution");
        let result = compute_attribution(pa, now).expect("compute_attribution");
        assert!(result.found, "the located transcript must be banked");
        assert_eq!(result.source, "log-parse");
        assert_eq!(result.confidence, "high");
        attribute_one(&e, pa, &result).expect("attribute_one");
    });

    // The live tick wrote a HIGH log-parse row — no self-report anywhere.
    assert_eq!(
        count(
            &e,
            &format!(
                "SELECT COUNT(*) FROM token_usage WHERE task_id='{uuid}' AND source='self-report'"
            )
        ),
        0,
        "this task never self-reported"
    );
    let (before_input, before_output, before_confidence): (i64, i64, String) = e
        .conn()
        .query_row(
            "SELECT input_tokens, output_tokens, confidence FROM token_usage \
             WHERE task_id = ?1 AND source = 'log-parse'",
            [&uuid],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!((before_input, before_output), (400, 105_000));
    assert_eq!(before_confidence, "high");

    // `tokens.recompute --apply` must leave it exactly alone.
    let r = with_isolated_home(&dir, || {
        dispatch(&e, "tokens.recompute", &json!({ "dry_run": false })).unwrap()
    });
    let entry = r["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["task"] == sid)
        .unwrap_or_else(|| panic!("task #{sid} in report: {r}"));
    assert_eq!(entry["action"], "unchanged", "{r}");
    assert_eq!(entry["before"], entry["after"], "{r}");

    let (after_input, after_output, after_confidence): (i64, i64, String) = e
        .conn()
        .query_row(
            "SELECT input_tokens, output_tokens, confidence FROM token_usage \
             WHERE task_id = ?1 AND source = 'log-parse'",
            [&uuid],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(
        (after_input, after_output, after_confidence.as_str()),
        (400, 105_000, "high"),
        "recompute must not downgrade a live-tick-located row"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// Review finding on #817 (#816 review, located neighbours — see
/// `attribution::LocatedNeighbour`): two self-reported tasks located to the
/// SAME session file, with overlapping
/// windows, share no `transcript_path`/`session_id` in their done payloads —
/// so without the located-neighbour contest, both would bank the overlap.
/// `locate_backfill` must refuse it exactly like the live tick does, for
/// neither task.
#[test]
fn locate_backfill_refuses_an_overlap_two_tasks_share_via_one_located_file() {
    let dir = scratch_dir("locate-overlap");
    let _guard = LOCATE_ENV.lock().unwrap_or_else(|e| e.into_inner());

    let e = engine();

    // A: window 10:00..10:10.
    let a = e.task_add(&json!({ "title": "A" })).unwrap()["short_id"]
        .as_i64()
        .unwrap();
    e.task_done(
        &json!({ "ref": a, "client": "claude-code", "input_tokens": 1, "output_tokens": 1 }),
    )
    .unwrap();
    let a_uuid = task_uuid(&e, &json!(a));
    pin_created(&e, &a_uuid, "2026-07-24T10:00:00Z");
    pin_done_client_only(&e, &a_uuid, "2026-07-24T10:10:00Z", "claude-code");

    // B: window 10:05..10:15 — overlaps A's by [10:05, 10:10].
    let b = e.task_add(&json!({ "title": "B" })).unwrap()["short_id"]
        .as_i64()
        .unwrap();
    e.task_done(
        &json!({ "ref": b, "client": "claude-code", "input_tokens": 1, "output_tokens": 1 }),
    )
    .unwrap();
    let b_uuid = task_uuid(&e, &json!(b));
    pin_created(&e, &b_uuid, "2026-07-24T10:05:00Z");
    pin_done_client_only(&e, &b_uuid, "2026-07-24T10:15:00Z", "claude-code");

    // One session file: A's own call, B's own call, and three usage lines —
    // one inside A only, one inside the overlap, one inside B only.
    let proj = dir.join("projects").join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::write(
        proj.join("sess-1.jsonl"),
        format!(
            "{}\n{}\n{}\n{}\n{}\n",
            claude_line("2026-07-24T10:02:00Z", "m-line1", 111, 222, 0, 0),
            claude_line("2026-07-24T10:08:00Z", "m-line2", 333, 444, 0, 0),
            claude_line("2026-07-24T10:13:00Z", "m-line3", 555, 666, 0, 0),
            complete_task_call("2026-07-24T10:09:30Z", "m-callA", a),
            complete_task_call("2026-07-24T10:14:30Z", "m-callB", b),
        ),
    )
    .unwrap();

    let r = with_isolated_home(&dir, || {
        dispatch(&e, "tokens.recompute", &json!({ "dry_run": false })).unwrap()
    });

    let tasks = r["tasks"].as_array().unwrap();
    let entry_a = tasks
        .iter()
        .find(|t| t["task"] == a)
        .unwrap_or_else(|| panic!("task #{a} in report: {r}"));
    assert_eq!(entry_a["action"], "locate", "{r}");
    assert_eq!(
        entry_a["after"],
        b4c(111, 222, 0, 0),
        "A keeps only its own non-overlapping sample, not the contested overlap: {r}"
    );

    let entry_b = tasks
        .iter()
        .find(|t| t["task"] == b)
        .unwrap_or_else(|| panic!("task #{b} in report: {r}"));
    assert_eq!(entry_b["action"], "locate", "{r}");
    assert_eq!(
        entry_b["after"],
        b4c(555, 666, 0, 0),
        "B keeps only its own non-overlapping sample, not the contested overlap: {r}"
    );

    // The overlap line ("m-line2", 333/444) is banked for NEITHER task.
    let (a_input, a_output): (i64, i64) = e
        .conn()
        .query_row(
            "SELECT input_tokens, output_tokens FROM token_usage \
             WHERE task_id = ?1 AND source = 'log-parse'",
            [&a_uuid],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!((a_input, a_output), (111, 222));
    let (b_input, b_output): (i64, i64) = e
        .conn()
        .query_row(
            "SELECT input_tokens, output_tokens FROM token_usage \
             WHERE task_id = ?1 AND source = 'log-parse'",
            [&b_uuid],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!((b_input, b_output), (555, 666));

    let _ = std::fs::remove_dir_all(&dir);
}
