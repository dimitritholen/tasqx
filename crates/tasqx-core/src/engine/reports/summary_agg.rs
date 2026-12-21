//! What one group of `report.summary` adds up, and the row it becomes.

use super::*;

/// `report.summary`'s accumulator for one group.
#[derive(Default)]
pub(super) struct SummaryAgg {
    pub(super) count: i64,
    pub(super) est_secs: i64,
    pub(super) tracked_secs: i64,
    pub(super) overdue: i64,
    // The four token buckets stay separate all the way through (research
    // rule #5: cache tokens cost a fraction, so a blended total would
    // lie). Since D50 they stay separate past emit too: the blended
    // `tokens_total` is no longer a metric at all.
    tokens_in: i64,
    tokens_out: i64,
    tokens_cache_read: i64,
    tokens_cache_creation: i64,
    // D167: counts a reporter could not split, summed apart from the
    // four and never folded into them.
    tokens_unsplit: i64,
    // D50's trust hierarchy lives in `source`/`confidence` per
    // measurement (#217). The four buckets above blend every
    // measurement's counts together with no way back to which row
    // contributed what, so the group's WORST confidence is tracked
    // alongside them — the one fact a blended total must not drop.
    tokens_confidence: Option<String>,
}

impl SummaryAgg {
    pub(super) fn add_tokens(
        &mut self,
        tokens: &[Value],
        windowed: bool,
        since: Option<Timestamp>,
        until: Option<Timestamp>,
    ) {
        for m in tokens::rollup_measurements(tokens) {
            // D97: windowed, a measurement counts only if IT was recorded
            // inside `[since, until)` — `created` is the instant the spend
            // was measured, independent of when its task completed (or
            // whether it ever did).
            if windowed {
                // A variable key, not a literal `.get("created")` chain:
                // `no_engine_param_is_read_with_a_raw_json_accessor`
                // (D32) bans that shape store-wide because it cannot tell
                // "absent" from "wrong type" — the same reason `bucket`
                // two lines below reads through a closure parameter
                // rather than four literal `.get("...")` calls.
                let field = |key: &str| m.get(key).and_then(Value::as_str);
                let created = field("created").and_then(parse_ts);
                let in_window = match created {
                    Some(c) => since.is_none_or(|s| c >= s) && until.is_none_or(|u| c < u),
                    None => false,
                };
                if !in_window {
                    continue;
                }
            }
            let bucket = |name: &str| m.get(name).and_then(Value::as_i64).unwrap_or(0);
            self.tokens_in = self.tokens_in.saturating_add(bucket("input_tokens"));
            self.tokens_out = self.tokens_out.saturating_add(bucket("output_tokens"));
            self.tokens_cache_read = self
                .tokens_cache_read
                .saturating_add(bucket("cache_read_tokens"));
            self.tokens_cache_creation = self
                .tokens_cache_creation
                .saturating_add(bucket("cache_creation_tokens"));
            self.tokens_unsplit = self.tokens_unsplit.saturating_add(bucket("total_tokens"));
            let str_field = |name: &str| m.get(name).and_then(Value::as_str);
            if let Some(c) = str_field("confidence") {
                self.tokens_confidence = crate::tokens::worst_confidence(
                    self.tokens_confidence.as_deref().into_iter().chain([c]),
                )
                .map(str::to_string);
            }
        }
    }

    pub(super) fn row(
        self,
        group_by: &str,
        key: String,
        metrics: &[String],
        token_metric_requested: bool,
    ) -> Value {
        let mut obj = Map::new();
        obj.insert(group_by.to_string(), Value::String(key));
        obj.insert("count".into(), json!(self.count));
        for m in metrics {
            match m.as_str() {
                "count" => {}
                "est_total" => {
                    obj.insert("est_total".into(), json!(iso_duration(self.est_secs)));
                }
                "tracked_total" => {
                    obj.insert(
                        "tracked_total".into(),
                        json!(iso_duration(self.tracked_secs)),
                    );
                }
                "overdue" => {
                    obj.insert("overdue".into(), json!(self.overdue));
                }
                "tokens_in" => {
                    obj.insert("tokens_in".into(), json!(self.tokens_in));
                }
                "tokens_out" => {
                    obj.insert("tokens_out".into(), json!(self.tokens_out));
                }
                "tokens_cache_read" => {
                    obj.insert("tokens_cache_read".into(), json!(self.tokens_cache_read));
                }
                "tokens_cache_creation" => {
                    obj.insert(
                        "tokens_cache_creation".into(),
                        json!(self.tokens_cache_creation),
                    );
                }
                "tokens_unsplit" => {
                    obj.insert("tokens_unsplit".into(), json!(self.tokens_unsplit));
                }
                _ => {}
            }
        }
        // D50's trust hierarchy (#217): the group's worst confidence,
        // carried past the sum that erases which measurement contributed
        // what. `report.summary`'s clients (the terminal report, the HTML
        // page, `--json dashboard`) render a token figure with no source
        // marker at all today — this is the field that lets them stop.
        if token_metric_requested {
            if let Some(c) = &self.tokens_confidence {
                obj.insert("tokens_confidence".into(), json!(c));
            }
        }
        Value::Object(obj)
    }
}
