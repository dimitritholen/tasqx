//! `tokens.recompute` keeps a row it cannot derive again and lowers its
//! confidence: the transcript is gone, or it drifted with no other task claiming
//! the spend.

use crate::common::engine;
use crate::support::{b4, bank_live, scratch_dir};
use serde_json::json;
use tasqx_core::dispatch;

#[test]
fn recompute_downgrades_when_the_transcript_is_gone() {
    let dir = scratch_dir("gone");
    let transcript = dir.join("sess-9.jsonl");
    std::fs::write(
        &transcript,
        r#"{"timestamp":"2026-07-25T09:47:00.000Z","message":{"id":"g","usage":{"input_tokens":800,"output_tokens":900}}}"#,
    )
    .unwrap();
    let path = transcript.to_string_lossy().into_owned();

    let e = engine();
    let t = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();
    e.task_done(&json!({ "ref": t, "client": "claude-code", "transcript_path": path }))
        .unwrap();
    e.token_attribute(&json!({
        "ref": t, "source": "log-parse", "tool": "claude-code", "confidence": "high",
        "samples": 1, "input_tokens": 800, "output_tokens": 900,
    }))
    .unwrap();
    // The transcript is deleted before the recompute runs: the stored counts
    // cannot be re-derived, so they are kept — confidence-stripped, never
    // deleted blind.
    std::fs::remove_file(&transcript).unwrap();

    let r = dispatch(&e, "tokens.recompute", &json!({ "dry_run": false })).unwrap();
    let entry = &r["tasks"][0];
    assert_eq!(entry["action"], "downgraded", "{r}");
    assert_eq!(entry["before"], b4(800, 900));
    assert_eq!(entry["after"], b4(800, 900), "counts are kept, not deleted");
    assert_eq!(r["totals"], json!({ "before": 1700, "after": 1700 }));

    let (input, confidence): (i64, String) = e
        .conn()
        .query_row(
            "SELECT input_tokens, confidence FROM token_usage WHERE source = 'log-parse'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(input, 800, "counts untouched");
    assert_eq!(confidence, "low", "the high label is stripped");

    let _ = std::fs::remove_dir_all(&dir);
}

/// #220: the `downgraded` arm strips confidence in place and used to record
/// only `{"action":"downgraded","recompute":true}` — no measurement id, no
/// previous confidence, no counts. `--apply` is a one-way door (undo refuses
/// `tokens.attributed`, there is no `token.remove` for this to fall back on),
/// so an event that cannot name what it touched leaves an applied repair
/// unrecoverable even though nothing here was actually deleted.
#[test]
fn recompute_downgrade_event_records_the_measurement_id_and_previous_confidence() {
    let dir = scratch_dir("gone-audit");
    let transcript = dir.join("sess-9.jsonl");
    std::fs::write(
        &transcript,
        r#"{"timestamp":"2026-07-25T09:47:00.000Z","message":{"id":"g","usage":{"input_tokens":800,"output_tokens":900}}}"#,
    )
    .unwrap();
    let path = transcript.to_string_lossy().into_owned();

    let e = engine();
    let t = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();
    e.task_done(&json!({ "ref": t, "client": "claude-code", "transcript_path": path }))
        .unwrap();
    e.token_attribute(&json!({
        "ref": t, "source": "log-parse", "tool": "claude-code", "confidence": "high",
        "samples": 1, "input_tokens": 800, "output_tokens": 900,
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
    // The transcript is deleted before the recompute runs, same as the test
    // above — the counts cannot be re-derived, so they are kept.
    std::fs::remove_file(&transcript).unwrap();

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
    assert_eq!(v["action"], "downgraded", "{v}");
    assert_eq!(v["confidence"], "low", "the NEW confidence: {v}");
    let measurements = v["measurements"]
        .as_array()
        .unwrap_or_else(|| panic!("no `measurements` in the downgrade event: {v}"));
    assert_eq!(measurements.len(), 1, "{v}");
    assert_eq!(measurements[0]["id"], measurement_id, "{v}");
    assert_eq!(
        measurements[0]["confidence"], "high",
        "the PREVIOUS confidence, not the one it was stripped to: {v}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// D50 Decision 3 as amended: ONLY CONTEST REMOVES TOKENS. An honestly banked,
/// uncontested measurement whose sample is later re-emitted with a stamp past
/// the window's end (the documented mid-write drift; dedupe keeps the last
/// stamp) re-reads as zero — with no contest, that is evidence drift, and the
/// row must be kept and downgraded exactly like an unreadable transcript,
/// never deleted.
#[test]
fn recompute_keeps_and_downgrades_an_uncontested_drift_to_zero() {
    let dir = scratch_dir("drift-zero");
    let transcript = dir.join("sess-1.jsonl");
    std::fs::write(
        &transcript,
        r#"{"timestamp":"2026-07-25T10:10:00.000Z","message":{"id":"m","usage":{"input_tokens":1000,"output_tokens":2000}}}"#,
    )
    .unwrap();

    let e = engine();
    let t = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();
    bank_live(&e, &t, &transcript);

    // The tool re-emits "m" stamped past the window's end. Nothing else
    // changes, and no other task exists — the measurement is uncontested.
    use std::io::Write as _;
    let mut f = std::fs::OpenOptions::new()
        .append(true)
        .open(&transcript)
        .unwrap();
    writeln!(f).unwrap();
    writeln!(
        f,
        r#"{{"timestamp":"2026-07-25T10:45:00.000Z","message":{{"id":"m","usage":{{"input_tokens":1000,"output_tokens":2000}}}}}}"#
    )
    .unwrap();

    let dry = dispatch(&e, "tokens.recompute", &json!({})).unwrap();
    assert_eq!(dry["tasks"][0]["action"], "downgraded", "{dry}");
    let r = dispatch(&e, "tokens.recompute", &json!({ "dry_run": false })).unwrap();
    let entry = &r["tasks"][0];
    assert_eq!(entry["action"], "downgraded", "{r}");
    assert_eq!(entry["before"], b4(1000, 2000));
    assert_eq!(entry["after"], b4(1000, 2000), "counts kept, not deleted");

    let (input, confidence): (i64, String) = e
        .conn()
        .query_row(
            "SELECT input_tokens, confidence FROM token_usage WHERE source = 'log-parse'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("the uncontested row must survive the recompute");
    assert_eq!(input, 1000);
    assert_eq!(confidence, "low");

    // Convergence: a second apply reports the already-low row as unchanged.
    let again = dispatch(&e, "tokens.recompute", &json!({ "dry_run": false })).unwrap();
    assert_eq!(again["tasks"][0]["action"], "unchanged", "{again}");

    let _ = std::fs::remove_dir_all(&dir);
}

/// The partial variant of the same policy, decided as: NEVER SILENTLY SHRINK.
/// One banked sample drifts past the window edge, the other still reads fine,
/// and nothing is contested — the recompute cannot tell drift from theft at
/// sample granularity here, so the WHOLE row is kept and downgraded rather
/// than quietly rewritten to the smaller remainder.
#[test]
fn recompute_keeps_the_whole_row_when_part_of_the_evidence_drifts_uncontested() {
    let dir = scratch_dir("drift-part");
    let transcript = dir.join("sess-1.jsonl");
    std::fs::write(
        &transcript,
        concat!(
            r#"{"timestamp":"2026-07-25T10:10:00.000Z","message":{"id":"m1","usage":{"input_tokens":1000,"output_tokens":2000}}}"#,
            "\n",
            r#"{"timestamp":"2026-07-25T10:20:00.000Z","message":{"id":"m2","usage":{"input_tokens":500,"output_tokens":600}}}"#,
            "\n",
        ),
    )
    .unwrap();

    let e = engine();
    let t = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();
    bank_live(&e, &t, &transcript);

    // Only "m1" is re-emitted past the window's end; "m2" stays put.
    use std::io::Write as _;
    let mut f = std::fs::OpenOptions::new()
        .append(true)
        .open(&transcript)
        .unwrap();
    writeln!(
        f,
        r#"{{"timestamp":"2026-07-25T10:45:00.000Z","message":{{"id":"m1","usage":{{"input_tokens":1000,"output_tokens":2000}}}}}}"#
    )
    .unwrap();

    let r = dispatch(&e, "tokens.recompute", &json!({ "dry_run": false })).unwrap();
    let entry = &r["tasks"][0];
    assert_eq!(entry["action"], "downgraded", "{r}");
    assert_eq!(entry["before"], b4(1500, 2600));
    assert_eq!(
        entry["after"],
        b4(1500, 2600),
        "no silent shrink to 500/600"
    );

    let (input, output, confidence): (i64, i64, String) = e
        .conn()
        .query_row(
            "SELECT input_tokens, output_tokens, confidence FROM token_usage \
             WHERE source = 'log-parse'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!((input, output), (1500, 2600));
    assert_eq!(confidence, "low");

    let _ = std::fs::remove_dir_all(&dir);
}
