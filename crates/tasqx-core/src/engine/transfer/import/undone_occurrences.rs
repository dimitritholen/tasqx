//! The next occurrence that somebody's `undo` of `done` removed (D373).
//!
//! A task that is not in one of two stores is new to that one, for all that a
//! merge can see, so the other store sent the occurrence back. The log says that
//! it went: the `undo` has `removed_spawn`, and the `done` it reverted has the
//! instant at which the occurrence was made.

use super::*;
use crate::engine::undo::delete_occurrence;

/// An occurrence that nobody did anything with.
struct Untouched {
    id: String,
    short_id: i64,
    spawned_from: String,
    created: String,
}

/// Every occurrence of a task with an `undo`, as `done` left it: one event, its
/// own `add`, and nothing that points to it. The merge has brought both sides
/// together by now, so this sees the work of both.
const UNTOUCHED: &str = "SELECT id, short_id, spawned_from, created FROM tasks t \
    WHERE rev = 1 \
    AND spawned_from IN (SELECT entity_id FROM events WHERE op = 'undo') \
    AND (SELECT group_concat(op) FROM events e WHERE e.entity = 'task' \
         AND e.entity_id = t.id AND e.op NOT IN ('briefed', 'import')) = 'add' \
    AND NOT EXISTS (SELECT 1 FROM tasks WHERE spawned_from = t.id) \
    AND NOT EXISTS (SELECT 1 FROM dependencies WHERE task_id = t.id OR depends_on_id = t.id) \
    AND NOT EXISTS (SELECT 1 FROM links WHERE t.id IN (from_id, to_id) \
         OR from_id IN (SELECT id FROM annotations WHERE task_id = t.id) \
         OR to_id IN (SELECT id FROM annotations WHERE task_id = t.id))";

impl ImportState {
    /// The last of the tasks' passes: `written` are those of the document.
    pub(super) fn finish_tasks(
        &mut self,
        tx: &rusqlite::Transaction,
        mut written: Vec<(String, i64)>,
    ) -> Result<(), ApiError> {
        if self.merge {
            self.remove_undone_occurrences(tx, &mut written)?;
        }
        self.log_tasks(tx, &written)
    }

    /// Delete each occurrence whose completion was undone and that nobody worked
    /// on since, here or there. One that came in with the document and goes again
    /// was never here, so nothing tells of it.
    fn remove_undone_occurrences(
        &mut self,
        tx: &rusqlite::Transaction,
        written: &mut Vec<(String, i64)>,
    ) -> Result<(), ApiError> {
        for o in untouched(tx)? {
            if !was_undone(tx, &o)? || is_counted_on(tx, &o)? {
                continue;
            }
            delete_occurrence(tx, &o.id)?;
            let in_document = written.iter().any(|(id, _)| *id == o.id);
            let was_here = !in_document || self.merged.iter().any(|m| m.id == o.id);
            if in_document {
                self.imported -= 1;
            }
            written.retain(|(id, _)| *id != o.id);
            self.merged.retain(|m| m.id != o.id);
            self.renumbered.retain(|r| r["id"] != json!(o.id));
            if was_here {
                let payload = json!({ "removed_spawn": o.short_id });
                insert_event(tx, Entity::Task, &o.spawned_from, "import", &payload)?;
            }
        }
        Ok(())
    }
}

fn untouched(tx: &rusqlite::Transaction) -> Result<Vec<Untouched>, ApiError> {
    let mut stmt = tx.prepare(UNTOUCHED)?;
    let rows = stmt.query_map([], |r| {
        Ok(Untouched {
            id: r.get(0)?,
            short_id: r.get(1)?,
            spawned_from: r.get(2)?,
            created: r.get(3)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Whether an `undo` took back the completion that made `o`, and `o` with it.
fn was_undone(tx: &rusqlite::Transaction, o: &Untouched) -> Result<bool, ApiError> {
    let log = Engine::stored_task_events(tx, &o.spawned_from, &HashSet::new())?;
    let undone: HashSet<&str> = log
        .iter()
        .filter(|e| e.op == "undo" && !e.payload["restored"]["removed_spawn"].is_null())
        .filter_map(|e| e.payload["reverted"].as_str())
        .collect();
    let made = parse_ts(&o.created);
    let mut made_by = log
        .iter()
        .filter(|e| e.op == "done")
        .filter(|e| made.is_some() && e.payload["completed"].as_str().and_then(parse_ts) == made)
        .peekable();
    Ok(made_by.peek().is_some() && made_by.all(|e| undone.contains(e.id.as_str())))
}

/// Whether `o` can be what comes after a later completion: `done` makes no second
/// occurrence for a day that has one (D191).
fn is_counted_on(tx: &rusqlite::Transaction, o: &Untouched) -> Result<bool, ApiError> {
    let counted_on = tx
        .query_row(
            "SELECT status = 'done' AND NOT EXISTS (SELECT 1 FROM tasks o \
             WHERE o.spawned_from = r.id AND o.id <> ?2 AND o.created = r.completed) \
             FROM tasks r WHERE id = ?1",
            params![o.spawned_from, o.id],
            |r| r.get(0),
        )
        .optional()?;
    Ok(counted_on.unwrap_or(true))
}
