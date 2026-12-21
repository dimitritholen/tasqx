//! The export document the tests of every part build.

use serde_json::Value;

// ---- OTLP JSON -> UsageSample, per tool ----

/// Build a one-record OTLP LogsData document with the given body event name
/// and attributes (`[(key, AnyValue-json)]`).
pub(super) fn logs_doc(event: &str, time_nanos: &str, attrs: &[(&str, &str)]) -> Value {
    let attr_json: Vec<Value> = attrs
        .iter()
        .map(|(k, v)| {
            serde_json::json!({ "key": k, "value": serde_json::from_str::<Value>(v).unwrap() })
        })
        .collect();
    serde_json::json!({
        "resourceLogs": [{
            "scopeLogs": [{
                "logRecords": [{
                    "timeUnixNano": time_nanos,
                    "body": { "stringValue": event },
                    "attributes": attr_json,
                }]
            }]
        }]
    })
}
