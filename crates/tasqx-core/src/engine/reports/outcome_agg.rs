//! What one group of `report.outcomes` adds up.

use super::closing_history::TaskClose;
use super::*;

/// `report.outcomes`' accumulator for one group.
#[derive(Default)]
pub(super) struct OutcomeAgg {
    /// Tasks in scope whose most recent close was a completion.
    pub(super) completions: i64,
    /// Tasks in scope, closed either way — abandonment's denominator.
    pub(super) closed: i64,
    pub(super) rework: Vec<i64>,
    /// D150: completions that overrode still-open blockers. Read
    /// against `completions`, like `rework` — see `OUTCOME_METRICS`.
    pub(super) forced: Vec<i64>,
    pub(super) silent: Vec<i64>,
    /// D227: completions of a task no brief or memory-carrying start
    /// ever read for. Read against `completions`, like `silent`.
    pub(super) unbriefed: Vec<i64>,
    pub(super) abandoned: Vec<i64>,
    pub(super) abandoned_secs: i64,
    pub(super) ratios: Vec<f64>,
    /// Completions that carried a budget — `overrun`'s denominator.
    pub(super) budgeted: i64,
    pub(super) overrun: Vec<i64>,
    /// Completions that carried acceptance criteria — `unproven`'s
    /// denominator.
    pub(super) criteriaed: i64,
    pub(super) unproven: Vec<i64>,
    /// D205: how many of `unproven` had a check marked failed.
    pub(super) unproven_failed: i64,
    pub(super) tokens_in: i64,
    pub(super) tokens_out: i64,
    pub(super) tokens_cache_read: i64,
    pub(super) tokens_cache_creation: i64,
    /// D167: unsplit counts, apart from the four.
    pub(super) tokens_unsplit: i64,
    /// Completions that contributed at least one measurement — the
    /// denominator `cost` is read against, which is NOT `completions`:
    /// a report whose cost covers three of twelve completions must not
    /// look like one that covers all twelve.
    pub(super) measured: i64,
    /// D50's trust hierarchy survives the sum, exactly as it does in
    /// `report.summary`: the group's WORST grading, carried beside a
    /// total that has erased which measurement contributed what.
    pub(super) confidence: Option<String>,
}

impl OutcomeAgg {
    pub(super) fn add_close(
        &mut self,
        t: &Task,
        close: &TaskClose,
        tokens: &[Value],
        annotated: &HashSet<String>,
        briefed: &HashSet<String>,
        open_checks: &HashMap<String, (i64, i64, i64)>,
    ) {
        self.closed += 1;
        if !close.completed {
            // Abandonment is work that was STARTED and then cancelled. A
            // task cancelled without ever being started cost nothing and
            // is not abandoned effort — it is a task that went away, which
            // is what cancelling is for.
            if close.ever_started {
                self.abandoned.push(t.short_id);
                self.abandoned_secs = self.abandoned_secs.saturating_add(t.tracked_seconds);
            }
            return;
        }
        self.completions += 1;
        // Rework is a completion that came back. `reopen` carries `from`,
        // so a reopen out of `cancelled` — resurrecting abandoned work —
        // is not counted here: nothing was completed to come back.
        if close.reopened_from_done {
            self.rework.push(t.short_id);
        }
        // D150: a completion that went ahead of its dependencies. Read off
        // the completion event rather than off the dependency graph as it
        // stands now — by the time anyone runs this report the blockers
        // have usually closed, and the question is what was true when the
        // task was completed.
        if close.forced {
            self.forced.push(t.short_id);
        }
        if !annotated.contains(&t.id) {
            self.silent.push(t.short_id);
        }
        if !briefed.contains(&t.id) {
            self.unbriefed.push(t.short_id);
        }
        // Calibration needs both numbers to be a ratio at all; a
        // completion missing either contributes to no `n`, which is why
        // the metric reports its own rather than borrowing `completions`.
        if let Some(est) = t.estimate.as_deref().and_then(duration_secs) {
            if est > 0 && t.tracked_seconds > 0 {
                self.ratios.push(t.tracked_seconds as f64 / est as f64);
            }
        }
        // D138: a completion carrying a criterion nobody marked. This is
        // what gives the counted-not-blocked ruling its teeth — a
        // maintainer sees the pattern here, rather than an agent hitting
        // one refusal at a time.
        // D205: proven means every check PASSED — a failed one is as
        // unproven as an open one, and counted apart as `failed`.
        if let Some((total, open, failed)) = open_checks.get(&t.id).copied() {
            if total > 0 {
                self.criteriaed += 1;
                if open + failed > 0 {
                    self.unproven.push(t.short_id);
                }
                if failed > 0 {
                    self.unproven_failed += 1;
                }
            }
        }
        // D139: the overrun, and the first evidence this roadmap has had
        // about task size. The gauge is recomputed from the same
        // measurements the cost buckets below read, rather than from a
        // stored verdict: `over` is derived on every read precisely so it
        // cannot go stale against a budget somebody edited afterwards.
        if let Some(budget) = t.budget_tokens {
            self.budgeted += 1;
            // D188: the same superseded-self-report filter `fresh_tokens`
            // (`task.get`'s budget hint) applies, so a superseded
            // self-report cannot add a second fresh count on top of the
            // transcript that replaced it.
            let fresh: i64 = tokens::rollup_measurements(tokens)
                .into_iter()
                .fold(0, |sum, m| {
                    let bucket = |name: &str| m.get(name).and_then(Value::as_i64).unwrap_or(0);
                    sum.saturating_add(bucket("input_tokens"))
                        .saturating_add(bucket("output_tokens"))
                        .saturating_add(bucket("cache_creation_tokens"))
                        .saturating_add(bucket("total_tokens"))
                });
            if fresh > budget {
                self.overrun.push(t.short_id);
            }
        }
        let mut contributed = false;
        for m in tokens::rollup_measurements(tokens) {
            let bucket = |name: &str| m.get(name).and_then(Value::as_i64).unwrap_or(0);
            let (i, o, cr, cc, t) = (
                bucket("input_tokens"),
                bucket("output_tokens"),
                bucket("cache_read_tokens"),
                bucket("cache_creation_tokens"),
                bucket("total_tokens"),
            );
            if i == 0 && o == 0 && cr == 0 && cc == 0 && t == 0 {
                // D65: `tool`/`model` are recorded without a count and
                // write no measurement — but a zero-count row reaching
                // here from anywhere else must not inflate `measured`
                // either, for the same reason: it is not an observation.
                continue;
            }
            contributed = true;
            self.tokens_in = self.tokens_in.saturating_add(i);
            self.tokens_out = self.tokens_out.saturating_add(o);
            self.tokens_cache_read = self.tokens_cache_read.saturating_add(cr);
            self.tokens_cache_creation = self.tokens_cache_creation.saturating_add(cc);
            self.tokens_unsplit = self.tokens_unsplit.saturating_add(t);
            // A closure parameter rather than a literal key, the shape
            // `report_summary` uses two hundred lines up and for the same
            // reason: D32's guard bans the literal chain store-wide because
            // it cannot tell "absent" from "wrong type".
            let str_field = |name: &str| m.get(name).and_then(Value::as_str);
            if let Some(c) = str_field("confidence") {
                self.confidence = crate::tokens::worst_confidence(
                    self.confidence.as_deref().into_iter().chain([c]),
                )
                .map(str::to_string);
            }
        }
        if contributed {
            self.measured += 1;
        }
    }
}
