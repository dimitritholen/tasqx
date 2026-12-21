//! Closing a proposal: a decline, or a duplicate merged into the task it
//! repeats (D238).

use super::claim_state::ClosedClaim;
use super::*;

/// What a proposal is closed with.
pub(super) struct Closing<'a> {
    /// Decline only: kept as a note.
    pub(super) reason: Option<&'a str>,
    /// Duplicate only: the task the proposal repeats.
    pub(super) original: Option<&'a Task>,
    pub(super) claim: &'a ClosedClaim,
}

/// Cancel the proposal and, for a duplicate, merge it into its original.
/// Answers how many notes moved and which tasks the close released.
pub(super) fn close_proposal(
    tx: &Transaction,
    task: &Task,
    closing: &Closing<'_>,
    ts: &str,
) -> Result<(usize, Vec<i64>), ApiError> {
    let rev = cancel_proposal(tx, task, closing, ts)?;
    let moved = match closing.original {
        Some(o) => merge_into_original(tx, task, o, rev, ts)?,
        None => 0,
    };
    // A proposal can block other work; closing it releases them (D11).
    let unblocked = Engine::compute_unblocked(tx, &task.id)?;
    Ok((moved, unblocked))
}

/// The reason note, then the `cancel` event. Answers the task's new rev.
fn cancel_proposal(
    tx: &Transaction,
    task: &Task,
    closing: &Closing<'_>,
    ts: &str,
) -> Result<i64, ApiError> {
    let mut rev = task.rev;
    if let Some(body) = closing.reason {
        let note = crate::clock::uuid_v7().to_string();
        tx.execute(
            "INSERT INTO annotations (id, task_id, body, created) VALUES (?1, ?2, ?3, ?4)",
            params![note, task.id, body, ts],
        )?;
        insert_event(
            tx,
            Entity::Task,
            &task.id,
            "annotation.add",
            &json!({ "id": note, "body": body }),
        )?;
        rev += 1;
    }
    rev += 1;
    tx.execute(
        "UPDATE tasks SET status='cancelled', rev=?1, modified=?2 WHERE id=?3",
        params![rev, ts, task.id],
    )?;
    let payload = cancel_payload(closing);
    insert_event(tx, Entity::Task, &task.id, "cancel", &payload)?;
    Ok(rev)
}

fn cancel_payload(closing: &Closing<'_>) -> Value {
    let mut payload = json!({ "from": Status::Triage.as_str() });
    if let Some(o) = closing.original {
        payload["duplicate_of"] = json!(o.id);
    }
    // D236: the claim this ends, so `undo` of a decline puts it back.
    if let Some((by, until)) = &closing.claim.stored {
        payload["claim"] = json!({ "holder": by, "expires": until });
    }
    if let Some(by) = &closing.claim.forced {
        payload["claim_forced"] = json!(by);
    }
    payload
}

/// Move the notes and the dependents of `task` (at `rev`) onto `o`, and link
/// the two. Answers how many notes moved.
fn merge_into_original(
    tx: &Transaction,
    task: &Task,
    o: &Task,
    rev: i64,
    ts: &str,
) -> Result<usize, ApiError> {
    let moved = move_notes(tx, task, o)?;
    if moved > 0 {
        tx.execute(
            "UPDATE tasks SET rev = rev + ?1, modified = ?2 WHERE id = ?3",
            params![moved as i64, ts, o.id],
        )?;
        let rev = rev + moved as i64;
        tx.execute("UPDATE tasks SET rev=?1 WHERE id=?2", params![rev, task.id])?;
    }
    repoint_dependents(tx, task, o, ts)?;
    super::graph::link_tasks(tx, &task.id, &o.id, "duplicates", ts)?;
    // The newest event, always — even when the link was already there
    // — so `undo` refuses the duplicate whole instead of taking back
    // only its cancel.
    insert_event(
        tx,
        Entity::Task,
        &task.id,
        "duplicate",
        &json!({ "of": o.id, "moved": moved }),
    )?;
    Ok(moved)
}

/// Each live note of `task` moves to `o` with an `annotation.move` (D211).
fn move_notes(tx: &Transaction, task: &Task, o: &Task) -> Result<usize, ApiError> {
    let notes: Vec<String> = {
        let mut stmt = tx.prepare(
            "SELECT id FROM annotations WHERE task_id = ?1 AND removed IS NULL ORDER BY id",
        )?;
        let rows = stmt.query_map(params![task.id], |r| r.get::<_, String>(0))?;
        rows.collect::<Result<_, _>>()?
    };
    for note in &notes {
        tx.execute(
            "UPDATE annotations SET task_id = ?1 WHERE id = ?2",
            params![o.id, note],
        )?;
        insert_event(
            tx,
            Entity::Task,
            &o.id,
            "annotation.move",
            &json!({ "id": note, "from": task.id, "to": o.id }),
        )?;
    }
    Ok(notes.len())
}

/// The work that waited on the proposal now waits on the task it
/// repeats: each `depends_on` edge is re-pointed at the original,
/// as a `dependency.remove` and `dependency.add` on the dependent,
/// unless the new edge would close a cycle (or point a task at
/// itself), in which case the edge is only dropped.
fn repoint_dependents(tx: &Transaction, task: &Task, o: &Task, ts: &str) -> Result<(), ApiError> {
    let dependents: Vec<(String, i64)> = {
        let mut stmt = tx.prepare(
            "SELECT t.id, t.rev FROM dependencies d JOIN tasks t ON t.id = d.task_id \
             WHERE d.depends_on_id = ?1 ORDER BY t.short_id",
        )?;
        let rows = stmt.query_map(params![task.id], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect::<Result<_, _>>()?
    };
    for (dep_id, dep_rev) in dependents {
        let bump = repoint_edge(tx, &dep_id, task, o)?;
        tx.execute(
            "UPDATE tasks SET rev = ?1, modified = ?2 WHERE id = ?3",
            params![dep_rev + bump, ts, dep_id],
        )?;
    }
    Ok(())
}

/// One dependent's edge, moved from `task` to `o`. Answers how many events it
/// wrote.
fn repoint_edge(tx: &Transaction, dep_id: &str, task: &Task, o: &Task) -> Result<i64, ApiError> {
    tx.execute(
        "DELETE FROM dependencies WHERE task_id = ?1 AND depends_on_id = ?2",
        params![dep_id, task.id],
    )?;
    insert_event(
        tx,
        Entity::Task,
        dep_id,
        "dependency.remove",
        &json!({ "depends_on": task.id }),
    )?;
    let mut bump = 1i64;
    if dep_id != o.id && !super::reaches(tx, &o.id, dep_id)? {
        tx.execute(
            "INSERT OR IGNORE INTO dependencies (task_id, depends_on_id) \
             VALUES (?1, ?2)",
            params![dep_id, o.id],
        )?;
        insert_event(
            tx,
            Entity::Task,
            dep_id,
            "dependency.add",
            &json!({ "depends_on": o.id }),
        )?;
        bump += 1;
    }
    Ok(bump)
}
