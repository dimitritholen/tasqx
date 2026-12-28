//! Taking back a `start`: its clock is off and counts nowhere (D392).

use super::change::Change;
use super::*;

/// Close the interval a `start` opened, at no time at all. A timer it had
/// stopped is a change of its own in the step, and `revert_stop` runs that one
/// again.
///
/// The `stop` is an ordinary one, so a merge reads the interval as closed.
pub(super) fn revert_start(
    tx: &Transaction,
    task: &Task,
    start: &Change,
) -> Result<Value, ApiError> {
    let began = start.payload["interval_started"].as_str();
    if task.status != Status::Active || began.is_none() || task.active_since.as_deref() != began {
        return Err(ApiError::conflict(format!(
            "#{} is not running on the clock that this `start` began, because something has \
             changed it since. Nothing was changed.",
            task.short_id
        )));
    }
    tx.execute(
        "UPDATE tasks SET status='pending', active_since=NULL WHERE id=?1",
        params![task.id],
    )?;
    insert_event(
        tx,
        Entity::Task,
        &task.id,
        "stop",
        &json!({
            "reason": "undo",
            "tracked": iso_duration(0),
            "interval_started": began,
            "undoes": start.id,
        }),
    )?;
    let (wait, scheduled) = (task.wait.as_deref(), task.scheduled.as_deref());
    let now = crate::clock::now();
    let status = crate::types::effective_status(Status::Pending, wait, scheduled, now);
    Ok(json!({ "status": status.as_str() }))
}

/// Refuse a `start` that also wrote a claim. Another agent may have read that
/// claim and stepped around the task, so none is put back (D392).
pub(super) fn require_no_claim_changed(
    tx: &Transaction,
    changes: &[Change],
    step: i64,
) -> Result<(), ApiError> {
    let wrote = |ops: &[&str]| changes.iter().find(|c| ops.contains(&c.op.as_str()));
    // The newest is first, so of two claim events this is how the claim stands.
    let claim = wrote(&["claim", "renew", "takeover", "release"]);
    let (Some(_), Some(claim)) = (wrote(&["start"]), claim) else {
        return Ok(());
    };
    let how = match claim.op.as_str() {
        "release" => "`tasqx stop <ref>` and `tasqx claim <ref> --holder <holder>` do it",
        _ => {
            "`tasqx stop <ref> --holder <holder>` and `tasqx release <ref> --holder <holder>` do it"
        }
    };
    let fill = |text| way_back::fill(tx, &claim.entity_id, &claim.payload, text);
    let (on, how) = (fill("#<ref>"), fill(how));
    let (op, holder) = (&claim.op, claim.payload["holder"].as_str().unwrap_or(""));
    Err(ApiError::conflict(format!(
        "the `start` in step {step} also changed the claim of {holder} on {on} (`{op}`), and \
         `undo` changes no claim. Nothing was changed; {how}."
    )))
}
