//! `task.stop`: stop the clock on a task.

use super::claim_state::claim_close_guard;
use super::refusal::{article_for_status, guard_rev};
use super::*;

impl Engine {
    /// `task.stop` — close the open interval and fold it into
    /// [`Task::tracked_seconds`]. Param: `ref`. `active -> pending` only;
    /// stopping anything else is `conflict` rather than a no-op, because there
    /// is no interval to close and reporting success would say there was.
    pub fn task_stop(&self, p: &Value) -> Result<Value, ApiError> {
        let target = ref_param(p)?.clone();
        let expected_rev = opt_i64(p, "expected_rev")?;
        // D236: stopping another holder's claimed task needs `force_claim`.
        let actor = opt_str_nonempty(p, "actor")?;
        let force_claim = opt_bool(p, "force_claim")?.unwrap_or(false);
        let tx = self.begin_mutation()?;
        let task = self.resolve_ref_value_on(&tx, &target)?;
        guard_rev(expected_rev, &task)?;
        if task.status != Status::Active {
            return Err(ApiError::conflict(format!(
                "cannot stop {} {} task (only active -> pending)",
                article_for_status(task.status),
                task.status.as_str()
            )));
        }
        // After the status check, so the first refusal names the real cause.
        let claim_forced = claim_close_guard(&tx, &task, actor.as_deref(), force_claim)?.forced;

        let now_ts = crate::clock::now();
        let ts = now_ts.to_string();
        let elapsed = seconds_between(task.active_since.as_deref(), now_ts);
        let total = task.tracked_seconds + elapsed;

        tx.execute(
            "UPDATE tasks SET status='pending', active_since=NULL, \
             tracked_seconds=?1, rev=?2, modified=?3 WHERE id=?4",
            params![total, task.rev + 1, ts, task.id],
        )?;
        insert_event(
            &tx,
            Entity::Task,
            &task.id,
            "stop",
            // D189: the interval this closes, so a merge can place the close
            // after its start whatever the two machines' clocks said.
            &{
                let mut stop = json!({
                    "tracked": iso_duration(elapsed),
                    "interval_started": task.active_since,
                });
                if let Some(by) = &claim_forced {
                    stop["claim_forced"] = json!(by);
                }
                stop
            },
        )?;
        tx.commit()?;

        Ok(commands::TaskStopped {
            interval: iso_duration(elapsed),
            tracked: iso_duration(total),
            short_id: task.short_id,
            title: task.title,
        }
        .into())
    }
}
