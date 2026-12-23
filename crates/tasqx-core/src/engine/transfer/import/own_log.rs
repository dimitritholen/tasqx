//! What an import says about itself in the log.

use super::*;

/// Where a log stood: how many events it held, and the last one.
pub(super) struct LogMark {
    events: i64,
    last: Option<String>,
}

impl LogMark {
    pub(super) fn of(tx: &rusqlite::Transaction) -> Result<LogMark, ApiError> {
        let events = tx.query_row("SELECT COUNT(*) FROM events", [], |r| r.get(0))?;
        let last = "SELECT id FROM events ORDER BY rowid DESC LIMIT 1";
        let last = tx.query_row(last, [], |r| r.get(0)).optional()?;
        Ok(LogMark { events, last })
    }
}

/// What one import did to the log (D366): everything between `before` and
/// `after` is its own, because it holds the write lock from one to the other.
pub(super) struct OwnLog {
    pub(super) before: Option<String>,
    pub(super) after: Option<String>,
    /// #1116: the import's own record of itself, which `store.export` never
    /// carries: an `import` per row, a `memory.add` per doc, whatever a fold
    /// logged. So a restore's log is the document's `events` plus exactly this
    /// many.
    pub(super) logged: i64,
}

impl OwnLog {
    pub(super) fn since(
        before: LogMark,
        tx: &rusqlite::Transaction,
        imported: i64,
    ) -> Result<OwnLog, ApiError> {
        let after = LogMark::of(tx)?;
        Ok(OwnLog {
            before: before.last,
            after: after.last,
            logged: after.events - before.events - imported,
        })
    }
}

impl ImportState {
    /// An `import` for each task of the document. A merge names only those it
    /// changed or brought history for (D366): a sync merges the whole store
    /// each time, and one row per task per sync is a log that never stops
    /// growing, and a push to every open screen for nothing.
    pub(super) fn log_tasks(
        &self,
        tx: &rusqlite::Transaction,
        tasks: &[(String, i64)],
    ) -> Result<(), ApiError> {
        let held: HashSet<&str> = self
            .merged
            .iter()
            .filter(|m| !m.changed)
            .map(|m| m.id.as_str())
            .collect();
        for (id, short_id) in tasks {
            if held.contains(id.as_str()) && !self.has_fresh_events(id) {
                continue;
            }
            let payload = json!({ "short_id": short_id });
            insert_event(tx, Entity::Task, id, "import", &payload)?;
        }
        Ok(())
    }

    /// Whether the document brought an event of this task.
    fn has_fresh_events(&self, id: &str) -> bool {
        let events = self.payload_task_events.get(id);
        let mut events = events.into_iter().flatten();
        events.any(|e| self.fresh_events.contains(&e.id))
    }
}
