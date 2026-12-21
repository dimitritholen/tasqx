//! The `tasks` row: the stored `_rev`, the guard on it, and the upsert.

use super::*;

pub(super) fn upsert_task_row(
    tx: &rusqlite::Transaction,
    id: &str,
    short_id: i64,
    rev_target: i64,
    tw: &TaskWrite,
) -> Result<(), ApiError> {
    let TaskWrite {
        w,
        tracked: w_tracked,
        adjustment: w_adjustment,
        created: w_created,
        modified: w_modified,
        urgency: w_urgency,
        ..
    } = tw;
    tx.execute(
        "INSERT INTO tasks (id, short_id, title, status, priority, project, due, \
     scheduled, wait, estimate, recurrence, urgency, active_since, tracked_seconds, \
     rev, created, modified, completed, remind, budget_tokens, \
     delivered_annotation_id, tracked_adjustment_seconds, spawned_from, \
     claimed_by, claim_expires) \
     VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12, \
     CASE WHEN ?4 = 'active' THEN COALESCE(?18,?19) ELSE NULL END, \
     COALESCE(?20,0),?13,?14,?15,?16,?17,?21,?22,COALESCE(?23,0),?24,?25,?26) \
     ON CONFLICT(id) DO UPDATE SET \
     title=?3, status=?4, priority=?5, project=?6, due=?7, \
     scheduled=?8, wait=?9, estimate=?10, recurrence=?11, urgency=?12, \
     active_since = CASE WHEN ?4 = 'active' \
     THEN COALESCE(?18, active_since, ?19) ELSE NULL END, \
     tracked_seconds = COALESCE(?20, tracked_seconds), \
     rev=?13, created=?14, modified=?15, completed=?16, remind=?17, \
     budget_tokens=?21, delivered_annotation_id=?22, \
     tracked_adjustment_seconds = COALESCE(?23, \
     CASE WHEN ?20 IS NULL THEN tracked_adjustment_seconds ELSE 0 END), \
     spawned_from=?24, claimed_by=?25, claim_expires=?26",
        params![
            id,
            short_id,
            w.text("title"),
            w.text("status"),
            w.text("priority"),
            w.text("project"),
            w.text("due"),
            w.text("scheduled"),
            w.text("wait"),
            w.text("estimate"),
            w.text("recurrence"),
            w_urgency,
            rev_target,
            w_created,
            w_modified,
            w.text("completed"),
            w.text("remind"),
            w.text("active_since"),
            now(),
            w_tracked,
            w.int("budget_tokens"),
            w.text("delivered_annotation_id"),
            w_adjustment,
            w.text("spawned_from"),
            w.text("claimed_by"),
            w.text("claim_expires")
        ],
    )?;
    Ok(())
}

/// The `_rev` and `modified` of the task row already stored under `id`.
pub(super) fn stored_rev_and_modified(
    tx: &rusqlite::Transaction,
    id: &str,
) -> Result<Option<(i64, String)>, ApiError> {
    Ok(tx
        .query_row(
            "SELECT rev, modified FROM tasks WHERE id = ?1",
            params![id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?)
}

/// Refuse a replacing import of a task whose payload `_rev` is older than
/// the stored one: it would discard every child row added since.
pub(super) fn refuse_older_payload(id: &str, rev: i64, stored: i64) -> Result<(), ApiError> {
    if stored > rev {
        return Err(ApiError::conflict(format!(
            "store.import: task {id} carries _rev {rev}, but the store already holds \
             it at _rev {stored} — this payload is older than what is already here, \
             and importing it would discard every annotation, tag and dependency \
             edge added since (run `tasqx export` first for a merge target, or drop \
             this task from the payload)"
        )));
    }
    Ok(())
}
