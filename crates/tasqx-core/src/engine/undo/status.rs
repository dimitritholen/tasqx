//! The status an accept or a cancel changed, and the claim a close ended.

use super::clock::require_no_other_active;
use super::*;

/// What a status the log names puts back: the status, and for a running task
/// the reopened interval (`interval_started`, the seconds `elapsed` it had
/// folded into the total). Shared by `done` and `cancel`.
pub(super) fn put_back_status(
    tx: &Transaction,
    task: &Task,
    from: &str,
    started: Option<&str>,
    elapsed: i64,
) -> Result<Value, ApiError> {
    // D238: a declined or cancelled proposal goes back to triage.
    let from = Status::parse(from).filter(|s| s.is_open()).ok_or_else(|| {
        ApiError::conflict(format!(
            "this event names `{from}` as the status to go back to, which is not an open \
                 one. Nothing was changed."
        ))
    })?;
    if from != Status::Active {
        tx.execute(
            "UPDATE tasks SET status=?1, completed=NULL, delivered_annotation_id=NULL \
             WHERE id=?2",
            params![from.as_str(), task.id],
        )?;
        return Ok(json!({ "status": from.as_str() }));
    }
    let started = started.ok_or_else(|| {
        ApiError::conflict(
            "this event closed a running task but does not say when its interval started, so \
             undo cannot reopen it. Nothing was changed; `tasqx start <ref>` opens a fresh one.",
        )
    })?;
    if task.tracked_seconds < elapsed {
        return Err(ApiError::conflict(format!(
            "#{} has {}s of tracked time but this event folded in {elapsed}s, so taking the \
             interval back would leave a negative total. Nothing was undone.",
            task.short_id, task.tracked_seconds
        )));
    }
    require_no_other_active(tx, task)?;
    tx.execute(
        "UPDATE tasks SET status='active', completed=NULL, delivered_annotation_id=NULL, \
         active_since=?1, tracked_seconds=?2 WHERE id=?3",
        params![started, task.tracked_seconds - elapsed, task.id],
    )?;
    Ok(json!({
        "status": "active",
        "tracked": iso_duration(elapsed),
        "interval_started": started,
    }))
}

/// Put an accepted proposal back in triage (D238). Refused once it has been
/// started or closed: those moves are their own events, undone first.
pub(super) fn revert_accept(tx: &Transaction, task: &Task) -> Result<Value, ApiError> {
    if !matches!(task.status, Status::Backlog | Status::Pending) {
        return Err(ApiError::conflict(format!(
            "#{} is {} — `undo` returns an accepted task to triage, and something has \
             changed it since. Nothing was undone.",
            task.short_id,
            task.status.as_str()
        )));
    }
    tx.execute(
        "UPDATE tasks SET status=?1 WHERE id=?2",
        params![Status::Triage.as_str(), task.id],
    )?;
    Ok(json!({ "status": Status::Triage.as_str() }))
}

/// Put back the status a `task.cancel` left (D215), reopening the interval it
/// folded in when the task was running.
pub(super) fn revert_cancel(
    tx: &Transaction,
    task: &Task,
    payload: &Value,
    event_ts: &str,
) -> Result<Value, ApiError> {
    if task.status != Status::Cancelled {
        return Err(ApiError::conflict(format!(
            "#{} is {} — `undo` reopens the task `cancel` closed, and something has changed it \
             since. Nothing was undone.",
            task.short_id,
            task.status.as_str()
        )));
    }
    let from = payload["from"].as_str().ok_or_else(|| {
        ApiError::conflict(
            "this `cancel` event does not say which status it left. Nothing was changed; \
             `tasqx reopen <ref>` brings the task back as pending.",
        )
    })?;
    let started = payload["interval_started"].as_str();
    // Events from before `interval` was recorded: the event's own instant, up
    // to a second off (see `revert_stop`).
    let elapsed = payload["interval"]
        .as_str()
        .and_then(duration_secs)
        .unwrap_or_else(|| parse_ts(event_ts).map_or(0, |t| seconds_between(started, t)));
    put_back_status(tx, task, from, started, elapsed)
}

/// D236: put back the claim a `done`/`cancel` recorded, when its lease is
/// still live at the undo; an expired one stays gone.
pub(super) fn restore_claim(
    tx: &Transaction,
    task_id: &str,
    payload: &Value,
) -> Result<(), ApiError> {
    let (Some(by), Some(until)) = (
        payload["claim"]["holder"].as_str(),
        payload["claim"]["expires"].as_str(),
    ) else {
        return Ok(());
    };
    if crate::engine::task::lease_is_live(until, crate::clock::now()) {
        tx.execute(
            "UPDATE tasks SET claimed_by = ?1, claim_expires = ?2 WHERE id = ?3",
            params![by, until, task_id],
        )?;
        // An event that writes the claim group, so a merge (D189) sees the
        // restore as the claim's latest word rather than the close before it.
        // Attributed to whoever undid it; the claim's own holder is in the
        // payload.
        insert_event(
            tx,
            Entity::Task,
            task_id,
            "renew",
            &json!({ "holder": by, "expires": until, "restored": true }),
        )?;
    }
    Ok(())
}
