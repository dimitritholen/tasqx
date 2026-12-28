//! Taking back an `add`: the task is cancelled, not deleted (D392).

use super::change::Change;
use super::*;

/// Cancel the task an `add` made. A deleted one would come back from the next
/// sync with a computer that has it, and work done on it there would be lost.
/// So its notes, checks, tags and dependencies stay on it for a `reopen`.
///
/// The `cancel` is an ordinary one, so a merge reads it as such.
pub(super) fn revert_add(tx: &Transaction, task: &Task, add: &Change) -> Result<Value, ApiError> {
    require_unwanted(tx, task, add)?;
    tx.execute(
        "UPDATE tasks SET status='cancelled' WHERE id=?1",
        params![task.id],
    )?;
    insert_event(
        tx,
        Entity::Task,
        &task.id,
        "cancel",
        &json!({ "from": task.status.as_str(), "undoes": add.id }),
    )?;
    Ok(json!({ "status": Status::Cancelled.as_str() }))
}

/// A cancel loses nothing, so only what it would do to somebody else is in the
/// way: work on the task, a claim, a decision about it, a task that waits on it.
fn require_unwanted(tx: &Transaction, task: &Task, add: &Change) -> Result<(), ApiError> {
    let n = task.short_id;
    let refused = |why: String| Err(ApiError::conflict(format!("{why} Nothing was changed.")));
    if task.status == Status::Active {
        let owner = crate::engine::task::clock_owner(tx, &task.id)?;
        return refused(format!(
            "#{n} is running on {owner}'s clock, and a cancel would stop it."
        ));
    }
    if !task.status.is_open() {
        return refused(format!("#{n} is {} already.", task.status.as_str()));
    }
    if add.payload["status"] == Status::Triage.as_str() && task.status != Status::Triage {
        return refused(format!("#{n} was a proposal, and it was accepted since."));
    }
    if let Some(by) = live_claimer(tx, task)? {
        return refused(format!(
            "#{n} is claimed by {by}, who may be working on it."
        ));
    }
    let sql = "SELECT t.short_id FROM dependencies d JOIN tasks t ON t.id = d.task_id \
               WHERE d.depends_on_id = ?1 AND t.status NOT IN ('done', 'cancelled') \
               ORDER BY t.short_id LIMIT 1";
    let waits: Option<i64> = tx.query_row(sql, [&task.id], |r| r.get(0)).optional()?;
    match waits {
        None => Ok(()),
        Some(waits) => refused(format!(
            "#{waits} depends on #{n}, and a cancelled #{n} would no longer hold it back; \
             `tasqx undep {waits} {n}` first."
        )),
    }
}

fn live_claimer(tx: &Transaction, task: &Task) -> Result<Option<String>, ApiError> {
    let sql = "SELECT claimed_by, claim_expires FROM tasks \
               WHERE id = ?1 AND claimed_by IS NOT NULL AND claim_expires IS NOT NULL";
    let claim = tx.query_row(sql, [&task.id], |r| Ok((r.get(0)?, r.get::<_, String>(1)?)));
    let now = crate::clock::now();
    let live = |(_, until): &(String, String)| crate::engine::task::lease_is_live(until, now);
    Ok(claim.optional()?.filter(live).map(|(by, _)| by))
}
