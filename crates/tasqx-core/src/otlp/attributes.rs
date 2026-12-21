//! The values of an OTLP record: attributes by key, and its timestamps.

use serde_json::Value;

/// Look up an OTLP attribute (an array of `{"key","value"}` objects) and read it
/// as a `u64`. Values arrive as `intValue` (an int64, JSON-encoded as a *string*
/// per proto3, but some emitters send a number), or occasionally `doubleValue`
/// or a numeric `stringValue`. Absent or unreadable => 0.
pub(super) fn attr_u64(attrs: Option<&Vec<Value>>, key: &str) -> u64 {
    let Some(value) = attr_value(attrs, key) else {
        return 0;
    };
    if let Some(n) = value.get("intValue") {
        return n
            .as_u64()
            .or_else(|| n.as_str().and_then(|s| s.parse().ok()))
            .unwrap_or(0);
    }
    if let Some(d) = value.get("doubleValue").and_then(Value::as_f64) {
        if d.is_finite() && d >= 0.0 {
            return d as u64;
        }
    }
    value
        .get("stringValue")
        .and_then(Value::as_str)
        .and_then(|s| s.parse().ok())
        .unwrap_or(0)
}

/// Look up an OTLP attribute and read it as a non-empty string (`stringValue`).
pub(super) fn attr_str(attrs: Option<&Vec<Value>>, key: &str) -> Option<String> {
    attr_value(attrs, key)?
        .get("stringValue")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// The `value` object of the attribute named `key`, if present.
fn attr_value<'a>(attrs: Option<&'a Vec<Value>>, key: &str) -> Option<&'a Value> {
    attrs?.iter().find_map(|kv| {
        (kv.get("key").and_then(Value::as_str) == Some(key)).then(|| kv.get("value"))?
    })
}

/// Read a `*UnixNano` field (JSON string or number) as nanoseconds.
pub(super) fn read_unix_nanos(record: &Value, key: &str) -> Option<i128> {
    let v = record.get(key)?;
    if let Some(s) = v.as_str() {
        return s.parse::<i128>().ok();
    }
    v.as_u64()
        .map(i128::from)
        .or_else(|| v.as_i64().map(i128::from))
}

/// Convert epoch nanoseconds to a canonical RFC3339 string, so OTLP sample
/// timestamps compare byte-for-byte with the transcript parsers' (which also go
/// through jiff). Out-of-range values are skipped rather than clamped.
pub(super) fn nanos_to_rfc3339(nanos: i128) -> Option<String> {
    jiff::Timestamp::from_nanosecond(nanos)
        .ok()
        .map(|t| t.to_string())
}
