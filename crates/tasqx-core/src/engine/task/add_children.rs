//! What a new task is written with: its checks, its edges and its first note.

use super::*;

/// The checks and dependency edges a new task is added with (D213): the
/// same rows and events `check.add` and `dependency.add` write, so a store
/// replays them identically, and `rev` ends at one per event. Answers the
/// added checks as `task.add` reports them.
pub(super) fn add_children(
    tx: &Transaction,
    id: &str,
    ts: &str,
    checks: &[String],
    targets: &[Task],
) -> Result<Vec<Value>, ApiError> {
    let mut added_checks = Vec::with_capacity(checks.len());
    for (position, body) in checks.iter().enumerate() {
        let cid = crate::clock::uuid_v7().to_string();
        tx.execute(
            "INSERT INTO checks (id, task_id, body, state, evidence, position, created, modified) \
             VALUES (?1, ?2, ?3, 'open', NULL, ?4, ?5, ?5)",
            params![cid, id, body, position as i64, ts],
        )?;
        insert_event(
            tx,
            Entity::Task,
            id,
            "check.add",
            &json!({ "id": cid, "body": body }),
        )?;
        added_checks
            .push(json!({ "id": cid, "body": body, "state": "open", "position": position }));
    }
    for target in targets {
        tx.execute(
            "INSERT INTO dependencies (task_id, depends_on_id) VALUES (?1, ?2)",
            params![id, target.id],
        )?;
        insert_event(
            tx,
            Entity::Task,
            id,
            "dependency.add",
            &json!({ "depends_on": target.id }),
        )?;
    }
    let extra = (added_checks.len() + targets.len()) as i64;
    if extra > 0 {
        tx.execute(
            "UPDATE tasks SET rev = rev + ?1 WHERE id = ?2",
            params![extra, id],
        )?;
    }
    Ok(added_checks)
}

impl Engine {
    /// D291: the new task's first note, written after its checks and edges
    /// so its event comes last and its rev bump follows theirs.
    pub(super) fn first_note(
        &self,
        tx: &Transaction,
        short_id: i64,
        body: Option<&str>,
        ts: &str,
    ) -> Result<Option<Value>, ApiError> {
        let Some(body) = body else {
            return Ok(None);
        };
        let held = self.task_by_short_on(tx, short_id)?;
        let aid = crate::clock::uuid_v7().to_string();
        super::write_note(tx, &held, &aid, body, ts)?;
        Ok(Some(json!({ "id": aid, "body": body, "created": ts })))
    }
}
