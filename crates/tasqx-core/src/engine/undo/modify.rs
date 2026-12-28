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
    require_unchanged(tx, task, payload)?;
    for (col, v) in before {
        let sql = format!("UPDATE tasks SET {col} = ?1 WHERE id = ?2");
        tx.execute(&sql, params![column(col, v)?, task.id])?;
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

/// A value of a `modify` event as its column holds it.
fn column(col: &str, v: &Value) -> Result<rusqlite::types::Value, ApiError> {
    match v {
        Value::Null => Ok(rusqlite::types::Value::Null),
        Value::String(s) => Ok(s.clone().into()),
        Value::Number(n) if n.is_i64() => Ok(n.as_i64().into()),
        other => Err(ApiError::conflict(format!(
            "this `modify` event says `{col}` was {other}, which is not a value a column \
             holds. Nothing was changed."
        ))),
    }
}

/// D391: a column that holds something else than this `modify` wrote, with no
/// later change in the log, was changed outside it.
fn require_unchanged(tx: &Transaction, task: &Task, payload: &Value) -> Result<(), ApiError> {
    for (col, wrote) in payload["after"].as_object().into_iter().flatten() {
        // A name from the log goes into SQL only when it is a known column.
        if !MODIFY_BEFORE_COLUMNS.contains(&col.as_str()) {
            continue;
        }
        let sql = format!("SELECT {col} IS ?1 FROM tasks WHERE id = ?2");
        let same: bool = tx.query_row(&sql, params![column(col, wrote)?, task.id], |r| r.get(0))?;
        if !same {
            return Err(ApiError::conflict(format!(
                "`{col}` of #{} is no longer what this `modify` wrote, and no later change in \
                 the log says why. Nothing was changed.",
                task.short_id
            )));
        }
    }
    Ok(())
}
