//! What an import says about itself in the log.

use super::*;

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
