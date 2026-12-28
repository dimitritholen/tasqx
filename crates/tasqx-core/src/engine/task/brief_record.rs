//! The record that a brief was read.

use super::*;

impl Engine {
    /// D227: note that `task_id` was read for, once. Best-effort: a brief is a
    /// read and must answer even when the store is busy or read-only, so the
    /// write never waits for the lock (task #18). A record it could not write
    /// is kept in `unrecorded_briefs` and written by the next one that gets
    /// through; until then the task counts as unbriefed. The event changes no
    /// task row (no `rev` bump), so it is allowed on the MCP read scope; undo
    /// steps over it.
    pub(super) fn record_brief(&self, task_id: &str) {
        let mut queued = self.unrecorded_briefs.borrow_mut();
        // With who read it: the next one that gets through can be another.
        queued
            .entry(task_id.to_string())
            .or_insert_with(storage::current_actor);
        let written = self.write_without_waiting(|conn| -> Result<(), ApiError> {
            let tx = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
            for (id, reader) in queued.iter() {
                storage::as_actor(reader.clone(), || write_brief(&tx, id))?;
            }
            Ok(tx.commit()?)
        });
        match written {
            Ok(Some(())) => queued.clear(),
            Ok(None) => {}
            // D269 maps a held lock to a retryable conflict: the case the
            // queue is for. Anything else stays queued too, but fails this
            // crate's tests, so a broken statement cannot hide behind
            // best-effort.
            Err(e) => {
                if cfg!(test) && !e.is_retryable() {
                    panic!("recording a brief hit an unexpected error: {e}");
                }
            }
        }
    }

    /// How many brief records are waiting for a write lock (task #18).
    #[cfg(test)]
    pub(super) fn unrecorded_briefs(&self) -> usize {
        self.unrecorded_briefs.borrow().len()
    }
}

/// Write one queued record, unless the task has one or was purged since.
fn write_brief(tx: &Transaction, id: &str) -> Result<(), ApiError> {
    let due: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM tasks WHERE id = ?1) \
         AND NOT EXISTS(SELECT 1 FROM events \
         WHERE entity = 'task' AND entity_id = ?1 AND op = 'briefed')",
        params![id],
        |r| r.get(0),
    )?;
    if due {
        insert_event(tx, Entity::Task, id, "briefed", &json!({}))?;
    }
    Ok(())
}
