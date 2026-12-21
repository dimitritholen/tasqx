use super::*;
use crate::otlp::tests::logs_doc;

#[test]
fn claude_code_maps_four_disjoint_counters() {
    // 2026-07-24T10:00:00Z == 1_784_887_200 s.
    let doc = logs_doc(
        "claude_code.api_request",
        "1784887200000000000",
        &[
            ("input_tokens", r#"{"intValue":"100"}"#),
            ("output_tokens", r#"{"intValue":"50"}"#),
            ("cache_read_tokens", r#"{"intValue":"30"}"#),
            ("cache_creation_tokens", r#"{"intValue":"7"}"#),
            ("model", r#"{"stringValue":"claude-opus-4-8"}"#),
            ("session.id", r#"{"stringValue":"sess-1"}"#),
        ],
    );
    let s = samples_from_otlp_logs(&doc).samples;
    assert_eq!(s.len(), 1);
    assert_eq!(s[0].tool, "claude-code");
    assert_eq!(s[0].session_id.as_deref(), Some("sess-1"));
    assert_eq!(s[0].sample.input_tokens, 100);
    assert_eq!(s[0].sample.output_tokens, 50);
    assert_eq!(s[0].sample.cache_read_tokens, 30);
    assert_eq!(s[0].sample.cache_creation_tokens, 7);
    assert_eq!(s[0].sample.model.as_deref(), Some("claude-opus-4-8"));
    assert_eq!(s[0].sample.ts, "2026-07-24T10:00:00Z");
}

#[test]
fn gemini_folds_thoughts_into_output_and_keeps_cache_as_is() {
    // Event name in an `event.name` attribute (Gemini's placement), no body.
    let doc = serde_json::json!({
        "resourceLogs": [{ "scopeLogs": [{ "logRecords": [{
            "timeUnixNano": "1774339200000000000",
            "attributes": [
                { "key": "event.name", "value": { "stringValue": "gemini_cli.api_response" } },
                { "key": "input_token_count", "value": { "intValue": "200" } },
                { "key": "output_token_count", "value": { "intValue": "40" } },
                { "key": "thoughts_token_count", "value": { "intValue": "10" } },
                { "key": "cached_content_token_count", "value": { "intValue": "5" } }
            ]
        }]}]}]
    });
    let s = samples_from_otlp_logs(&doc).samples;
    assert_eq!(s.len(), 1);
    assert_eq!(s[0].tool, "gemini-cli");
    assert_eq!(s[0].sample.input_tokens, 200);
    // output = output_token_count + thoughts_token_count.
    assert_eq!(s[0].sample.output_tokens, 50);
    // cached taken as-is, not subtracted from input.
    assert_eq!(s[0].sample.cache_read_tokens, 5);
    assert_eq!(s[0].sample.cache_creation_tokens, 0);
}

#[test]
fn codex_subtracts_cached_from_input_and_has_no_cache_creation() {
    let doc = logs_doc(
        "codex.api_request",
        "1774339200000000000",
        &[
            ("input_tokens", r#"{"intValue":"12811"}"#),
            ("cached_input_tokens", r#"{"intValue":"3456"}"#),
            ("output_tokens", r#"{"intValue":"341"}"#),
            ("conversation.id", r#"{"stringValue":"conv-9"}"#),
        ],
    );
    let s = samples_from_otlp_logs(&doc).samples;
    assert_eq!(s.len(), 1);
    assert_eq!(s[0].tool, "codex");
    assert_eq!(s[0].session_id.as_deref(), Some("conv-9"));
    // fresh input = input - cached.
    assert_eq!(s[0].sample.input_tokens, 12811 - 3456);
    assert_eq!(s[0].sample.cache_read_tokens, 3456);
    assert_eq!(s[0].sample.output_tokens, 341);
    assert_eq!(s[0].sample.cache_creation_tokens, 0);
}

#[test]
fn int_values_are_read_from_both_string_and_number_encodings() {
    // proto3 JSON encodes int64 as a string, but some emitters send a bare
    // number — accept both.
    let doc = logs_doc(
        "claude_code.api_request",
        "1774339200000000000",
        &[
            ("input_tokens", r#"{"intValue":123}"#),
            ("output_tokens", r#"{"intValue":"456"}"#),
        ],
    );
    let s = samples_from_otlp_logs(&doc).samples;
    assert_eq!(s.len(), 1);
    assert_eq!(s[0].sample.input_tokens, 123);
    assert_eq!(s[0].sample.output_tokens, 456);
}

#[test]
fn an_unknown_tool_namespace_is_skipped() {
    let doc = logs_doc(
        "some_other_agent.api_request",
        "1774339200000000000",
        &[("input_tokens", r#"{"intValue":"10"}"#)],
    );
    assert!(samples_from_otlp_logs(&doc).samples.is_empty());
}

#[test]
fn a_zero_token_record_is_not_buffered() {
    let doc = logs_doc(
        "claude_code.api_request",
        "1774339200000000000",
        &[("input_tokens", r#"{"intValue":"0"}"#)],
    );
    assert!(samples_from_otlp_logs(&doc).samples.is_empty());
}

#[test]
fn a_record_without_a_usable_timestamp_is_skipped() {
    let doc = logs_doc(
        "claude_code.api_request",
        "not-a-number",
        &[("input_tokens", r#"{"intValue":"10"}"#)],
    );
    assert!(samples_from_otlp_logs(&doc).samples.is_empty());
}

#[test]
fn a_totally_unknown_shape_yields_no_samples_rather_than_panicking() {
    // Version tolerance: a document with none of the expected levels.
    let doc = serde_json::json!({ "somethingElse": 42, "resourceLogs": "not-an-array" });
    assert!(samples_from_otlp_logs(&doc).samples.is_empty());
}
