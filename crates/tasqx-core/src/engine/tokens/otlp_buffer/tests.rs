// ---- otlp.status (#222) ---------------------------------------------

#[test]
fn otlp_status_reports_received_attributed_orphaned_and_last_seen() {
    use crate::engine::Engine;
    use crate::otlp::OtlpSample;
    use crate::tokens::{UsageSample, SOURCE_OTEL};
    use serde_json::json;

    let e = Engine::open_in_memory().unwrap();

    // Two buffered OTLP samples, one attributable, one destined to be an
    // orphan (its session never completes a task).
    e.otlp_ingest(&[
        OtlpSample {
            tool: "claude-code".to_string(),
            session_id: Some("sess-a".to_string()),
            sample: UsageSample {
                id: None,
                ts: "2026-07-24T10:00:00Z".to_string(),
                model: Some("claude-opus-4-8".to_string()),
                input_tokens: 100,
                output_tokens: 50,
                cache_read_tokens: 0,
                cache_creation_tokens: 0,
            },
        },
        OtlpSample {
            tool: "claude-code".to_string(),
            session_id: Some("sess-orphan".to_string()),
            sample: UsageSample {
                id: None,
                ts: "2026-07-24T11:00:00Z".to_string(),
                model: None,
                input_tokens: 20,
                output_tokens: 5,
                cache_read_tokens: 0,
                cache_creation_tokens: 0,
            },
        },
    ])
    .expect("ingest");

    // Empty buffer answers zeroes and a null clock, not an error.
    let empty = Engine::open_in_memory().unwrap().otlp_status().unwrap();
    assert_eq!(empty["received"], 0);
    assert_eq!(empty["attributed"], 0);
    assert_eq!(empty["orphaned"], 0);
    assert!(empty["last_seen"].is_null());

    let before = e.otlp_status().expect("otlp.status");
    assert_eq!(before["received"], 2);
    assert_eq!(before["attributed"], 0);
    assert_eq!(before["orphaned"], 2);
    assert_eq!(before["last_seen"], "2026-07-24T11:00:00Z");

    // Recording one `source=otel` measurement (what attribution does when
    // it banks a claim) moves exactly one sample from orphaned to
    // attributed, without changing how many were received.
    e.token_add(&json!({
        "ref": e.task_add(&json!({"title": "t"})).unwrap()["short_id"],
        "tool": "claude-code",
        "source": SOURCE_OTEL,
        "input_tokens": 100,
        "output_tokens": 50,
        "confidence": "high",
    }))
    .expect("token.add");

    let after = e.otlp_status().expect("otlp.status");
    assert_eq!(after["received"], 2);
    assert_eq!(after["attributed"], 1);
    assert_eq!(after["orphaned"], 1);
}

/// `usage_sample_from_row` reads `OTLP_COLS` by position; every field gets
/// a distinct value so any two columns swapped fail here, not only the
/// cache pair the end-to-end test pins.
#[test]
fn otlp_samples_for_session_maps_every_column_to_its_own_field() {
    use crate::otlp::OtlpSample;
    use crate::tokens::UsageSample;
    let e = crate::Engine::open_in_memory().unwrap();
    e.otlp_ingest(&[OtlpSample {
        tool: "tool-x".into(),
        session_id: Some("sess-cols".into()),
        sample: UsageSample {
            id: None,
            ts: "2026-07-25T10:15:00Z".into(),
            model: Some("model-y".into()),
            input_tokens: 5,
            output_tokens: 9,
            cache_read_tokens: 7,
            cache_creation_tokens: 11,
        },
    }])
    .unwrap();
    let (samples, tool) = e.otlp_samples_for_session("sess-cols").unwrap();
    assert_eq!(tool.as_deref(), Some("tool-x"));
    let [s] = samples.as_slice() else {
        panic!("one sample expected, got {samples:?}")
    };
    assert_eq!(s.ts, "2026-07-25T10:15:00Z");
    assert_eq!(s.model.as_deref(), Some("model-y"));
    assert_eq!(
        (
            s.input_tokens,
            s.output_tokens,
            s.cache_read_tokens,
            s.cache_creation_tokens
        ),
        (5, 9, 7, 11)
    );
}
