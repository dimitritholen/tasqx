//! Measurements summed into the four buckets, and the object that shows them.

use super::*;
use crate::tokens::{CONFIDENCE_HIGH, SOURCE_SELF_REPORT};

/// The four-bucket object the recompute report speaks — the same four keys as
/// a measurement row, never a blended total (D48).
pub(super) fn buckets(input: i64, output: i64, cache_read: i64, cache_creation: i64) -> Value {
    json!({
        "input_tokens": input,
        "output_tokens": output,
        "cache_read_tokens": cache_read,
        "cache_creation_tokens": cache_creation,
    })
}

/// Sum one task's raw measurements (the shape [`measurement_from_row`]
/// returns) into a [`crate::tokens::TokenTotals`] — the roll-up `task.list`'s
/// `tokens` field and `-tokens` sort key both need (#215), and the same shape
/// `report.summary` already sums across many tasks. Saturating, like every
/// other roll-up here.
pub(in crate::engine) fn measurement_totals(measurements: &[Value]) -> crate::tokens::TokenTotals {
    let mut totals = crate::tokens::TokenTotals::default();
    for m in rollup_measurements(measurements) {
        let get = |k: &str| m.get(k).and_then(Value::as_i64).unwrap_or(0) as u64;
        totals.input = totals.input.saturating_add(get("input_tokens"));
        totals.output = totals.output.saturating_add(get("output_tokens"));
        totals.cache_read = totals.cache_read.saturating_add(get("cache_read_tokens"));
        totals.cache_creation = totals
            .cache_creation
            .saturating_add(get("cache_creation_tokens"));
        totals.unsplit = totals.unsplit.saturating_add(get("total_tokens"));
    }
    totals
}

/// D188: a task can carry more than one measurement now that a located or
/// session-verified transcript supersedes a self-report rather than replacing
/// it — rows are never rewritten, so the superseded one stays for audit
/// (`task.get`'s `tokens` list, unfiltered, still shows both). Every ROLL-UP
/// must not sum them together, or a task with both a self-report and its
/// superseding transcript would count its own spend twice. This is the one
/// place that rule lives: `measurement_totals` (the `task.list`/`-tokens` and
/// `task.get` budget-hint totals), `report.summary`, `report.outcomes`
/// (D139's gauge and its cost buckets) all filter through this before
/// summing.
///
/// The rule: when the task (`measurements` is one task's rows) carries any
/// HIGH-confidence row whose source is not a self-report, its self-report
/// rows are dropped; everything else sums. Only a self-report is ever
/// superseded — two self-reports, or a reopened task's HIGH located cycle
/// beside a LOW discovery cycle, are separate spend and all count.
pub(in crate::engine) fn rollup_measurements(measurements: &[Value]) -> Vec<&Value> {
    // D32: a variable key, not a literal `.get("confidence")` chain — the
    // engine-wide lint bans the literal shape because it cannot tell "absent"
    // from "wrong type"; see `report_summary`'s `str_field` for the same
    // pattern over the same field.
    fn str_field<'a>(m: &'a Value, key: &str) -> Option<&'a str> {
        m.get(key).and_then(Value::as_str)
    }
    let is_self_report = |m: &Value| str_field(m, "source") == Some(SOURCE_SELF_REPORT);
    let superseded = measurements
        .iter()
        .any(|m| !is_self_report(m) && str_field(m, "confidence") == Some(CONFIDENCE_HIGH));
    measurements
        .iter()
        .filter(|m| !(superseded && is_self_report(m)))
        .collect()
}

/// Render a rolled-up [`crate::tokens::TokenTotals`] as the same four-bucket
/// object [`buckets`] renders for the recompute report — never a blended
/// total (D48). This is `task.list`'s `tokens` projection field, and it
/// carries the D167 unsplit count beside the four as `total_tokens`, the same
/// key a measurement row uses.
pub(in crate::engine) fn bucket_json(totals: &crate::tokens::TokenTotals) -> Value {
    let mut v = buckets(
        totals.input as i64,
        totals.output as i64,
        totals.cache_read as i64,
        totals.cache_creation as i64,
    );
    v["total_tokens"] = json!(totals.unsplit as i64);
    v
}
