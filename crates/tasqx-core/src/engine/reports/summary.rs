//! `report.summary`.

use super::report_params::{group_key, parse_metrics, report_group_by, report_window};
use super::summary_agg::SummaryAgg;
use super::tracked_intervals::windowed_overlap_secs;
use super::*;

impl Engine {
    /// `report.summary` — counts and totals per group. Params: `group_by` (one
    /// of [`SUMMARY_GROUP_BY`], default the first), `filter`, `metrics` (a
    /// subset of [`SUMMARY_METRICS`], default `count`), `all`.
    ///
    /// Cancelled tasks are excluded — D24's `Status::counts_in_reports`
    /// partition, which is why `done` still counts and `cancelled` does not —
    /// unless `all` is set OR the `filter` names a status itself, in which case
    /// the caller's explicit ask wins over the default. An unknown metric is refused
    /// rather than dropped: a table quietly missing a column still looks like a
    /// valid table.
    pub fn report_summary(&self, p: &Value) -> Result<Value, ApiError> {
        // D35: `unwrap_or_else` fires only on a genuinely ABSENT value now, so
        // `group_by: ""` reaches the vocabulary check below instead of silently
        // becoming the default axis — the closed-set rule of D34, which
        // `group_by: "bogus"` already got and `""` did not.
        let group_by = report_group_by(p)?;
        // Validated against the same constant the MCP schema renders its `enum`
        // from. It used to `filter_map` unknown names away and answer `ok`, so
        // `metrics:["overdeu"]` produced a table with the column missing — the
        // `fields` and sort-key drop again, on the surface that had already
        // published its valid set and simply did not enforce it.
        let metrics = parse_metrics(p, &SUMMARY_METRICS, false)?;

        // Kept as a string as well as a parsed filter: the result echoes it,
        // because a report that names no scope is a total that can be read
        // against the wrong period (D69). The filter DSL carries
        // `completed.after:`/`completed.before:`, so "what did this week cost"
        // is one call — and the answer used to come back with `generated` (the
        // time of the call, easy to misread as the boundary) and nothing else.
        let filter_str = opt_str(p, "filter")?.unwrap_or_default();
        // THE operation's clock: filter binding, every row's wait/schedule
        // release, the overdue comparison and `generated` all resolve against
        // this one instant — it used to be read three separate times here.
        let now_ts = crate::clock::now();
        let filter = Filter::parse(&filter_str, now_ts).map_err(ApiError::bad_request)?;
        validate_filter_projects(self.conn(), &filter)?;

        // D97: `since`/`until` window WHEN THE SPEND HAPPENED — a task tracked
        // time, or logged a token measurement — which is a different axis from
        // `filter`'s `completed.after:`/`completed.before:` entirely. `filter`
        // still decides which tasks the report is ABOUT; `since`/`until` bound
        // which slice of each selected task's history counts toward
        // `tracked_total` and the four token buckets.
        //
        // Audit #190/#224: the only date-scoped report was `completed.*`,
        // which sums a task's WHOLE lifetime tracked/token totals onto
        // whichever month it happened to close in — a task worked in July,
        // closed in September, banked all of July's hours as September's, and
        // a measurement written today attributed to a task closed weeks ago
        // was invisible to "what did we spend this week". Both are the same
        // mistake: attributing a rollup by an unrelated date field instead of
        // by the instant the work or the measurement actually landed.
        let (since, until) = report_window(p, now_ts)?;
        let windowed = since.is_some() || until.is_some();
        // Reconstructed only when asked for: every other caller pays nothing
        // for a query this report never makes. See `task_tracked_intervals`
        // for why the event log, not `tasks.tracked_seconds`, is the source.
        let intervals = if windowed {
            self.task_tracked_intervals(now_ts)?
        } else {
            HashMap::new()
        };

        // D24: a report is an *aggregation*, so abandoned work must not inflate
        // any total. tasqx has no hard delete (DESIGN.md §7, "No hidden bulk
        // delete") — cancelling is how you get rid of a task — so without this
        // every throwaway task counted forever. `done` deliberately still
        // counts: completed work is real work and carries nearly all the
        // tracked time.
        //
        // Resolution order (D24): `all` wins; otherwise a caller who already
        // named a status is taken literally, so `status:cancelled` returns
        // cancelled tasks rather than a baffling empty table; otherwise the
        // default applies. The rule lives here, in core, so the CLI, the HTML
        // report and MCP agents all inherit one answer.
        let all = opt_bool(p, "all")?.unwrap_or(false);
        let apply_default = !all && !filter.constrains_status();

        // Accumulator per group key (insertion via BTreeMap => sorted output).
        use std::collections::BTreeMap;
        let mut groups: BTreeMap<String, SummaryAgg> = BTreeMap::new();
        // #234 item 12: D24 excludes cancelled tasks from the default report
        // for the reason its own decision gives — counting abandoned work
        // would inflate every total forever — but that ruling is about task
        // COUNTS, not about spend already incurred, and the default view
        // dropped a cancelled task's token measurements with nothing saying
        // so. This does not change what the default totals ARE (that is a
        // design question for whoever owns D24); it only stops the omission
        // from being silent.
        let mut tokens_excluded_cancelled_tasks: i64 = 0;

        for snapshot in
            self.load_task_snapshots_for(super::task::SnapshotParts::REPORT_SUMMARY, now_ts)?
        {
            let t = &snapshot.task;
            if apply_default && !t.status.counts_in_reports() {
                let spent = snapshot.tokens.iter().any(|m| {
                    let n = |key: &str| m.get(key).and_then(Value::as_i64).unwrap_or(0);
                    n("input_tokens") != 0
                        || n("output_tokens") != 0
                        || n("cache_read_tokens") != 0
                        || n("cache_creation_tokens") != 0
                        || n("total_tokens") != 0
                });
                if spent {
                    tokens_excluded_cancelled_tasks += 1;
                }
                continue;
            }
            let ctx = MatchCtx::from(&snapshot);
            if !filter.matches_with_claims(&ctx, &snapshot.claims()) {
                continue;
            }
            // D28: the group *key* is a read surface, so `group_key` goes through
            // the one choke point (`Task::status_text`) that prefers the stored
            // text over the in-memory placeholder. `t.status.as_str()` filed an
            // unrecognized status under `pending` — the placeholder D24's scope
            // check deliberately keeps counting, but which no surface may print
            // as fact — while `task.list` and `store.export` named the same row
            // `Done`. Only the label changes: `ctx.status` above still carries
            // the placeholder, because that is what keeps the anomalous row
            // inside the default `@working` view.
            //
            // Arbitrary text in this slot is already the norm — `project` feeds
            // user input through it — and both renderers sanitise it (render.rs
            // `san`, html.rs `esc`).
            let key = group_key(t, &group_by);
            let agg = groups.entry(key).or_default();
            agg.count += 1;
            // Saturating: a single estimate is bounded by `duration_secs`, but a
            // roll-up sums arbitrarily many rows. A clamped total is wrong-but-
            // visible; a wrapped one is negative nonsense and a panic in debug.
            if let Some(e) = t.estimate.as_deref().and_then(duration_secs) {
                agg.est_secs = agg.est_secs.saturating_add(e);
            }
            // D97: with a window, `tracked_secs` is the sum of this task's
            // interval OVERLAP with `[since, until)`, not its lifetime total —
            // a task with no interval inside the window contributes 0 even
            // though `t.tracked_seconds` is nonzero, which is the whole fix.
            let tracked_contribution = if windowed {
                intervals
                    .get(&t.id)
                    .map(|ivs| windowed_overlap_secs(ivs, since, until))
                    .unwrap_or(0)
            } else {
                // D166: the running interval counts here as it does on
                // `task.get`, through the same sum.
                t.tracked_at(now_ts)
            };
            agg.tracked_secs = agg.tracked_secs.saturating_add(tracked_contribution);
            // A task carries many measurements (#11); its contribution to the
            // group is the sum of the four buckets across them. Saturating for
            // the same reason as the duration roll-ups above. Scope is already
            // handled: this runs only for tasks that survived the D24 skip and
            // the filter, so cancelled work stays out unless `all:true`.
            //
            // D188: a self-report superseded by a HIGH transcript or
            // telemetry row must not also add its own count here, or the
            // group would bill the identical spend twice.
            agg.add_tokens(&snapshot.tokens, windowed, since, until);
            // Shared with the filter DSL's `due.before:now` (#148) so this
            // count and that query can no longer independently drift.
            if is_overdue(t.status.can_be_overdue(), t.due.as_deref(), now_ts) {
                agg.overdue += 1;
            }
        }

        // Confidence is metadata about the token figures specifically, so it
        // travels with them: a caller who asked for none of the four buckets
        // gets no confidence marker either, rather than a field describing a
        // number this response never printed.
        let token_metric_requested = metrics.iter().any(|m| m.starts_with("tokens_"));

        let mut out = Vec::new();
        for (key, agg) in groups {
            out.push(agg.row(&group_by, key, &metrics, token_metric_requested));
        }

        Ok(json!({
            "groups": out,
            // The same instant everything above resolved against — not a
            // fourth clock read (`util::now` is `Timestamp::now().to_string()`,
            // so the wire format is unchanged).
            "generated": now_ts.to_string(),
            "filter": filter_str,
            "all": all,
            // #234 item 12: how many cancelled tasks the D24 default just
            // excluded that had non-zero token spend — always 0 under `all`
            // or a filter that already names a status. Additive to the v1
            // shape (see `R_REPORT_SUMMARY` in `tests/conformance/reports.rs`).
            "tokens_excluded_cancelled_tasks": tokens_excluded_cancelled_tasks,
            // D97: echoed for the same reason `filter` is (D69) — a report
            // whose `tracked_total`/token buckets are window-scoped must say
            // so, rather than let the reader assume a lifetime total. `null`
            // when omitted, exactly like an unset date field elsewhere.
            "since": since.map(|t| t.to_string()),
            "until": until.map(|t| t.to_string()),
            // See `task_list`'s field of the same name: an empty `groups` on
            // a genuinely empty store reads identically to one where the
            // filter matched nothing, and only this tells them apart (#233).
            "store_empty": self.store_is_empty()?,
        }))
    }
}
