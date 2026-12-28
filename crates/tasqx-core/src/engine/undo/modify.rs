//! The values a `task.modify` replaced.

use super::clock::require_no_other_active;
use super::*;

/// The task columns a `modify` event's `before` may name.
const MODIFY_BEFORE_COLUMNS: [&str; 14] = [
    "title",
    "priority",
    "project",
    "due",
    "scheduled",
    "wait",
    "estimate",
    "recurrence",
    "remind",
    "status",
    "budget_tokens",
    "active_since",
    "tracked_seconds",
    "tracked_adjustment_seconds",
];

/// Write back every value a `task.modify` replaced (D215), from the event's
/// `before` object. An event written before that was recorded refuses.
pub(super) fn revert_modify(
    tx: &Transaction,
    task: &Task,
    payload: &Value,
) -> Result<Value, ApiError> {
    let before = payload["before"].as_object().ok_or_else(|| {
        ApiError::conflict(format!(
            "this `modify` event was written before tasqx recorded the values it replaced, \
                 so the log has no `before` to restore for #{}. Nothing was changed; \
                 `tasqx show {}` then a second `modify` (with `--expected-rev`) is the way back.",
            task.short_id, task.short_id
        ))
    })?;
    if let Some(bad) = before
        .keys()
        .find(|k| !MODIFY_BEFORE_COLUMNS.contains(&k.as_str()))
    {
        return Err(ApiError::conflict(format!(
            "this `modify` event's `before` names `{bad}`, which undo does not restore. Nothing \
             was changed."
        )));
    }
    if let Some(status) = payload["before"]["status"].as_str() {
        if task.status != Status::Cancelled {
            return Err(ApiError::conflict(format!(
                "#{} is {} — this `modify` cancelled it and something has changed it since. \
                 Nothing was undone.",
                task.short_id,
                task.status.as_str()
            )));
        }
        if status == "active" {
            require_no_other_active(tx, task)?;
        }
    }
    if let Some(name) = payload["before"]["project"].as_str() {
        require_live_project(tx, name)?;
    }
    for (col, v) in before {
        let sql = format!("UPDATE tasks SET {col} = ?1 WHERE id = ?2");
        match v {
            Value::Null => tx.execute(&sql, params![Option::<String>::None, task.id])?,
            Value::String(s) => tx.execute(&sql, params![s, task.id])?,
            Value::Number(n) if n.is_i64() => tx.execute(&sql, params![n.as_i64(), task.id])?,
            other => {
                return Err(ApiError::conflict(format!(
                    "this `modify` event's `before.{col}` is {other}, which is not a value a \
                     column holds. Nothing was changed."
                )))
            }
        };
    }
    // Urgency reads priority, due and the creation instant; recompute it from
    // the restored row rather than trusting the stored figure.
    let (priority, due, created): (Option<String>, Option<String>, String) = tx.query_row(
        "SELECT priority, due, created FROM tasks WHERE id = ?1",
        params![task.id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    let urg = urgency::score_at(
        priority.as_deref().and_then(Priority::parse),
        due.as_deref(),
        &created,
        crate::clock::now(),
    );
    tx.execute(
        "UPDATE tasks SET urgency=?1 WHERE id=?2",
        params![urg, task.id],
    )?;
    Ok(json!({ "fields": before }))
}

/// Log the undo of `modify tracked:` as the correction it is, so a merge counts
/// it: the undone event resets the count to the total it set, and nothing else
/// in the log takes that back (D389). `undoes` names the undone event.
pub(super) fn log_total_back(
    tx: &Transaction,
    task: &Task,
    payload: &Value,
    event_id: &str,
) -> Result<(), ApiError> {
    let Some(tracked) = payload.get("tracked") else {
        return Ok(());
    };
    let set = match tracked.as_str() {
        Some(text) => datetime::duration_secs(&datetime::parse_duration(text)?),
        None => tracked.is_null().then_some(0),
    };
    let (Some(set), Some(before)) = (set, payload["before"]["tracked_seconds"].as_i64()) else {
        return Err(ApiError::conflict(
            "this `modify` event does not say which tracked total it set and which one it \
             replaced, so undo cannot tell the difference. Nothing was changed.",
        ));
    };
    if before != set {
        insert_event(
            tx,
            Entity::Task,
            &task.id,
            "adjust_tracked",
            &json!({ "delta_seconds": before - set, "reason": "undo", "undoes": event_id }),
        )?;
    }
    Ok(())
}
