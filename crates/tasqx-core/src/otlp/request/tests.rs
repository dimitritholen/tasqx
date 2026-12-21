use super::*;
use crate::otlp::tests::logs_doc;

// ---- #222: a known tool's dropped record must be visible, not silent ----

fn stderr_log() -> ReceiverLog {
    ReceiverLog::new(Arc::new(crate::log::StderrLogger))
}

/// Count how many records `dispatch` would report as `rejectedLogRecords`
/// for one document, without going through a real socket.
fn rejected_count(doc: &Value) -> usize {
    let engine = Arc::new(Mutex::new(Engine::open_in_memory().unwrap()));
    let req = HttpRequest {
        method: "POST".to_string(),
        path: "/v1/logs".to_string(),
        body: serde_json::to_vec(doc).unwrap(),
        content_type: None,
        headers: Vec::new(),
    };
    let (status, body) = dispatch(&req, &engine, &stderr_log());
    assert_eq!(status, 200, "a dropped record is still a 200, per OTLP");
    let parsed: Value = serde_json::from_str(&body).expect("valid JSON response");
    parsed["partialSuccess"]["rejectedLogRecords"]
        .as_u64()
        .unwrap_or(0) as usize
}

#[test]
fn an_unknown_tool_namespace_is_not_counted_as_rejected() {
    // Version tolerance (`otlp.rs` docs): an unrecognized namespace is a
    // future/foreign tool schema, not a malformed record from a known one —
    // it must not inflate `rejectedLogRecords` on a healthy export.
    let doc = logs_doc(
        "some_other_agent.api_request",
        "1774339200000000000",
        &[("input_tokens", r#"{"intValue":"10"}"#)],
    );
    assert_eq!(rejected_count(&doc), 0);
}

#[test]
fn a_recognized_tool_record_with_no_usage_attributes_is_reported_rejected() {
    // #222's exact repro: a `claude_code.api_request` record that carries
    // no token-count attributes at all. Before the fix this silently
    // vanished behind an empty `{"partialSuccess":{}}` — indistinguishable
    // from every record actually being accepted.
    let doc = logs_doc(
        "claude_code.api_request",
        "1784887200000000000",
        &[("model", r#"{"stringValue":"x"}"#)],
    );
    assert_eq!(
        rejected_count(&doc),
        1,
        "a known tool's record with no usable token counts must be counted rejected"
    );
}

#[test]
fn a_healthy_export_reports_zero_rejected() {
    let doc = logs_doc(
        "claude_code.api_request",
        "1784887200000000000",
        &[("input_tokens", r#"{"intValue":"10"}"#)],
    );
    assert_eq!(rejected_count(&doc), 0);
}

#[test]
fn a_declared_protobuf_content_type_is_refused_with_a_415_and_a_hint() {
    // Audit repro (#236.6): a genuinely JSON body posted with the OTel
    // default `application/x-protobuf` header used to be parsed and
    // accepted (200 + `partialSuccess`) purely because nothing looked at
    // Content-Type — exactly backwards, since a body this shape can only
    // arrive that way through a misconfigured exporter.
    let engine = Arc::new(Mutex::new(Engine::open_in_memory().unwrap()));
    let req = HttpRequest {
        method: "POST".to_string(),
        path: "/v1/logs".to_string(),
        content_type: Some("application/x-protobuf".to_string()),
        body: b"{}".to_vec(),
        headers: Vec::new(),
    };
    let (status, body) = dispatch(&req, &engine, &stderr_log());
    assert_eq!(status, 415, "a declared protobuf body must be refused");
    assert!(
        body.contains("OTLP/HTTP+JSON"),
        "the message should say what this receiver accepts: {body}"
    );
    assert!(
        body.contains("OTEL_EXPORTER_OTLP_PROTOCOL=http/json"),
        "the message should say how to fix the exporter: {body}"
    );
}

#[test]
fn a_declared_json_content_type_is_unaffected() {
    let engine = Arc::new(Mutex::new(Engine::open_in_memory().unwrap()));
    let req = HttpRequest {
        method: "POST".to_string(),
        path: "/v1/logs".to_string(),
        content_type: Some("application/json".to_string()),
        body: b"{}".to_vec(),
        headers: Vec::new(),
    };
    let (status, _) = dispatch(&req, &engine, &stderr_log());
    assert_eq!(status, 200, "a JSON declaration must parse as always");
}
