//! When each second of a task's tracked time was earned, read from the event log.

use super::*;
use crate::storage::NOT_UNDONE;

impl Engine {
    /// Reconstruct every task's tracked intervals — `(start, end)` pairs — from
    /// the event log, the only place that knows WHEN each second of
    /// `tracked_seconds` was earned. The `tasks` row itself carries only the
    /// lifetime sum (D97's motivating bug: a report windowed on that sum alone
    /// can only ever attribute it whole, to whichever month the task last
    /// touched the clock).
    ///
    /// `stop` closes the interval its own `start` opened. `done` and `cancel`
    /// close one too, WITHOUT a `stop` event of their own (`task_done`,
    /// `task_cancel` fold the elapsed time into `tracked_seconds` directly) —
    /// so a `start` with no matching `stop` is closed by whichever of
    /// `stop`/`done`/`cancel` comes next for that task, using the CLOSING
    /// event's own `ts`. Neither event's payload is read: `start`'s `ts` and
    /// the closing event's `ts` are the exact two endpoints already, which is
    /// simpler than parsing `stop`'s `tracked` back out of an ISO-8601 string
    /// and sidesteps the very asymmetry noted in audit #190 (`done`/`cancel`
    /// carry no `tracked` field at all).
    ///
    /// A task still active when this runs has an unclosed `start`; its
    /// interval is closed at `now_ts` — the same instant the rest of this
    /// report resolves against — so time still on the clock counts toward a
    /// window that reaches the present, matching the dashboard's "now card".
    ///
    /// An undone event is left out, because an undone `stop` closed nothing. So
    /// is the `stop` that the undo of a `start` writes: an interval from before
    /// that start may run again by then.
    pub(super) fn task_tracked_intervals(
        &self,
        now_ts: Timestamp,
    ) -> Result<HashMap<String, Vec<(Timestamp, Timestamp)>>, ApiError> {
        let mut stmt = self.conn().prepare(&format!(
            "SELECT entity_id, op, ts FROM events \
             WHERE entity = 'task' AND op IN ('start', 'stop', 'done', 'cancel') \
               AND CASE WHEN json_valid(payload) THEN payload ->> 'undoes' END IS NULL \
               AND {NOT_UNDONE} ORDER BY id ASC"
        ))?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })?;

        let mut open: HashMap<String, Timestamp> = HashMap::new();
        let mut out: HashMap<String, Vec<(Timestamp, Timestamp)>> = HashMap::new();
        for row in rows {
            let (task_id, op, ts) = row?;
            // A row this reader cannot parse contributes no interval rather
            // than aborting the whole report — the same "degrade, never
            // panic" rule `parse_ts`'s callers already follow in both
            // reports.
            let Some(at) = parse_ts(&ts) else { continue };
            match op.as_str() {
                "start" => {
                    open.insert(task_id, at);
                }
                _ => {
                    if let Some(started) = open.remove(&task_id) {
                        out.entry(task_id).or_default().push((started, at));
                    }
                }
            }
        }
        for (task_id, started) in open {
            out.entry(task_id).or_default().push((started, now_ts));
        }
        Ok(out)
    }
}

/// Seconds of overlap between `intervals` and the half-open window
/// `[since, until)` — either bound `None` meaning unbounded on that side.
/// Shared by nothing else on purpose: this is `report.summary`'s one
/// consumer, over intervals [`Engine::task_tracked_intervals`] already
/// resolved to instants, so there is no bound left to fail to parse here.
pub(super) fn windowed_overlap_secs(
    intervals: &[(Timestamp, Timestamp)],
    since: Option<Timestamp>,
    until: Option<Timestamp>,
) -> i64 {
    intervals
        .iter()
        .map(|(start, end)| {
            let lo = since.map_or(*start, |s| s.max(*start));
            let hi = until.map_or(*end, |u| u.min(*end));
            if hi > lo {
                hi.as_second() - lo.as_second()
            } else {
                0
            }
        })
        .sum()
}
