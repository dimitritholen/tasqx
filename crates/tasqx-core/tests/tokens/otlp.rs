//! The OTLP buffer (#18): `otlp_ingest` stores samples and nothing else, prunes old
//! ones, and folds a repeated export into the row it already has.

use crate::common::{count, engine};
use tasqx_core::test_support::otlp_ingest;

/// Buffered OTLP samples (#18) are raw telemetry, not attributed to any task:
/// they must write NO task event and NO measurement row, only `otlp_samples`.
#[test]
fn otlp_ingest_buffers_samples_without_task_events_or_measurements() {
    use tasqx_core::test_support::OtlpSample;
    use tasqx_core::tokens::UsageSample;

    let e = engine();
    let n = otlp_ingest(
        &e,
        &[
            OtlpSample {
                tool: "claude-code".into(),
                session_id: Some("sess-1".into()),
                sample: UsageSample {
                    id: None,
                    ts: "2026-07-24T10:00:00Z".into(),
                    model: Some("claude-opus-4-8".into()),
                    input_tokens: 10,
                    output_tokens: 20,
                    cache_read_tokens: 3,
                    cache_creation_tokens: 1,
                },
            },
            OtlpSample {
                tool: "codex".into(),
                session_id: Some("sess-2".into()),
                sample: UsageSample {
                    id: None,
                    ts: "2026-07-24T10:05:00Z".into(),
                    model: None,
                    input_tokens: 5,
                    output_tokens: 6,
                    cache_read_tokens: 0,
                    cache_creation_tokens: 0,
                },
            },
        ],
    )
    .unwrap();
    assert_eq!(n, 2);
    assert_eq!(count(&e, "SELECT COUNT(*) FROM otlp_samples"), 2);
    // Raw telemetry is not a task mutation: no events, no measurements.
    assert_eq!(count(&e, "SELECT COUNT(*) FROM events"), 0);
    assert_eq!(count(&e, "SELECT COUNT(*) FROM token_usage"), 0);
    // The row was stored with its four separate counts and its tool.
    let cache_read: i64 = e
        .conn()
        .query_row(
            "SELECT cache_read_tokens FROM otlp_samples WHERE session_id = 'sess-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(cache_read, 3);
    let tool: String = e
        .conn()
        .query_row(
            "SELECT tool FROM otlp_samples WHERE session_id = 'sess-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(tool, "claude-code");
}

/// Retention prune runs inside every ingest: a row older than the window is
/// dropped when a fresh sample arrives, so the buffer cannot grow unbounded.
#[test]
fn otlp_ingest_prunes_samples_past_the_retention_window() {
    use tasqx_core::test_support::OtlpSample;
    use tasqx_core::tokens::UsageSample;

    let e = engine();
    // 29 and 31 days, spelled out here rather than derived from
    // `OTLP_RETENTION_SECS`. Deriving them (`now - (RETENTION - 1h)`) would move
    // the seeds and the cutoff together, so shrinking the constant from 30 days
    // to 1 would leave this green — which is exactly the state this test was in
    // when it seeded a row dated 2000-01-01: any window from seconds to
    // millennia pruned that row, so it proved a DELETE ran and nothing about
    // WHEN. The pair pins the window's MAGNITUDE. It deliberately does not pin
    // `<` vs `<=`: the cutoff comes from `clock::now()` inside the ingest,
    // so a row landing exactly on it is a race no deterministic test can seed.
    // The seeds read that same clock, so a `TASQX_NOW` pin moves both together
    // and a real clock step has a day of margin either side (#94).
    let day = jiff::SignedDuration::from_hours(24);
    let keep = (tasqx_core::clock::now() - day * 29).to_string();
    let prune = (tasqx_core::clock::now() - day * 31).to_string();
    for (id, created) in [("young", &keep), ("old", &prune)] {
        e.conn()
            .execute(
                "INSERT INTO otlp_samples (id, session_id, tool, ts, created) \
                 VALUES (?1, 'sess-old', 'codex', ?2, ?2)",
                rusqlite::params![id, created],
            )
            .unwrap();
    }
    assert_eq!(count(&e, "SELECT COUNT(*) FROM otlp_samples"), 2);

    // A fresh ingest triggers the opportunistic prune of the stale row.
    otlp_ingest(
        &e,
        &[OtlpSample {
            tool: "codex".into(),
            session_id: Some("sess-new".into()),
            sample: UsageSample {
                id: None,
                ts: "2026-07-24T10:00:00Z".into(),
                model: None,
                input_tokens: 1,
                output_tokens: 1,
                cache_read_tokens: 0,
                cache_creation_tokens: 0,
            },
        }],
    )
    .unwrap();
    // Both halves, and both are load-bearing. Asserting only the prune would
    // stay green if the window shrank to nothing and took every row with it;
    // asserting only the survivor would stay green if the prune never ran.
    assert_eq!(
        count(&e, "SELECT COUNT(*) FROM otlp_samples WHERE id = 'old'"),
        0,
        "a row 31 days old is past the retention window and must be pruned"
    );
    assert_eq!(
        count(&e, "SELECT COUNT(*) FROM otlp_samples WHERE id = 'young'"),
        1,
        "a row 29 days old is inside the window and must survive"
    );
    // The ingest's own row, plus the survivor.
    assert_eq!(count(&e, "SELECT COUNT(*) FROM otlp_samples"), 2);
}

/// #221: an OTLP exporter retries by design — the module's own header notes
/// `/v1/metrics` answers 200 "so an exporter configured for both does not
/// retry-storm" — but a retried `/v1/logs` export landed as a fresh row every
/// time, because the row's id was minted at ingest rather than derived from
/// the record's own identity. Two POSTs of the byte-identical export must
/// leave exactly one row.
#[test]
fn a_replayed_otlp_export_does_not_duplicate_the_sample() {
    use tasqx_core::test_support::OtlpSample;
    use tasqx_core::tokens::UsageSample;

    let e = engine();
    let sample = OtlpSample {
        tool: "claude-code".into(),
        session_id: Some("sess-replay".into()),
        sample: UsageSample {
            id: None,
            ts: "2026-09-09T11:41:13.472910080Z".into(),
            model: None,
            input_tokens: 1500,
            output_tokens: 2500,
            cache_read_tokens: 0,
            cache_creation_tokens: 0,
        },
    };

    let n1 = otlp_ingest(&e, std::slice::from_ref(&sample)).unwrap();
    assert_eq!(n1, 1, "the first export inserts one row");
    let n2 = otlp_ingest(&e, &[sample]).unwrap();
    assert_eq!(n2, 0, "an identical replay must insert nothing new");

    assert_eq!(count(&e, "SELECT COUNT(*) FROM otlp_samples"), 1);
}

/// `natural_key`'s comment (engine/tokens/otlp_buffer.rs, above `otlp_ingest`'s id
/// derivation) names exactly which fields fold two exports into one row and
/// which do not, and nothing exercised either claim: a bug that dropped
/// `cache_read_tokens` (or any other field) from the key would collide two
/// genuinely different spends into the same row, silently discarding one —
/// and a bug that put `model` INTO the key would treat the same physical
/// request as two spends the moment a provider relabelled its model string
/// mid-stream. Each key field gets its own clone that changes only that one
/// count or identity, and must mint a new row; `model` gets the opposite
/// proof.
#[test]
fn otlp_samples_that_differ_in_any_one_count_or_key_field_are_distinct_rows() {
    use tasqx_core::test_support::OtlpSample;
    use tasqx_core::tokens::UsageSample;

    fn base() -> OtlpSample {
        OtlpSample {
            tool: "claude-code".into(),
            session_id: Some("sess-key".into()),
            sample: UsageSample {
                id: None,
                ts: "2026-09-09T11:41:13Z".into(),
                model: Some("m".into()),
                input_tokens: 1500,
                output_tokens: 2500,
                cache_read_tokens: 100,
                cache_creation_tokens: 200,
            },
        }
    }

    let e = engine();
    assert_eq!(
        otlp_ingest(&e, &[base()]).unwrap(),
        1,
        "the base sample inserts one row"
    );

    let variants: Vec<(&str, OtlpSample)> = vec![
        ("session_id", {
            let mut s = base();
            s.session_id = Some("sess-other".into());
            s
        }),
        ("tool", {
            let mut s = base();
            s.tool = "codex".into();
            s
        }),
        ("ts", {
            let mut s = base();
            s.sample.ts = "2026-09-09T11:41:14Z".into();
            s
        }),
        ("input_tokens", {
            let mut s = base();
            s.sample.input_tokens = 1501;
            s
        }),
        ("output_tokens", {
            let mut s = base();
            s.sample.output_tokens = 2501;
            s
        }),
        ("cache_read_tokens", {
            let mut s = base();
            s.sample.cache_read_tokens = 101;
            s
        }),
        ("cache_creation_tokens", {
            let mut s = base();
            s.sample.cache_creation_tokens = 201;
            s
        }),
    ];
    for (field, sample) in variants {
        let n = otlp_ingest(&e, &[sample]).unwrap();
        assert_eq!(
            n, 1,
            "a sample differing only in {field} must insert a new row"
        );
    }

    // model is documented as excluded from the key (see the comment above
    // `natural_key` in engine/tokens/otlp_buffer.rs): a clone that differs ONLY in model
    // must collide with the base row, not mint a ninth.
    let mut model_only = base();
    model_only.sample.model = Some("a-different-model".into());
    let n = otlp_ingest(&e, &[model_only]).unwrap();
    assert_eq!(n, 0, "model must not be part of the natural key");

    assert_eq!(count(&e, "SELECT COUNT(*) FROM otlp_samples"), 8);
}
