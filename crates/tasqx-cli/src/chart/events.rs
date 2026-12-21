//! The fields a chart reads from one `event.list` row.

use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::Timestamp;
use serde_json::Value;

/// The UTC civil date of an RFC3339 timestamp string (events store UTC).
pub(super) fn ev_date(ts: &str) -> Option<Date> {
    let t: Timestamp = ts.parse().ok()?;
    Some(t.to_zoned(TimeZone::UTC).date())
}

/// Pull the events array out of an `event.list` result.
pub(super) fn events_of(result: &Value) -> Vec<&Value> {
    result
        .get("events")
        .and_then(Value::as_array)
        .map(|a| a.iter().collect())
        .unwrap_or_default()
}

pub(super) fn op_of(ev: &Value) -> &str {
    ev.get("op").and_then(Value::as_str).unwrap_or("")
}

pub(super) fn ts_of(ev: &Value) -> Option<&str> {
    ev.get("ts").and_then(Value::as_str)
}

pub(super) fn entity_id_of(ev: &Value) -> Option<&str> {
    ev.get("entity_id").and_then(Value::as_str)
}
