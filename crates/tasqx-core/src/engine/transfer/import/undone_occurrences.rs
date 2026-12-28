//! The next occurrence that somebody's `undo` of `done` removed (D373).
//!
//! A task that is not in one of two stores is new to that one, for all that a
//! merge can see, so the other store sent the occurrence back. The log says that
//! it went: the `undo` has `removed_spawn`, and the `done` it reverted has the
//! instant at which the occurrence was made.

use super::as_made::is_as_made;
use super::*;
use crate::engine::undo::{delete_occurrence, UNLINKED};

/// An occurrence that nobody did anything with.
struct Untouched {
    id: String,
    short_id: i64,
    spawned_from: String,
    created: String,
}

/// Every occurrence of a task with an `undo` that nobody worked on, by its own
/// row and log: one event, its `add`, and none of what work leaves behind. What
/// points to it is in [`UNLINKED`]. The merge has brought both sides together by now, so this
/// sees the work of both.
const UNTOUCHED: &str = "SELECT id, short_id, spawned_from, created FROM tasks t \
    WHERE rev = 1 AND modified = created AND status IN ('backlog', 'pending') \
    AND completed IS NULL AND active_since IS NULL AND delivered_annotation_id IS NULL \
    AND tracked_seconds = 0 AND tracked_adjustment_seconds = 0 \
    AND claimed_by IS NULL AND claim_expires IS NULL \
    AND spawned_from IN (SELECT entity_id FROM events WHERE op = 'undo') \
    AND id NOT IN (SELECT spawned_from FROM tasks WHERE spawned_from IS NOT NULL) \
    AND (SELECT group_concat(op) FROM events e WHERE e.entity = 'task' \
         AND e.entity_id = t.id AND e.op NOT IN ('briefed', 'import')) = 'add' \
    AND NOT EXISTS (SELECT 1 FROM token_usage WHERE task_id = t.id) \
    AND NOT EXISTS (SELECT 1 FROM task_git_refs WHERE task_id = t.id)";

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
        // One log per task, however many occurrences came from it.
        let mut undone: HashMap<String, (Vec<_>, HashSet<Timestamp>)> = HashMap::new();
        for o in untouched(tx)? {
            if !undone.contains_key(&o.spawned_from) {
                let log = Engine::stored_task_events(tx, &o.spawned_from, &HashSet::new())?;
                let instants = undone_completions(&log);
                undone.insert(o.spawned_from.clone(), (log, instants));
            }
            let (log, instants) = &undone[&o.spawned_from];
            let made = parse_ts(&o.created).filter(|made| instants.contains(made));
            let Some(made) = made else { continue };
            if self.was_higher(&o.id)
                || !is_as_made(tx, &o.id, &o.spawned_from, &moved_since(log, made))?
                || is_counted_on(tx, &o)?
            {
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

    /// Whether the document had the task at a higher `_rev` than the 1 it has
    /// here: the merge keeps this store's when nothing else differs.
    fn was_higher(&self, id: &str) -> bool {
        let mut merged = self.merged.iter();
        merged.any(|m| m.id == id && m.rev_target > 2)
    }
}

fn untouched(tx: &rusqlite::Transaction) -> Result<Vec<Untouched>, ApiError> {
    let mut stmt = tx.prepare(&format!("{UNTOUCHED} AND {UNLINKED}"))?;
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

/// The instants at which `task` was completed and an `undo` took that back, with
/// the occurrence it made.
fn undone_completions(log: &[field_merge::LoggedEvent]) -> HashSet<Timestamp> {
    let undone: HashSet<&str> = log
        .iter()
        .filter(|e| e.op == "undo" && !e.payload["restored"]["removed_spawn"].is_null())
        .filter_map(|e| e.payload["reverted"].as_str())
        .collect();
    let completed =
        |e: &field_merge::LoggedEvent| e.payload["completed"].as_str().and_then(parse_ts);
    let (gone, stands): (Vec<_>, Vec<_>) = log
        .iter()
        .filter(|e| e.op == "done")
        .partition(|e| undone.contains(e.id.as_str()));
    let stands: HashSet<Timestamp> = stands.into_iter().filter_map(completed).collect();
    let gone = gone.into_iter().filter_map(completed);
    gone.filter(|at| !stands.contains(at)).collect()
}

/// What an `undo` after `made` put back on the task, by column, with `tags` and
/// `note`. `done` copied it as it was before that `undo`.
fn moved_since(log: &[field_merge::LoggedEvent], made: Timestamp) -> HashSet<&str> {
    let later = |e: &&field_merge::LoggedEvent| parse_ts(&e.ts).is_some_and(|at| at > made);
    let mut moved = HashSet::new();
    for e in log.iter().filter(|e| e.op == "undo").filter(later) {
        match e.payload["reverted_op"].as_str().unwrap_or("") {
            "modify" => {
                let fields = e.payload["restored"]["fields"].as_object();
                moved.extend(
                    fields
                        .into_iter()
                        .flat_map(|f| f.keys())
                        .map(String::as_str),
                );
            }
            "tag.add" | "tag.remove" => {
                moved.insert("tags");
            }
            "annotation.add" | "annotation.update" | "annotation.move" => {
                moved.insert("note");
            }
            _ => {}
        }
    }
    moved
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
