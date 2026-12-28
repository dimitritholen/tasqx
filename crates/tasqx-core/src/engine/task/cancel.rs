//! `task.cancel`: close a task without completing it.

use super::claim_state::claim_close_guard;
use super::refusal::{article_for_status, guard_rev};
use super::*;

/// What a `task.cancel` call asks for, read before the lock.
pub(super) struct CancelAsk {
    expected_rev: Option<i64>,
    actor: Option<String>,
    force_claim: bool,
}

pub(super) fn cancel_ask(p: &Value) -> Result<CancelAsk, ApiError> {
    Ok(CancelAsk {
        expected_rev: opt_i64(p, "expected_rev")?,
        actor: opt_str_nonempty(p, "actor")?,
        force_claim: opt_bool(p, "force_claim")?.unwrap_or(false),
    })
}

fn cancel_status_gate(status: Status) -> Result<(), ApiError> {
    if status.is_open() {
        return Ok(());
    }
    Err(ApiError::conflict(format!(
        "cannot cancel {} {} task (only triage|backlog|pending|active -> cancelled)",
        article_for_status(status),
        status.as_str()
    )))
}

impl Engine {
    /// `task.cancel` — abandon a task. Param: `ref`. `backlog|pending|active ->
    /// cancelled`. The row is retained, not deleted, which is what keeps the
    /// event log and the short_id sequence honest; it simply stops counting in
    /// reports (`Status::counts_in_reports`).
    pub fn task_cancel(&self, p: &Value) -> Result<Value, ApiError> {
        let target = ref_param(p)?;
        let ask = cancel_ask(p)?;
        let tx = self.begin_mutation()?;
        let task = self.resolve_ref_value_on(&tx, target)?;
        let out = self.cancel_within(&tx, &task, &ask)?;
        tx.commit()?;
        Ok(out)
    }

    /// The cancellation in the caller's transaction, of the `task` read in it.
    pub(super) fn cancel_within(
        &self,
        tx: &Transaction,
        task: &Task,
        ask: &CancelAsk,
    ) -> Result<Value, ApiError> {
        guard_rev(ask.expected_rev, task)?;
        cancel_status_gate(task.status)?;
        // D236, after the status check so the first refusal names the cause.
        let closed = claim_close_guard(tx, task, ask.actor.as_deref(), ask.force_claim)?;
        let claim_forced = closed.forced;

        let now_ts = crate::clock::now();
        let ts = now_ts.to_string();
        // Closing an open interval into tracked time, exactly as stop/done do.
        let elapsed = if task.status == Status::Active {
            seconds_between(task.active_since.as_deref(), now_ts)
        } else {
            0
        };
        let total = task.tracked_seconds + elapsed;
        let mut cancel_payload = json!({ "from": task.status.as_str() });
        // D236: the claim this cancellation ends, so `undo` can put it back.
        if let Some((by, until)) = &closed.stored {
            cancel_payload["claim"] = json!({ "holder": by, "expires": until });
        }
        if let Some(by) = &claim_forced {
            cancel_payload["claim_forced"] = json!(by);
        }
        // D189: cancelling a running task closes its interval, and names it.
        if task.status == Status::Active {
            cancel_payload["interval_started"] = json!(task.active_since);
            // D215: the seconds it folded in, exactly, for `undo`.
            cancel_payload["interval"] = json!(iso_duration(elapsed));
        }

        tx.execute(
            "UPDATE tasks SET status='cancelled', active_since=NULL, \
             tracked_seconds=?1, rev=?2, modified=?3 WHERE id=?4",
            params![total, task.rev + 1, ts, task.id],
        )?;
        insert_event(tx, Entity::Task, &task.id, "cancel", &cancel_payload)?;
        // Cancelling a blocker resolves it (D11), so dependents may become
        // actionable — surface the same unblock cascade task.done reports.
        let unblocked = Self::compute_unblocked(tx, &task.id)?;

        Ok(commands::TaskCancelled {
            short_id: task.short_id,
            unblocked,
        }
        .into())
    }
}
