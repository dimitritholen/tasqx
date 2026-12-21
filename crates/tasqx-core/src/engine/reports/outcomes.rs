//! `report.outcomes`, and the per-task facts it reads besides the closing history.

use super::outcome_agg::OutcomeAgg;
use super::report_params::{group_key, parse_metrics, report_group_by, report_window};
use super::*;

impl Engine {
    /// `report.outcomes` — D137. What the work did, as opposed to what it cost.
    /// Params: `group_by` (one of [`SUMMARY_GROUP_BY`], default the first),
    /// `filter`, `metrics` (a subset of `OUTCOME_METRICS`, default all of
    /// them), `since`/`until`.
    ///
    /// Writes nothing and adds no table: every figure is derived from rows the
    /// store already held. That is the ruling's own load-bearing claim — it is
    /// what makes the first run of this report **retroactive**, so D136, D138
    /// and D139 have a baseline without a measurement period first.
    ///
    /// The unit is the task, and a task is in scope when its most recent
    /// CLOSING event — a `done`, a `cancel`, or the `modify` that set
    /// `status: cancelled` — falls inside the window. Current status is
    /// deliberately not the scope test: a completion that was reopened is
    /// `pending` again, and scoping on status would drop precisely the rework
    /// this report exists to count.
    ///
    /// Every rate is emitted beside the `n` it was computed over. D137 rules
    /// that a rate over three completions and one over ninety are different
    /// claims that print identically, so no rate here is reachable without its
    /// denominator.
    pub fn report_outcomes(&self, p: &Value) -> Result<Value, ApiError> {
        let group_by = report_group_by(p)?;
        // Absent means ALL of them, which is where this differs from
        // `report.summary`'s `count`-only default: the metrics are meant to be
        // read together, and a rework rate with no cost beside it invites the
        // wrong fix. An unknown name is refused rather than dropped, the
        // `SUMMARY_METRICS` lesson applied before it can be relearned here.
        let metrics = parse_metrics(p, &OUTCOME_METRICS, true)?;
        let wants = |m: &str| metrics.iter().any(|x| x == m);

        let filter_str = opt_str(p, "filter")?.unwrap_or_default();
        let now_ts = crate::clock::now();
        let filter = Filter::parse(&filter_str, now_ts).map_err(ApiError::bad_request)?;
        validate_filter_projects(self.conn(), &filter)?;

        // D97's window vocabulary, not a second one — but over a different
        // axis than `report.summary` uses it for. There it bounds WHEN SPEND
        // HAPPENED inside a task's life; here it bounds WHEN THE TASK CLOSED,
        // because every metric below is a property of a closing rather than of
        // an interval.
        let (since, until) = report_window(p, now_ts)?;

        let history = self.task_closing_history()?;
        let annotated = self.annotated_task_ids()?;
        let briefed = self.briefed_task_ids()?;
        // Hoisted: one grouped read for the whole report, never one per task —
        // the N+1 `SnapshotParts` exists to forbid, and this loop walks every
        // task in the store.
        let open_checks = self.open_check_counts()?;

        use std::collections::BTreeMap;
        let mut groups: BTreeMap<String, OutcomeAgg> = BTreeMap::new();

        for snapshot in
            self.load_task_snapshots_for(super::task::SnapshotParts::REPORT_SUMMARY, now_ts)?
        {
            let t = &snapshot.task;
            let Some(close) = history.get(&t.id) else {
                // Never closed: open work is not an outcome yet. This is the
                // one exclusion in the report and it is a definition, not a
                // filter — `report.summary` is the read for work in flight.
                continue;
            };
            if let Some(s) = since {
                if close.at < s {
                    continue;
                }
            }
            if let Some(u) = until {
                if close.at >= u {
                    continue;
                }
            }
            let ctx = MatchCtx::from(&snapshot);
            if !filter.matches_with_claims(&ctx, &snapshot.claims()) {
                continue;
            }
            // D28's choke point, for the same reason `report.summary` uses it:
            // the group key is a read surface and may not print a placeholder
            // as fact.
            let key = group_key(t, &group_by);
            let agg = groups.entry(key).or_default();
            agg.add_close(
                t,
                close,
                &snapshot.tokens,
                &annotated,
                &briefed,
                &open_checks,
            );
        }

        let mut out = Vec::new();
        for (key, agg) in groups {
            out.push(agg.row(&group_by, key, wants));
        }

        Ok(json!({
            "groups": out,
            "group_by": group_by,
            "metrics": metrics,
            "generated": now_ts.to_string(),
            // Echoed for D69's reason, the same one `report.summary` echoes
            // them for: a rate read against the wrong scope or period is worse
            // than no rate, because it is actionable and wrong.
            "filter": filter_str,
            "since": since.map(|t| t.to_string()),
            "until": until.map(|t| t.to_string()),
            "store_empty": self.store_is_empty()?,
        }))
    }

    /// Per task, `(criteria, still open, failed)` — the numbers `unproven`
    /// needs (D138, D205).
    ///
    /// One grouped statement rather than a set of ids like
    /// [`Self::annotated_task_ids`], because this metric asks two questions of
    /// the same rows: whether the task had criteria at all (its denominator)
    /// and whether any went unmarked or failed (its count). A task absent from the map
    /// has no criteria and is in neither.
    fn open_check_counts(&self) -> Result<HashMap<String, (i64, i64, i64)>, ApiError> {
        let mut stmt = self.conn().prepare(
            "SELECT task_id, COUNT(*), SUM(CASE WHEN state = 'open' THEN 1 ELSE 0 END), \
             SUM(CASE WHEN state = 'failed' THEN 1 ELSE 0 END) \
             FROM checks GROUP BY task_id",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                (
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, i64>(3)?,
                ),
            ))
        })?;
        let mut out = HashMap::new();
        for r in rows {
            let (id, counts) = r?;
            out.insert(id, counts);
        }
        Ok(out)
    }

    /// The ids of tasks carrying at least one annotation.
    ///
    /// A set, not [`super::task::SnapshotParts`]'s `annotations` gate: `silent`
    /// asks whether there is any note at all, and loading every note to answer
    /// it is the log-shaped cost `REPORT_SUMMARY` was carved out to avoid.
    fn annotated_task_ids(&self) -> Result<HashSet<String>, ApiError> {
        let mut stmt = self
            .conn()
            .prepare("SELECT DISTINCT task_id FROM annotations")?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        let mut out = HashSet::new();
        for row in rows {
            out.insert(row?);
        }
        Ok(out)
    }

    /// D227: the ids of tasks with a `briefed` event — a `task.brief`, or a
    /// start that returned memory. One grouped read, like `annotated_task_ids`.
    // ponytail: any brief counts, before or after the close; compare against
    // `TaskClose::at` if a post-hoc brief ever needs to be told apart.
    fn briefed_task_ids(&self) -> Result<HashSet<String>, ApiError> {
        let mut stmt = self.conn().prepare(
            "SELECT DISTINCT entity_id FROM events WHERE entity = 'task' AND op = 'briefed'",
        )?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        let mut out = HashSet::new();
        for row in rows {
            out.insert(row?);
        }
        Ok(out)
    }
}
