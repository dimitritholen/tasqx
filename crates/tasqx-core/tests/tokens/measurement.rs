//! What an attributed measurement records: the model its samples agree on, and the
//! cache buckets in columns of their own.

use crate::common::engine;
use crate::support::{
    compute_attribution, pending_entries, pin_done, pin_done_session, scratch_dir, task_uuid,
    with_isolated_home, LOCATE_ENV,
};
use serde_json::json;
use tasqx_core::test_support::otlp_ingest;

/// #213: attribution hard-coded `model: None` at the write call site for every
/// automated measurement, even when the transcript it just parsed carried a
/// model on every consumed sample — the one field that can ever turn four
/// counts into money, thrown away at the moment it was available.
#[test]
fn a_log_parse_measurement_that_agrees_on_a_model_records_it() {
    use tasqx_core::test_support::attribute_one;

    let dir = scratch_dir("model-log-parse");
    let transcript = dir.join("sess-model.jsonl");
    std::fs::write(
        &transcript,
        r#"{"timestamp":"2026-07-25T10:10:00.000Z","message":{"id":"m1","model":"claude-opus-4-8","usage":{"input_tokens":1000,"output_tokens":2000}}}"#,
    )
    .unwrap();
    let path = transcript.to_string_lossy().into_owned();

    let e = engine();
    let sid = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();
    e.task_start(&json!({ "ref": sid })).unwrap();
    e.task_done(&json!({ "ref": sid, "client": "claude-code", "transcript_path": path }))
        .unwrap();
    let id = task_uuid(&e, &sid);
    e.conn()
        .execute(
            "UPDATE events SET payload = ?1 WHERE entity_id = ?2 AND op = 'start'",
            (r#"{"interval_started":"2026-07-25T10:00:00Z"}"#, &id),
        )
        .unwrap();
    pin_done(&e, &id, "2026-07-25T10:30:00Z", &path);

    let now: jiff::Timestamp = "2026-07-25T10:35:00Z".parse().unwrap();
    let pending = pending_entries(&e);
    let pa = pending
        .iter()
        .find(|p| p.task_id == id)
        .expect("the completed task is pending attribution");
    let r = compute_attribution(pa, now).unwrap();
    assert!(r.found, "the live bank must succeed");
    attribute_one(&e, pa, &r).unwrap();

    let model: Option<String> = e
        .conn()
        .query_row(
            "SELECT model FROM token_usage WHERE source = 'log-parse'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        model.as_deref(),
        Some("claude-opus-4-8"),
        "every consumed sample named the same model; it must survive onto the measurement"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// The same defect, OTEL side: buffered telemetry carries a model per sample
/// (the OTLP receiver populates it), and the preferred-over-transcript branch
/// dropped it exactly the same way.
#[test]
fn an_otel_measurement_that_agrees_on_a_model_records_it() {
    use tasqx_core::test_support::attribute_one;
    use tasqx_core::test_support::OtlpSample;
    use tasqx_core::tokens::UsageSample;

    // Session-keyed with no `transcript_path`: a sample outside the window
    // falls through to a root scan, so even that path must find an empty HOME.
    let _guard = LOCATE_ENV.lock().unwrap_or_else(|e| e.into_inner());
    let dir = scratch_dir("model-otel");

    let e = engine();
    let sid = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();
    e.task_start(&json!({ "ref": sid, "session_id": "sess-model-otel" }))
        .unwrap();

    otlp_ingest(
        &e,
        &[OtlpSample {
            tool: "claude-code".into(),
            session_id: Some("sess-model-otel".into()),
            sample: UsageSample {
                id: None,
                ts: "2026-07-25T10:15:00Z".into(),
                model: Some("claude-opus-4-6".into()),
                input_tokens: 5000,
                output_tokens: 9000,
                cache_read_tokens: 111_111,
                cache_creation_tokens: 0,
            },
        }],
    )
    .unwrap();

    e.task_done(&json!({ "ref": sid, "client": "claude-code", "session_id": "sess-model-otel" }))
        .unwrap();

    // Pin the field-observed instants (engine timestamps are wall-clock): a
    // backward clock step between `task_start` and a wall-clock stamp dropped
    // the sample out of the window and fell through to the real `~/.claude`.
    let id = task_uuid(&e, &sid);
    e.conn()
        .execute(
            "UPDATE events SET payload = ?1 WHERE entity_id = ?2 AND op = 'start'",
            (r#"{"interval_started":"2026-07-25T10:00:00Z"}"#, &id),
        )
        .unwrap();
    pin_done_session(&e, &id, "2026-07-25T10:30:00Z", "sess-model-otel");

    let now: jiff::Timestamp = "2026-07-25T10:35:00Z".parse().unwrap();
    let pending = pending_entries(&e);
    let pa = pending
        .iter()
        .find(|p| p.short_id == sid.as_i64().unwrap())
        .expect("the completed task is pending attribution");
    let r = with_isolated_home(&dir, || compute_attribution(pa, now)).unwrap();
    assert!(r.found, "the OTLP-buffered spend must bank");
    assert_eq!(r.source, tasqx_core::tokens::SOURCE_OTEL);
    attribute_one(&e, pa, &r).unwrap();

    let model: Option<String> = e
        .conn()
        .query_row(
            "SELECT model FROM token_usage WHERE source = 'otel'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        model.as_deref(),
        Some("claude-opus-4-6"),
        "the buffered sample's model must survive onto the OTEL measurement"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// `otlp_samples_for_session` reads its five numeric columns positionally
/// (`r.get::<_, i64>(5)`, `r.get::<_, i64>(6)`, …) with nothing to catch two
/// of those indices landing on the wrong field — `cache_read_tokens` and
/// `cache_creation_tokens` are both bare `i64`s, so a transposition compiles,
/// and every existing OTEL test used equal or zero values for the two,
/// leaving a swap invisible all the way through to the stored measurement.
/// Four DISTINCT counts, checked at both the buffered-sample read
/// (`pending_attributions_located`) and the banked measurement (`task.get`), close
/// that gap.
#[test]
fn an_otel_measurement_keeps_cache_read_and_cache_creation_in_their_own_columns() {
    use tasqx_core::test_support::attribute_one;
    use tasqx_core::test_support::OtlpSample;
    use tasqx_core::tokens::UsageSample;

    // Session-keyed with no `transcript_path`, like its sibling above.
    let _guard = LOCATE_ENV.lock().unwrap_or_else(|e| e.into_inner());
    let dir = scratch_dir("cache-cols-otel");

    let e = engine();
    let sid = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();
    e.task_start(&json!({ "ref": sid, "session_id": "sess-cache-cols" }))
        .unwrap();

    otlp_ingest(
        &e,
        &[OtlpSample {
            tool: "claude-code".into(),
            session_id: Some("sess-cache-cols".into()),
            sample: UsageSample {
                id: None,
                ts: "2026-07-25T10:15:00Z".into(),
                model: None,
                input_tokens: 5,
                output_tokens: 9,
                cache_read_tokens: 7,
                cache_creation_tokens: 11,
            },
        }],
    )
    .unwrap();

    e.task_done(&json!({ "ref": sid, "client": "claude-code", "session_id": "sess-cache-cols" }))
        .unwrap();

    // Pin the field-observed instants: engine timestamps are wall-clock, and a
    // backward clock step between `task_start`/`task_done` and this pinned
    // window would drop the sample and fall through to scanning the real
    // store's transcripts.
    let id = task_uuid(&e, &sid);
    e.conn()
        .execute(
            "UPDATE events SET payload = ?1 WHERE entity_id = ?2 AND op = 'start'",
            (r#"{"interval_started":"2026-07-25T10:00:00Z"}"#, &id),
        )
        .unwrap();
    pin_done_session(&e, &id, "2026-07-25T10:30:00Z", "sess-cache-cols");

    let pending = pending_entries(&e);
    let pa = pending
        .iter()
        .find(|p| p.short_id == sid.as_i64().unwrap())
        .expect("the completed task is pending attribution");
    assert_eq!(
        pa.otel_samples.len(),
        1,
        "the buffered sample must be visible to the pending build"
    );
    let sample = &pa.otel_samples[0];
    assert_eq!(sample.input_tokens, 5);
    assert_eq!(sample.output_tokens, 9);
    assert_eq!(
        sample.cache_read_tokens, 7,
        "cache_read_tokens must read back from its own column"
    );
    assert_eq!(
        sample.cache_creation_tokens, 11,
        "cache_creation_tokens must read back from its own column, not cache_read's"
    );

    let now: jiff::Timestamp = "2026-07-25T10:35:00Z".parse().unwrap();
    let r = with_isolated_home(&dir, || compute_attribution(pa, now)).unwrap();
    assert!(r.found, "the OTLP-buffered spend must bank");
    attribute_one(&e, pa, &r).unwrap();

    let got = e.task_get(&json!({ "ref": sid })).unwrap();
    let toks = got["tokens"].as_array().unwrap();
    assert_eq!(toks.len(), 1);
    let m = &toks[0];
    assert_eq!(m["source"], "otel");
    assert_eq!(m["input_tokens"], 5);
    assert_eq!(m["output_tokens"], 9);
    assert_eq!(
        m["cache_read_tokens"], 7,
        "the banked measurement must keep cache_read_tokens in its own field"
    );
    assert_eq!(
        m["cache_creation_tokens"], 11,
        "the banked measurement must keep cache_creation_tokens in its own field"
    );

    let _ = std::fs::remove_dir_all(&dir);
}
