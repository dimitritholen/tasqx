//! The row one group of `report.outcomes` becomes, with its rates and medians.

use super::outcome_agg::OutcomeAgg;
use super::*;

impl OutcomeAgg {
    pub(super) fn row(
        mut self,
        group_by: &str,
        key: String,
        wants: impl Fn(&str) -> bool,
    ) -> Value {
        let mut obj = Map::new();
        obj.insert(group_by.to_string(), Value::String(key));
        obj.insert("completions".into(), json!(self.completions));
        obj.insert("closed".into(), json!(self.closed));
        if wants("rework") {
            self.rework.sort_unstable();
            obj.insert(
                "rework".into(),
                json!({
                    "count": self.rework.len(),
                    "n": self.completions,
                    "rate": rate(self.rework.len() as i64, self.completions),
                    "refs": self.rework,
                }),
            );
        }
        // Beside `rework` because the two are read together: work that
        // came back and work that went ahead of what it depended on are
        // the two ways a completion can turn out not to have been one.
        if wants("forced") {
            self.forced.sort_unstable();
            obj.insert(
                "forced".into(),
                json!({
                    "count": self.forced.len(),
                    "n": self.completions,
                    "rate": rate(self.forced.len() as i64, self.completions),
                    "refs": self.forced,
                }),
            );
        }
        if wants("calibration") {
            obj.insert(
                "calibration".into(),
                json!({
                    "median_ratio": median(&mut self.ratios),
                    "n": self.ratios.len(),
                }),
            );
        }
        if wants("cost") {
            // The four keys `report.summary` already uses, not the
            // `input_tokens` spelling `task.done` and `task.get` use for
            // the same quantity. Both spellings exist in the store today,
            // so the question is which neighbourhood `cost` belongs to,
            // and it is this one: it is a report aggregate, it is read
            // beside `report.summary`'s groups, and the shared render
            // helpers (`tokens::BUCKETS`, `tokens::dominant_cell`) key off
            // these names. A sibling method spelling the same sum
            // differently is the drift D30 legislates against.
            let mut cost = Map::new();
            cost.insert("tokens_in".into(), json!(self.tokens_in));
            cost.insert("tokens_out".into(), json!(self.tokens_out));
            cost.insert("tokens_cache_read".into(), json!(self.tokens_cache_read));
            cost.insert(
                "tokens_cache_creation".into(),
                json!(self.tokens_cache_creation),
            );
            // D167: the unsplit total beside the four, never inside them.
            cost.insert("tokens_unsplit".into(), json!(self.tokens_unsplit));
            cost.insert("n".into(), json!(self.measured));
            // Absent rather than null when nothing was measured: a
            // confidence grading describes figures, and there are none.
            if let Some(c) = &self.confidence {
                cost.insert("confidence".into(), json!(c));
            }
            obj.insert("cost".into(), Value::Object(cost));
        }
        if wants("silent") {
            self.silent.sort_unstable();
            obj.insert(
                "silent".into(),
                json!({
                    "count": self.silent.len(),
                    "n": self.completions,
                    "rate": rate(self.silent.len() as i64, self.completions),
                    "refs": self.silent,
                }),
            );
        }
        if wants("unbriefed") {
            self.unbriefed.sort_unstable();
            obj.insert(
                "unbriefed".into(),
                json!({
                    "count": self.unbriefed.len(),
                    "n": self.completions,
                    "rate": rate(self.unbriefed.len() as i64, self.completions),
                    "refs": self.unbriefed,
                }),
            );
        }
        if wants("unproven") {
            self.unproven.sort_unstable();
            obj.insert(
                "unproven".into(),
                json!({
                    "count": self.unproven.len(),
                    "n": self.criteriaed,
                    "rate": rate(self.unproven.len() as i64, self.criteriaed),
                    "refs": self.unproven,
                    "failed": self.unproven_failed,
                }),
            );
        }
        if wants("overrun") {
            self.overrun.sort_unstable();
            obj.insert(
                "overrun".into(),
                json!({
                    "count": self.overrun.len(),
                    "n": self.budgeted,
                    "rate": rate(self.overrun.len() as i64, self.budgeted),
                    "refs": self.overrun,
                }),
            );
        }
        if wants("abandonment") {
            self.abandoned.sort_unstable();
            obj.insert(
                "abandonment".into(),
                json!({
                    "count": self.abandoned.len(),
                    "n": self.closed,
                    "rate": rate(self.abandoned.len() as i64, self.closed),
                    "tracked_total": iso_duration(self.abandoned_secs),
                    "refs": self.abandoned,
                }),
            );
        }
        Value::Object(obj)
    }
}

/// `numerator / denominator` as a JSON number, or `null` when there is nothing
/// to divide by.
///
/// Null rather than 0.0 because the two say different things and a reader
/// cannot tell them apart once printed: 0.0 is "none of them", null is "there
/// were none". D137 asks every rate to carry its denominator; this is the case
/// where the denominator is what there is to say.
fn rate(numerator: i64, denominator: i64) -> Value {
    if denominator <= 0 {
        return Value::Null;
    }
    json!(numerator as f64 / denominator as f64)
}

/// The median of `samples`, or `null` when there are none. Sorts in place.
///
/// A median and not a mean, because one task that ran ten times its estimate
/// would otherwise become the project's calibration figure. At even `n` it is
/// the mean of the two middle samples, the ordinary convention.
fn median(samples: &mut [f64]) -> Value {
    if samples.is_empty() {
        return Value::Null;
    }
    samples.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let mid = samples.len() / 2;
    let m = if samples.len().is_multiple_of(2) {
        (samples[mid - 1] + samples[mid]) / 2.0
    } else {
        samples[mid]
    };
    json!(m)
}
