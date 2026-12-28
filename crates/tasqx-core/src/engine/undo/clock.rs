//! The clock: reopening a stopped interval, taking a correction back.

use super::revert::event_field;
use super::*;

/// Reopen the interval a `task.stop` closed: back to `active`, with the seconds
/// that stop folded into `tracked_seconds` taken off again.
///
/// `tracked_seconds` returns to its pre-stop value to the second: that is the
/// number every report and every `--tracked` metric reads, and the payload
/// carries the very figure that was added. `active_since` is what
/// [`reopened_start`] says.
///
/// Refuses when the task is not `pending`. No later change in the log is in the
/// way (D391), so a task in any other state means the store was
/// changed underneath the log — by an external SQLite writer, a restore, a
/// half-migrated file — and reopening an interval on it would be inventing
/// tracked time on a row this event says nothing about.
pub(super) fn revert_stop(
    tx: &Transaction,
    task: &Task,
    payload: &Value,
    event_ts: &str,
) -> Result<Value, ApiError> {
    let (tracked, elapsed) = stopped_interval(payload)?;
    // A task that waits by now reads as backlog, and a timer runs there as well.
    if !matches!(task.status, Status::Pending | Status::Backlog) {
        return Err(ApiError::conflict(format!(
            "#{} is {} — `undo` reopens the interval `stop` closed, which is only meaningful on \
             the pending task that stop left behind, and something has changed it since. Nothing \
             was undone.",
            task.short_id,
            task.status.as_str()
        )));
    }
    if task.tracked_seconds < elapsed {
        return Err(ApiError::conflict(format!(
            "#{} has {}s of tracked time but this `stop` contributed {elapsed}s, so taking the \
             interval back would leave a negative total — the row has been edited outside the \
             log. Nothing was undone.",
            task.short_id, task.tracked_seconds
        )));
    }

    let started = reopened_start(payload, event_ts, elapsed)?;
    tx.execute(
        "UPDATE tasks SET status='active', active_since=?1, tracked_seconds=?2 WHERE id=?3",
        params![started, task.tracked_seconds - elapsed, task.id],
    )?;
    require_no_other_active(tx, task)?;
    Ok(json!({
        "status": "active",
        "tracked": tracked,
        "interval_started": started,
    }))
}

/// How long the interval was that a `stop` closed, as written and in seconds.
fn stopped_interval(payload: &Value) -> Result<(String, i64), ApiError> {
    let tracked = event_field(opt_str(payload, "tracked"))?.ok_or_else(|| {
        ApiError::conflict(
            "this `stop` event carries no `tracked` duration, so the log does not say how \
             much time the interval contributed and undo cannot take it back off the total. \
             Nothing was changed; `tasqx start <ref>` opens a fresh interval.",
        )
    })?;
    let elapsed = duration_secs(&tracked).ok_or_else(|| {
        ApiError::conflict(format!(
            "this `stop` event records `tracked` as {tracked:?}, which is not a duration this \
             build can read, so undo cannot say how many seconds to take back. Nothing was \
             changed."
        ))
    })?;
    Ok((tracked, elapsed))
}

/// When the interval a `stop` closed had started: the payload's own
/// `interval_started` (D189), so the clock is again the one its `start` opened.
///
/// An event from before that field says only how long the interval was. Its
/// start is then the event's second minus `elapsed`, up to a second off.
fn reopened_start(payload: &Value, event_ts: &str, elapsed: i64) -> Result<String, ApiError> {
    let named = payload["interval_started"].as_str();
    if let Some(started) = named.filter(|s| parse_ts(s).is_some()) {
        return Ok(started.to_string());
    }
    let computed = parse_ts(event_ts)
        .and_then(|t| Timestamp::from_second(t.as_second() - elapsed).ok())
        .ok_or_else(|| {
            ApiError::internal(format!(
                "cannot rebuild the interval start from event timestamp {event_ts:?} minus \
                 {elapsed}s"
            ))
        })?;
    Ok(computed.to_string())
}

/// Refuse to reopen an interval while another task is running (D6). Called when
/// the row has its `active_since` back, because that names the start whose holder
/// counts: the last start in the log may be another one that was undone.
pub(super) fn require_no_other_active(tx: &Transaction, task: &Task) -> Result<(), ApiError> {
    // D236 amends D6: single-active is per holder, so only another running
    // clock of the SAME holder stands in the way.
    let owner = crate::engine::task::clock_owner(tx, &task.id)?;
    let mut stmt =
        tx.prepare("SELECT id, short_id FROM tasks WHERE status = 'active' AND id != ?1")?;
    let rows = stmt.query_map(params![task.id], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
    })?;
    for row in rows {
        let (id, n) = row?;
        if crate::engine::task::clock_owner(tx, &id)? == owner {
            return Err(ApiError::conflict(format!(
                "#{n} is running on {owner}'s clock, and one holder runs one task at a time, \
                 so #{} cannot be put back to active. Nothing was \
                 changed; `tasqx stop {n}` first.",
                task.short_id
            )));
        }
    }
    Ok(())
}

/// Take back a `task.adjust_tracked`: subtract the payload's `delta_seconds`
/// from both the total and the net adjustment it was added to (D166).
///
/// Any status, as the adjustment itself allows. Refuses when the subtraction
/// would leave a negative total — the log has nothing later, so that
/// means the row was edited outside the log.
pub(super) fn revert_adjust_tracked(
    tx: &Transaction,
    task: &Task,
    payload: &Value,
) -> Result<Value, ApiError> {
    let delta = event_field(opt_i64(payload, "delta_seconds"))?.ok_or_else(|| {
        ApiError::conflict(
            "this `adjust_tracked` event carries no `delta_seconds`, so the log does not say \
             how much the correction moved the total. Nothing was changed; `tasqx adjust <ref> \
             <duration>` corrects it again.",
        )
    })?;
    let total = task.tracked_seconds.saturating_sub(delta);
    if total < 0 {
        return Err(ApiError::conflict(format!(
            "#{} has {}s of tracked time, and taking back this {delta}s adjustment would leave \
             a negative total — the row has been edited outside the log. Nothing was undone.",
            task.short_id, task.tracked_seconds
        )));
    }
    tx.execute(
        "UPDATE tasks SET tracked_seconds=?1, tracked_adjustment_seconds=?2 WHERE id=?3",
        params![
            total,
            task.tracked_adjustment_seconds.saturating_sub(delta),
            task.id
        ],
    )?;
    Ok(json!({
        "delta": signed_iso_duration(delta),
        "tracked": iso_duration(total),
    }))
}
