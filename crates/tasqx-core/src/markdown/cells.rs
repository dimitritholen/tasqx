//! Table rows, and the values both renderings read out of a result.

use serde_json::Value;

use super::time::DetailOpts;
use crate::types::Status;

/// One table row. Central so every row is spaced identically — a golden test
/// over the whole output turns any drift here into a failure, which is only
/// useful if there is one place to fix.
pub(super) fn row(out: &mut String, label: &str, value: &str) {
    out.push_str(&format!("| {label} | {value} |\n"));
}

/// A row formatted by `fmt`, emitted only when the field holds a non-empty
/// string. A JSON `null` and an absent key are the same thing to a reader.
pub(super) fn opt_row(
    out: &mut String,
    result: &Value,
    key: &str,
    label: &str,
    opts: &DetailOpts,
    fmt: fn(&str, &DetailOpts) -> String,
) {
    if let Some(v) = result.get(key).and_then(Value::as_str) {
        if !v.is_empty() {
            row(out, label, &fmt(v, opts));
        }
    }
}

/// A string field, or an empty string. Never panics on a non-string.
pub(super) fn str_of(v: &Value, key: &str) -> String {
    v.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}

/// Status, with a warning when this build does not recognise it.
///
/// `render.rs:390` already does this for the terminal; without it here the MCP
/// view would be more forgiving than the CLI about the same fault, and a status
/// written by a newer build would read as ordinary. The valid set is DERIVED
/// from `Status::ALL` via [`Status::accepted`], never retyped — that is D30, and
/// it is what keeps the message from falling behind the enum.
pub(super) fn status_cell(result: &Value) -> String {
    let status = str_of(result, "status");
    if result.get("status_unrecognized").and_then(Value::as_bool) != Some(true) {
        return status;
    }
    format!(
        "{status} (unrecognized — not one of {})",
        Status::accepted()
    )
}

/// Priority with urgency folded in: two numbers that only mean something
/// together, and a reader comparing tasks wants both without a second row.
pub(super) fn priority_cell(result: &Value) -> String {
    let p = result
        .get("priority")
        .and_then(Value::as_str)
        .unwrap_or("-");
    match result.get("urgency").and_then(Value::as_f64) {
        Some(u) => format!("{p} (urgency {u})"),
        None => p.to_string(),
    }
}

/// An array field, or an empty slice. Never panics on a non-array.
pub(super) fn array_of<'a>(v: &'a Value, key: &str) -> &'a [Value] {
    v.get(key)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

/// The integer ids in an array field, ignoring anything that is not one.
pub(super) fn short_ids(v: &Value, key: &str) -> Vec<i64> {
    array_of(v, key).iter().filter_map(Value::as_i64).collect()
}
