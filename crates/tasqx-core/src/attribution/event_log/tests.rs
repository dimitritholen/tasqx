use serde_json::json;

use super::*;
use crate::attribution::attribute_one;
use crate::attribution::tests::{
    compute_attribution, count_rows, done_payload, pending_entries, ts,
};

/// The adversary's cross-tick theft: banked decisions are final, but
/// contestedness used to be re-judged each tick against re-parsed stamps —
/// and the Claude Code parser keeps the LAST occurrence's timestamp for a
/// deduped message id, so a streamed re-emission can move a sample out of
/// the banked task's window and into a neighbour's. Identity must decide:
/// once B banked message `m`, A may never bank it, whatever its stamp
/// currently reads.
#[test]
fn a_sample_banked_on_an_earlier_tick_is_refused_even_when_its_stamp_moves() {
    let dir = std::env::temp_dir().join(format!(
        "tasqx-attr-moving-stamp-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let transcript = dir.join("sess-1.jsonl");
    let path = transcript.to_string_lossy().into_owned();

    // Two tasks on one transcript: A [10:00, 10:05], B [10:04, 10:30].
    let engine = Engine::open_in_memory().unwrap();
    let a = engine.task_add(&json!({ "title": "A" })).unwrap()["short_id"]
        .as_i64()
        .unwrap();
    let b = engine.task_add(&json!({ "title": "B" })).unwrap()["short_id"]
        .as_i64()
        .unwrap();
    for sid in [a, b] {
        engine.task_start(&json!({ "ref": sid })).unwrap();
        engine
            .task_done(&json!({ "ref": sid, "client": "claude-code", "transcript_path": path }))
            .unwrap();
    }
    let task_id = |sid: i64| -> String {
        engine
            .conn()
            .query_row("SELECT id FROM tasks WHERE short_id = ?1", [sid], |r| {
                r.get(0)
            })
            .unwrap()
    };
    for (id, started, completed) in [
        (task_id(a), "2026-07-25T10:00:00Z", "2026-07-25T10:05:00Z"),
        (task_id(b), "2026-07-25T10:04:00Z", "2026-07-25T10:30:00Z"),
    ] {
        engine
            .conn()
            .execute(
                "UPDATE events SET payload = ?1 WHERE entity_id = ?2 AND op = 'start'",
                (format!(r#"{{"interval_started":"{started}"}}"#), &id),
            )
            .unwrap();
        engine
            .conn()
            .execute(
                "UPDATE events SET payload = ?1 WHERE entity_id = ?2 AND op = 'done'",
                (done_payload(completed, &path), &id),
            )
            .unwrap();
    }
    let now = ts("2026-07-25T10:35:00Z");

    // Tick N: message `m` reads stamp 10:06 — inside B only, uncontested,
    // so B banks it; A is transient ("no usage in window yet").
    std::fs::write(
        &transcript,
        r#"{"timestamp":"2026-07-25T10:06:00.000Z","message":{"id":"m","usage":{"input_tokens":1000,"output_tokens":2000}}}"#,
    )
    .unwrap();
    let mut banked = 0;
    for pa in &pending_entries(&engine).unwrap() {
        if let Ok(r) = compute_attribution(pa, now) {
            assert_eq!(pa.short_id, b, "only B can bank at tick N");
            assert!(r.found);
            banked += 1;
            attribute_one(&engine, pa, &r).unwrap();
        }
    }
    assert_eq!(banked, 1, "B banked m at tick N");

    // Between ticks: streaming re-emits `m` stamped EARLIER (10:03 — the
    // non-monotonic mid-write case). Dedupe keeps the last occurrence, so
    // the deduped stamp now reads inside A's window and outside B's.
    use std::io::Write as _;
    let mut f = std::fs::OpenOptions::new()
        .append(true)
        .open(&transcript)
        .unwrap();
    writeln!(f).unwrap();
    writeln!(
        f,
        r#"{{"timestamp":"2026-07-25T10:03:00.000Z","message":{{"id":"m","usage":{{"input_tokens":1000,"output_tokens":2000}}}}}}"#
    )
    .unwrap();

    // Tick N+1: A must NOT bank m — B already consumed it, by identity.
    let pending = pending_entries(&engine).unwrap();
    assert_eq!(pending.len(), 1, "only A is still pending");
    assert_eq!(pending[0].short_id, a);
    if let Ok(r) = compute_attribution(&pending[0], now) {
        assert!(
            !r.found,
            "A banked the spend B already holds: input={}",
            r.totals.input
        );
        attribute_one(&engine, &pending[0], &r).unwrap();
    }
    let tasks_billed = count_rows(
        &engine,
        "SELECT COUNT(DISTINCT task_id) FROM token_usage WHERE source='log-parse'",
    );
    assert_eq!(tasks_billed, 1, "one spend is never billed to two tasks");

    let _ = std::fs::remove_dir_all(&dir);
}

/// The symlink-vanish theft: B banks message `m` under a symlink spelling
/// of the transcript; the symlink is deleted between ticks; streaming
/// re-emits `m` with an earlier stamp inside A's window. If the consumed-id
/// set is joined through source identity, B's claim dissolves with the
/// symlink (canonicalize fails, the lexical fallback yields a different
/// identity) and A re-banks the claimed spend. Identity claims must be
/// GLOBAL: a claimed sample id is refused store-wide, whatever the current
/// filesystem says about the path it was banked under.
#[cfg(unix)]
#[test]
fn a_claimed_sample_id_is_refused_store_wide_even_when_its_source_path_dissolves() {
    let base = std::env::temp_dir().join(format!(
        "tasqx-attr-symlink-vanish-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = std::fs::remove_dir_all(&base);
    let real = base.join("real");
    std::fs::create_dir_all(&real).unwrap();
    let lnk = base.join("lnk");
    std::os::unix::fs::symlink(&real, &lnk).unwrap();

    let transcript = real.join("sess-1.jsonl");
    let a_path = transcript.to_string_lossy().into_owned();
    let b_path = lnk.join("sess-1.jsonl").to_string_lossy().into_owned();

    let engine = Engine::open_in_memory().unwrap();
    let a = engine.task_add(&json!({ "title": "A" })).unwrap()["short_id"]
        .as_i64()
        .unwrap();
    let b = engine.task_add(&json!({ "title": "B" })).unwrap()["short_id"]
        .as_i64()
        .unwrap();
    for (sid, p) in [(a, &a_path), (b, &b_path)] {
        engine.task_start(&json!({ "ref": sid })).unwrap();
        engine
            .task_done(&json!({ "ref": sid, "client": "claude-code", "transcript_path": p }))
            .unwrap();
    }
    let task_id = |sid: i64| -> String {
        engine
            .conn()
            .query_row("SELECT id FROM tasks WHERE short_id = ?1", [sid], |r| {
                r.get(0)
            })
            .unwrap()
    };
    // A [10:00, 10:05] on the real spelling, B [10:04, 10:30] on the
    // symlink spelling.
    for (id, started, completed, p) in [
        (
            task_id(a),
            "2026-07-25T10:00:00Z",
            "2026-07-25T10:05:00Z",
            &a_path,
        ),
        (
            task_id(b),
            "2026-07-25T10:04:00Z",
            "2026-07-25T10:30:00Z",
            &b_path,
        ),
    ] {
        engine
            .conn()
            .execute(
                "UPDATE events SET payload = ?1 WHERE entity_id = ?2 AND op = 'start'",
                (format!(r#"{{"interval_started":"{started}"}}"#), &id),
            )
            .unwrap();
        engine
            .conn()
            .execute(
                "UPDATE events SET payload = ?1 WHERE entity_id = ?2 AND op = 'done'",
                (done_payload(completed, p), &id),
            )
            .unwrap();
    }
    let now = ts("2026-07-25T10:35:00Z");

    // Tick N: `m` reads stamp 10:06 — inside B only, so B banks it (with
    // its sample id persisted in the marker); A is transient.
    std::fs::write(
        &transcript,
        r#"{"timestamp":"2026-07-25T10:06:00.000Z","message":{"id":"m","usage":{"input_tokens":1000,"output_tokens":2000}}}"#,
    )
    .unwrap();
    let mut banked = 0;
    for pa in &pending_entries(&engine).unwrap() {
        if let Ok(r) = compute_attribution(pa, now) {
            assert_eq!(pa.short_id, b, "only B can bank at tick N");
            assert!(r.found);
            banked += 1;
            attribute_one(&engine, pa, &r).unwrap();
        }
    }
    assert_eq!(banked, 1, "B banked m at tick N");

    // Between ticks: the symlink vanishes (B's banked spelling no longer
    // resolves) and streaming re-emits `m` stamped earlier, inside A's
    // window and outside B's.
    std::fs::remove_file(&lnk).unwrap();
    use std::io::Write as _;
    let mut f = std::fs::OpenOptions::new()
        .append(true)
        .open(&transcript)
        .unwrap();
    writeln!(f).unwrap();
    writeln!(
        f,
        r#"{{"timestamp":"2026-07-25T10:03:00.000Z","message":{{"id":"m","usage":{{"input_tokens":1000,"output_tokens":2000}}}}}}"#
    )
    .unwrap();

    // Tick N+1: A must NOT bank m — B's identity claim is global and does
    // not dissolve with the dangling symlink.
    let pending = pending_entries(&engine).unwrap();
    assert_eq!(pending.len(), 1, "only A is still pending");
    assert_eq!(pending[0].short_id, a);
    assert!(
        pending[0].consumed_sample_ids.contains("m"),
        "A must carry B's claim on m even though B's spelling stopped resolving"
    );
    if let Ok(r) = compute_attribution(&pending[0], now) {
        assert!(
            !r.found,
            "A banked the spend B already holds: input={}",
            r.totals.input
        );
        attribute_one(&engine, &pending[0], &r).unwrap();
    }
    let tasks_billed = count_rows(
        &engine,
        "SELECT COUNT(DISTINCT task_id) FROM token_usage WHERE source='log-parse'",
    );
    assert_eq!(
        tasks_billed, 1,
        "a dangling symlink dissolved the banked claim"
    );

    let _ = std::fs::remove_dir_all(&base);
}
