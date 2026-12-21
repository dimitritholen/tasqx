//! `task.reopen`: put a closed task back.

use super::refusal::{article_for_status, guard_rev};
use super::*;

impl Engine {
    /// `task.reopen` — bring a closed task back. Param: `ref`. `done|cancelled
    /// -> pending`, clearing [`Task::completed`] so the reopened task cannot
    /// still answer a `completed.after:` query about a week it is no longer
    /// finished in.
    pub fn task_reopen(&self, p: &Value) -> Result<Value, ApiError> {
        let target = ref_param(p)?.clone();
        let expected_rev = opt_i64(p, "expected_rev")?;
        let tx = self.begin_mutation()?;
        let task = self.resolve_ref_value_on(&tx, &target)?;
        guard_rev(expected_rev, &task)?;
        match task.status {
            Status::Done | Status::Cancelled => {}
            other => {
                return Err(ApiError::conflict(format!(
                    "cannot reopen {} {} task (only done|cancelled -> pending)",
                    article_for_status(other),
                    other.as_str()
                )));
            }
        }

        // D238: a proposal that was declined, marked a duplicate or cancelled
        // comes back as a proposal, not as accepted work.
        let to = if task.status == Status::Cancelled && cancelled_from_triage(&tx, &task.id)? {
            Status::Triage
        } else {
            Status::Pending
        };
        let ts = now();
        tx.execute(
            // D165: the pin goes with the completion it belonged to; the next
            // `task.done` pins afresh.
            "UPDATE tasks SET status=?1, completed=NULL, delivered_annotation_id=NULL, \
             rev=?2, modified=?3 WHERE id=?4",
            params![to.as_str(), task.rev + 1, ts, task.id],
        )?;
        insert_event(
            &tx,
            Entity::Task,
            &task.id,
            "reopen",
            &json!({ "from": task.status.as_str(), "to": to.as_str() }),
        )?;
        // Read AFTER the UPDATE, so the reopened task is already back among
        // its dependents' unresolved blockers and the count below is the one
        // the store now holds.
        let blocked = Self::compute_reblocked(&tx, &task.id)?;
        tx.commit()?;

        Ok(commands::TaskReopened {
            short_id: task.short_id,
            status: to.as_str(),
            blocked,
        }
        .into())
    }
}

/// D238: whether the newest cancellation of `task_id` left `triage` — a
/// `cancel` event (decline, duplicate, cancel) or a `modify` that set
/// `cancelled`, whose `before` names the status it replaced. Newest by
/// `rowid`, the order the rows arrived, as `event.revert` reads it (#422).
fn cancelled_from_triage(tx: &rusqlite::Transaction, task_id: &str) -> Result<bool, ApiError> {
    let payload: Option<(String, String)> = tx
        .query_row(
            "SELECT op, payload FROM events WHERE entity_id = ?1 \
             AND (op = 'cancel' OR (op = 'modify' AND payload LIKE '%\"status\"%')) \
             ORDER BY rowid DESC LIMIT 1",
            params![task_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let Some((op, payload)) = payload else {
        return Ok(false);
    };
    let v: Value = serde_json::from_str(&payload).unwrap_or(Value::Null);
    let from = if op == "cancel" {
        &v["from"]
    } else {
        &v["before"]["status"]
    };
    Ok(from == Status::Triage.as_str())
}
