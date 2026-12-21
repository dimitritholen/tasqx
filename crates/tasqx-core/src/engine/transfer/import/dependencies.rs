//! Dependency edges, wired once every task is in the store.

use super::*;

impl ImportState {
    pub(super) fn wire_edges(&mut self, tx: &rusqlite::Transaction) -> Result<(), ApiError> {
        for (id, deps) in &self.edges {
            for d in deps {
                let d = d.as_str();
                let exists: bool = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM tasks WHERE id = ?1)",
                    params![d],
                    |r| r.get(0),
                )?;
                if !exists {
                    return Err(ApiError::bad_request(format!(
                        "store.import: task {id} depends on {d}, which is neither in the \
                         payload nor in the store (export the dependency too, or drop the edge)"
                    )));
                }
                // Import is not a back door around the graph invariants that
                // `dependency.add` enforces. Without these two guards a payload
                // could mint a task blocked by itself, or a mutual cycle that
                // silently empties the working set — states the API itself calls
                // a conflict, and which re-export verbatim so the corruption
                // outlives the store that created it. The FOREIGN KEY above
                // constrains existence, not acyclicity.
                if d == id {
                    return Err(ApiError::conflict(format!(
                        "store.import: task {id} depends on itself — a task cannot depend on itself"
                    )));
                }
                // Same DFS `dependency.add` uses, on the transaction's own
                // write-locked snapshot: if the target already reaches the
                // dependent, this edge closes a cycle.
                if reaches(tx, d, id)? {
                    return Err(ApiError::conflict(format!(
                        "store.import: dependency would create a cycle: \
                         {d} already depends on {id}"
                    )));
                }
                let inserted = tx.execute(
                    "INSERT OR IGNORE INTO dependencies (task_id, depends_on_id) VALUES (?1,?2)",
                    params![id, d],
                )?;
                // D185: an edge the destination did not have is the one change
                // a merge can make after the task loop already asked itself
                // whether anything changed.
                if inserted > 0 {
                    if let Some(e) = self.merged.iter_mut().find(|m| &m.id == id) {
                        e.changed = true;
                    }
                }
            }
        }
        // D185: the deferred half of the `rev` bump. A merge that moved a
        // scalar already wrote `max(stored, payload) + 1` in `upsert_task_row`;
        // one that moved none did not write to `tasks` at all, so the counter
        // moves here — and only when the union actually brought something in,
        // which is what keeps merging one document twice a no-op rather than
        // a walk up the counter.
        for m in &self.merged {
            if !m.written && m.changed {
                tx.execute(
                    "UPDATE tasks SET rev = ?2 WHERE id = ?1",
                    params![m.id, m.rev_target],
                )?;
            }
        }
        Ok(())
    }
}
