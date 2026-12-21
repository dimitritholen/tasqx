//! `task.adjust_tracked`: correct the tracked time of a task.

use super::*;

impl Engine {
    /// `task.adjust_tracked` — correct a task's tracked total by a signed
    /// `delta` (`-2h25m`, `+30m`), with a required `reason` (D166).
    ///
    /// The delta is folded into `tracked_seconds`, so every reader of the total
    /// — `report.outcomes`' calibration first — sees the corrected figure with
    /// no change of its own, and into `tracked_adjustment_seconds`, so a read
    /// can say how much of it is correction. It writes its own
    /// `adjust_tracked` event carrying the delta in seconds and the reason,
    /// which is what makes `undo` exact for it. Any status, `done` included:
    /// the time a stalled harness banked is found after the task closed.
    ///
    /// Refuses (`bad_request`) a delta that would take the STORED total below
    /// zero. A running interval does not count toward that floor — it is not
    /// banked yet, and a negative column would fail `store.import`'s own check
    /// on the next restore.
    pub fn task_adjust_tracked(&self, p: &Value) -> Result<Value, ApiError> {
        let target = ref_param(p)?.clone();
        let raw = req_str(p, "delta")?;
        let reason = req_str(p, "reason")?;
        let reason = reason.trim();
        if reason.is_empty() {
            return Err(ApiError::bad_request(
                "reason must say why tracked time is being corrected",
            ));
        }
        let delta = datetime::parse_signed_duration(&raw)?;

        let tx = self.begin_mutation()?;
        let task = self.resolve_ref_value_on(&tx, &target)?;
        let total = task.tracked_seconds.saturating_add(delta);
        if total < 0 {
            return Err(ApiError::bad_request(format!(
                "#{} has {} of tracked time banked, so {raw} would take it below zero",
                task.short_id,
                crate::datetime::human_duration(task.tracked_seconds)
            )));
        }
        let adjustment = task.tracked_adjustment_seconds.saturating_add(delta);
        let now_ts = crate::clock::now();
        let ts = now_ts.to_string();
        tx.execute(
            "UPDATE tasks SET tracked_seconds=?1, tracked_adjustment_seconds=?2, \
             rev=?3, modified=?4 WHERE id=?5",
            params![total, adjustment, task.rev + 1, ts, task.id],
        )?;
        insert_event(
            &tx,
            Entity::Task,
            &task.id,
            "adjust_tracked",
            &json!({ "delta_seconds": delta, "reason": reason }),
        )?;
        tx.commit()?;

        // As `task.get` would answer it: the running interval included.
        let reported = task.tracked_at(now_ts).saturating_add(delta);
        Ok(json!({
            "short_id": task.short_id,
            "title": task.title,
            "delta": signed_iso_duration(delta),
            "tracked": iso_duration(reported),
            "tracked_adjustment": signed_iso_duration(adjustment),
            "_rev": task.rev + 1,
        }))
    }
}
