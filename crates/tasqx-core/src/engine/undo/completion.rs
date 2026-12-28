//! A completion, with the next instance it spawned.

use super::status::put_back_status;
use super::*;

/// Reopen what a `task.done` closed (D215): the status it left, the interval it
/// folded in, the criteria it proved, and the next instance it spawned.
///
/// Refuses when the completion recorded a token measurement (evidence of spend
/// undo does not retract, rule 3) or when the spawned instance was touched.
pub(super) fn revert_done(
    tx: &Transaction,
    task: &Task,
    payload: &Value,
    spawn: Option<&str>,
) -> Result<Value, ApiError> {
    if task.status != Status::Done {
        return Err(ApiError::conflict(format!(
            "#{} is {} — `undo` reopens the task `done` completed, and something has changed it \
             since. Nothing was undone.",
            task.short_id,
            task.status.as_str()
        )));
    }
    if !payload["tokens"].is_null() {
        return Err(ApiError::conflict(format!(
            "this completion of #{} also recorded a token measurement, the only record of what the \
             turn cost, and undo does not retract one. Nothing was changed; `tasqx reopen <ref>` \
             reopens the task and `echo '{{\"tasqx\":\"1\",\"method\":\"token.remove\",\
             \"params\":{{\"measurement_id\":\"<measurement>\"}}}}' | tasqx api` retracts it.",
            task.short_id
        )));
    }
    let started = payload["interval_started"].as_str();
    let from = payload["from"].as_str().unwrap_or(if started.is_some() {
        "active"
    } else {
        "pending"
    });
    let completed = payload["completed"].as_str();
    let elapsed = completed
        .and_then(parse_ts)
        .map_or(0, |c| seconds_between(started, c));

    // The spawned instance goes first so a refusal leaves everything alone.
    let removed = spawn.map(|id| remove_untouched_spawn(tx, id)).transpose()?;
    let mut restored = put_back_status(tx, task, from, started, elapsed)?;

    if let Some(before) = payload["checks_before"].as_array() {
        for c in before {
            put_back_check(tx, c)?;
        }
        restored["checks"] = json!(before.len());
    }
    if let Some(short) = removed {
        restored["removed_spawn"] = json!(short);
    }
    Ok(restored)
}

/// The evidence that goes is kept for a redo (D394).
fn put_back_check(tx: &Transaction, before: &Value) -> Result<(), ApiError> {
    let (id, evidence) = (before["id"].as_str(), before["evidence"].as_str());
    tx.execute(
        "INSERT OR REPLACE INTO undone_notes(annotation_id, body) \
         SELECT id, evidence FROM checks WHERE id = ?1 AND evidence IS NOT ?2",
        params![id, evidence],
    )?;
    tx.execute(
        "UPDATE checks SET state=?1, evidence=?2, modified=?3 WHERE id=?4",
        params![before["state"].as_str(), evidence, now(), id],
    )?;
    Ok(())
}

/// Whether nothing points to task `t` or to a note on it, or from them: such a
/// row would be left without its other end when an occurrence is deleted. The
/// merge asks the same (D373).
const UNLINKED: &str =
    "NOT EXISTS (SELECT 1 FROM dependencies WHERE task_id = t.id OR depends_on_id = t.id) \
     AND NOT EXISTS (SELECT 1 FROM links WHERE from_type = 'task' AND from_id = t.id) \
     AND NOT EXISTS (SELECT 1 FROM links WHERE to_type = 'task' AND to_id = t.id) \
     AND NOT EXISTS (SELECT 1 FROM annotations n JOIN links l \
         ON l.from_type = 'annotation' AND l.from_id = n.id WHERE n.task_id = t.id) \
     AND NOT EXISTS (SELECT 1 FROM annotations n JOIN links l \
         ON l.to_type = 'annotation' AND l.to_id = n.id WHERE n.task_id = t.id)";

/// Delete the next instance a completion spawned, if nothing has touched it:
/// its own `add` and else only changes that were undone (D391), and nothing that
/// points to it. A change and its undo each raised the revision by one.
/// Returns its short_id; the counter is never lowered (D4).
fn remove_untouched_spawn(tx: &Transaction, id: &str) -> Result<i64, ApiError> {
    let (short, rev): (i64, i64) = tx.query_row(
        "SELECT short_id, rev FROM tasks WHERE id = ?1",
        params![id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let (events, undos, sent): (i64, i64, Option<String>) = tx.query_row(
        "SELECT COUNT(*) FILTER (WHERE json_extract(payload, '$.undoes') IS NULL), \
         COUNT(*) FILTER (WHERE op = 'undo'), \
         MAX(CASE WHEN op = 'start' THEN 'start' WHEN op LIKE 'annotation.%' THEN 'note' END) \
         FROM events WHERE entity_id = ?1 AND op <> 'briefed'",
        params![id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    let undone = 2 * undos;
    let sql = format!("SELECT {UNLINKED} FROM tasks t WHERE id = ?1");
    let unlinked: bool = tx.query_row(&sql, params![id], |r| r.get(0))?;
    if rev != 1 + undone || events != 1 + undone || !unlinked {
        return Err(ApiError::conflict(format!(
            "completing this task spawned #{short}, and #{short} has been touched since, so \
             removing it would lose work. Nothing was changed; `tasqx reopen <ref>` reopens the \
             completed task and leaves #{short} alone."
        )));
    }
    if let Some(sent) = sent {
        return Err(ApiError::conflict(format!(
            "completing this task spawned #{short}, and #{short} had a {sent} that was undone. \
             Another computer that has the {sent} drops it only while #{short} is here to say so. \
             Nothing was changed; `tasqx reopen <ref>` reopens the completed task and leaves \
             #{short} alone."
        )));
    }
    delete_occurrence(tx, id)?;
    Ok(short)
}

/// Delete an occurrence that nothing has touched, with what its completion
/// copied onto it. A merge that finds the undo of another store does the same
/// (D373).
pub(in crate::engine) fn delete_occurrence(tx: &Transaction, id: &str) -> Result<(), ApiError> {
    for table in ["annotations", "checks", "task_tags"] {
        tx.execute(
            &format!("DELETE FROM {table} WHERE task_id = ?1"),
            params![id],
        )?;
    }
    tx.execute("DELETE FROM tasks WHERE id = ?1", params![id])?;
    Ok(())
}
