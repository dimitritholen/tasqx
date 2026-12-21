//! The order in which `tokens.recompute` replays history, and the claims of an
//! earlier bank that it holds against a later one.

use crate::common::{count, engine};
use crate::support::{
    b4, claude_line, pin_created, pin_done, scratch_dir, seed_self_report_row, task_uuid,
};
use serde_json::json;
use tasqx_core::dispatch;

/// The recompute replays tasks in the order their live ticks banked. A marker
/// from before `measurement` was recorded carries only non-zero `totals`; it
/// still counts as the bank instant. Task Q's legacy marker (rowid 2) sits
/// between P's empty marker (rowid 1) and P's own legacy bank (rowid 3), so Q
/// replays first only if the legacy shape is recognised as a bank.
#[test]
fn recompute_orders_by_a_legacy_totals_only_marker() {
    let dir = scratch_dir("legacy");
    let e = engine();
    let mut tasks = Vec::new();
    for name in ["p", "q"] {
        let transcript = dir.join(format!("{name}.jsonl"));
        std::fs::write(
            &transcript,
            format!(
                "{}\n",
                claude_line("2026-07-25T09:47:00.000Z", name, 10, 20, 0, 0)
            ),
        )
        .unwrap();
        let path = transcript.to_string_lossy().into_owned();
        let t = e.task_add(&json!({ "title": name })).unwrap()["short_id"].clone();
        e.task_done(&json!({ "ref": t, "client": "claude-code", "transcript_path": path }))
            .unwrap();
        e.token_attribute(&json!({
            "ref": t, "source": "log-parse", "tool": "claude-code", "confidence": "medium",
            "samples": 1, "input_tokens": 10, "output_tokens": 20,
        }))
        .unwrap();
        tasks.push(t);
    }
    let (p, q) = (tasks[0].clone(), tasks[1].clone());
    let legacy =
        json!({ "samples": 1, "totals": { "input_tokens": 10, "output_tokens": 20 } }).to_string();
    let conn = e.conn();
    // P's rowid-1 marker becomes an empty one, then P banks again, legacy
    // shaped, after Q's.
    conn.execute(
        "INSERT INTO events (id, entity, entity_id, op, payload, ts, actor) \
         SELECT 'legacy-p', entity, entity_id, op, ?1, ts, actor FROM events \
         WHERE op = 'tokens.attributed' AND entity_id = ?2",
        (&legacy, task_uuid(&e, &p)),
    )
    .unwrap();
    conn.execute(
        "UPDATE events SET payload = '{\"samples\":0}' WHERE op = 'tokens.attributed' \
         AND entity_id = ?1 AND id != 'legacy-p'",
        [task_uuid(&e, &p)],
    )
    .unwrap();
    conn.execute(
        "UPDATE events SET payload = ?1 WHERE op = 'tokens.attributed' AND entity_id = ?2",
        (&legacy, task_uuid(&e, &q)),
    )
    .unwrap();

    let r = dispatch(&e, "tokens.recompute", &json!({})).unwrap();
    let order: Vec<_> = r["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["task"].clone())
        .collect();
    assert_eq!(order, vec![q, p], "{r}");

    let _ = std::fs::remove_dir_all(&dir);
}

/// The claim set is REBUILT in marker order as the recompute walks history:
/// a task whose transcript no longer resolves keeps its banked claim
/// (downgraded, not dissolved), and that claim still contests the same sample
/// id in a LATER task's recompute even across a different transcript file and
/// no window overlap — identity is global (D50 Decision 2, as amended).
#[test]
fn recompute_rebuilt_claims_contest_by_identity_across_sources() {
    let dir = scratch_dir("claims");
    let copy = dir.join("copy.jsonl");
    std::fs::write(
        &copy,
        r#"{"timestamp":"2026-07-25T09:47:00.000Z","message":{"id":"a","usage":{"input_tokens":1000,"output_tokens":2000}}}"#,
    )
    .unwrap();
    let copy_path = copy.to_string_lossy().into_owned();
    let gone_path = dir.join("gone.jsonl").to_string_lossy().into_owned();

    let e = engine();
    let x = e.task_add(&json!({ "title": "X" })).unwrap()["short_id"].clone();
    let y = e.task_add(&json!({ "title": "Y" })).unwrap()["short_id"].clone();
    e.task_done(&json!({ "ref": x, "client": "claude-code", "transcript_path": gone_path }))
        .unwrap();
    e.task_done(&json!({ "ref": y, "client": "claude-code", "transcript_path": copy_path }))
        .unwrap();
    let (x_id, y_id) = (task_uuid(&e, &x), task_uuid(&e, &y));
    // Disjoint windows, different files, no session ids: nothing but the
    // sample's identity connects the two banks.
    pin_created(&e, &x_id, "2026-07-25T09:00:00Z");
    pin_done(&e, &x_id, "2026-07-25T09:10:00Z", &gone_path);
    pin_created(&e, &y_id, "2026-07-25T09:40:00Z");
    pin_done(&e, &y_id, "2026-07-25T10:00:00Z", &copy_path);
    // X banked "a" first, WITH its id persisted; Y's bank of the same id is
    // the theft the recompute must refuse.
    e.token_attribute(&json!({
        "ref": x, "source": "log-parse", "tool": "claude-code", "confidence": "medium",
        "samples": 1, "input_tokens": 1000, "output_tokens": 2000, "sample_ids": ["a"],
    }))
    .unwrap();
    e.token_attribute(&json!({
        "ref": y, "source": "log-parse", "tool": "claude-code", "confidence": "medium",
        "samples": 1, "input_tokens": 1000, "output_tokens": 2000,
    }))
    .unwrap();

    let r = dispatch(&e, "tokens.recompute", &json!({ "dry_run": false })).unwrap();
    let tasks = r["tasks"].as_array().unwrap();
    assert_eq!(tasks[0]["task"], x);
    assert_eq!(
        tasks[0]["action"], "downgraded",
        "X's transcript is gone; its counts and its claim survive: {r}"
    );
    assert_eq!(tasks[1]["task"], y);
    assert_eq!(tasks[1]["action"], "recomputed", "{r}");
    assert_eq!(
        tasks[1]["after"],
        b4(0, 0),
        "sample `a` is already claimed by X — banked for no one else: {r}"
    );
    assert_eq!(r["totals"], json!({ "before": 6000, "after": 3000 }));

    let _ = std::fs::remove_dir_all(&dir);
}

/// The replay must follow the order live ticks BANKED measurements — the
/// earliest marker that recorded a measurement — not the earliest marker of
/// any kind. A task's first marker can be an EMPTY one (found=false, no row)
/// from before a reopen; ordering on it replays a reopened thief before the
/// task that actually banked first, handing the thief the spend
/// (rc_order_winner).
#[test]
fn recompute_replays_banks_in_the_order_they_banked_not_first_marker_order() {
    let dir = scratch_dir("bank-order");
    let copy_a = dir.join("copyA.jsonl");
    let copy_b = dir.join("copyB.jsonl");
    let line = r#"{"timestamp":"2026-07-25T10:10:00.000Z","message":{"id":"m","usage":{"input_tokens":1000,"output_tokens":2000}}}"#;
    std::fs::write(&copy_a, line).unwrap();
    std::fs::write(&copy_b, line).unwrap();
    let path_a = copy_a.to_string_lossy().into_owned();
    let path_b = copy_b.to_string_lossy().into_owned();

    let e = engine();
    let a = e.task_add(&json!({ "title": "A" })).unwrap()["short_id"].clone();
    let b = e.task_add(&json!({ "title": "B" })).unwrap()["short_id"].clone();

    // A: first completion, attributed EMPTY (marker M1, no measurement row).
    e.task_done(&json!({ "ref": a, "client": "claude-code", "transcript_path": path_a }))
        .unwrap();
    e.token_attribute(&json!({
        "ref": a, "source": "log-parse", "tool": "claude-code", "confidence": "medium",
        "samples": 0,
    }))
    .unwrap();

    // B: banks "m" from its own byte-copy, pre-upgrade marker (M2, no ids) —
    // the LIVE owner of the spend.
    e.task_done(&json!({ "ref": b, "client": "claude-code", "transcript_path": path_b }))
        .unwrap();
    e.token_attribute(&json!({
        "ref": b, "source": "log-parse", "tool": "claude-code", "confidence": "medium",
        "samples": 1, "input_tokens": 1000, "output_tokens": 2000,
    }))
    .unwrap();

    // A: reopen + redone, post-upgrade theft of the same id (M3, with ids).
    e.task_reopen(&json!({ "ref": a })).unwrap();
    e.task_done(&json!({ "ref": a, "client": "claude-code", "transcript_path": path_a }))
        .unwrap();
    e.token_attribute(&json!({
        "ref": a, "source": "log-parse", "tool": "claude-code", "confidence": "medium",
        "samples": 1, "input_tokens": 1000, "output_tokens": 2000, "sample_ids": ["m"],
    }))
    .unwrap();

    // Pin windows so both cover the 10:10 stamp in their own files.
    let (a_id, b_id) = (task_uuid(&e, &a), task_uuid(&e, &b));
    pin_created(&e, &a_id, "2026-07-25T10:00:00Z");
    pin_created(&e, &b_id, "2026-07-25T10:05:00Z");
    pin_done(&e, &a_id, "2026-07-25T10:45:00Z", &path_a);
    pin_done(&e, &b_id, "2026-07-25T10:30:00Z", &path_b);

    let r = dispatch(&e, "tokens.recompute", &json!({ "dry_run": false })).unwrap();
    let tasks = r["tasks"].as_array().unwrap();
    // B banked FIRST (its measuring marker precedes A's; A's earlier marker
    // was empty), so B is replayed first and re-earns the claim on "m"...
    assert_eq!(tasks[0]["task"], b, "{r}");
    assert_eq!(
        tasks[0]["after"],
        b4(1000, 2000),
        "the live owner keeps: {r}"
    );
    // ...and the reopened thief finds "m" contested and is zeroed.
    assert_eq!(tasks[1]["task"], a, "{r}");
    assert_eq!(tasks[1]["action"], "recomputed", "{r}");
    assert_eq!(tasks[1]["after"], b4(0, 0), "the thief is zeroed: {r}");

    let owners: Vec<(i64, i64)> = {
        let mut stmt = e
            .conn()
            .prepare(
                "SELECT t.short_id, u.input_tokens FROM token_usage u \
                 JOIN tasks t ON t.id = u.task_id WHERE u.source='log-parse'",
            )
            .unwrap();
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))
            .unwrap();
        rows.map(|r| r.unwrap()).collect()
    };
    assert_eq!(
        owners,
        vec![(b.as_i64().unwrap(), 1000)],
        "one row, owned by the live owner"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// The channel_conflict arm removes a task's log-parse rows because its real
/// spend is the self-report — but the samples its bank CONSUMED stay consumed:
/// the banked ids must enter the in-pass claim set exactly like the downgrade
/// arm's, or a later task's recompute re-earns the same spend and the
/// double-count reappears across channels.
#[test]
fn channel_conflict_keeps_the_tasks_banked_claims_contesting_later_tasks() {
    let dir = scratch_dir("conflict-claims");
    let copy = dir.join("copy.jsonl");
    std::fs::write(
        &copy,
        r#"{"timestamp":"2026-07-25T10:10:00.000Z","message":{"id":"m","usage":{"input_tokens":1000,"output_tokens":2000}}}"#,
    )
    .unwrap();
    let copy_path = copy.to_string_lossy().into_owned();
    let gone_path = dir.join("gone.jsonl").to_string_lossy().into_owned();

    let e = engine();
    let c = e.task_add(&json!({ "title": "C" })).unwrap()["short_id"].clone();
    let d = e.task_add(&json!({ "title": "D" })).unwrap()["short_id"].clone();
    // C banked "m" first, WITH its id persisted — then also self-reported
    // (pre-TOCTOU-fix history), which makes it a channel conflict.
    e.task_done(&json!({ "ref": c, "client": "claude-code", "transcript_path": gone_path }))
        .unwrap();
    e.token_attribute(&json!({
        "ref": c, "source": "log-parse", "tool": "claude-code", "confidence": "medium",
        "samples": 1, "input_tokens": 1000, "output_tokens": 2000, "sample_ids": ["m"],
    }))
    .unwrap();
    // Seeded directly (#208 now refuses this through `token_add`; see
    // `seed_self_report_row`).
    seed_self_report_row(&e, &task_uuid(&e, &c), "claude-code", 111, 222);
    // D banked the same id later from its own byte-copy, in a disjoint window.
    e.task_done(&json!({ "ref": d, "client": "claude-code", "transcript_path": copy_path }))
        .unwrap();
    e.token_attribute(&json!({
        "ref": d, "source": "log-parse", "tool": "claude-code", "confidence": "medium",
        "samples": 1, "input_tokens": 1000, "output_tokens": 2000,
    }))
    .unwrap();
    let (c_id, d_id) = (task_uuid(&e, &c), task_uuid(&e, &d));
    pin_created(&e, &c_id, "2026-07-25T09:00:00Z");
    pin_done(&e, &c_id, "2026-07-25T09:10:00Z", &gone_path);
    pin_created(&e, &d_id, "2026-07-25T10:00:00Z");
    pin_done(&e, &d_id, "2026-07-25T10:30:00Z", &copy_path);

    let r = dispatch(&e, "tokens.recompute", &json!({ "dry_run": false })).unwrap();
    let tasks = r["tasks"].as_array().unwrap();
    assert_eq!(tasks[0]["task"], c, "{r}");
    assert_eq!(tasks[0]["action"], "channel_conflict", "{r}");
    assert_eq!(tasks[1]["task"], d, "{r}");
    assert_eq!(
        tasks[1]["after"],
        b4(0, 0),
        "sample `m` stays consumed by C's bank even though C's rows moved \
         aside for its self-report — D must not re-earn it: {r}"
    );
    assert_eq!(
        count(
            &e,
            "SELECT COUNT(*) FROM token_usage WHERE source='log-parse'"
        ),
        0
    );

    let _ = std::fs::remove_dir_all(&dir);
}
