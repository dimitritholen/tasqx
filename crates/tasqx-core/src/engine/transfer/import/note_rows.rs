//! Quick-capture notes (D241).

use super::event_logs::{payload_entity_events, union_log};
use super::*;

impl ImportState {
    pub(super) fn import_notes(
        &mut self,
        tx: &rusqlite::Transaction,
        p: &Value,
    ) -> Result<(), ApiError> {
        // D241: notes, optional so a document written before them still
        // imports. On a merge, a removal in either log that is the latest word
        // on a note deletes it here and keeps it from being written back.
        let note_removals = if self.merge {
            let log = union_log(
                Engine::stored_entity_events(tx, Entity::Note)?,
                payload_entity_events(p, Entity::Note),
            );
            let ledger = merge_removals::note_ledger(&log);
            super::notes::delete_removed_notes(tx, &ledger)?;
            ledger
        } else {
            merge_removals::Ledger::default()
        };
        (self.notes_imported, self.notes_renumbered) = match opt_array(p, "notes")? {
            Some(rows) => super::notes::import_notes(tx, rows, self.merge, &note_removals)?,
            None => (0, Vec::new()),
        };
        Ok(())
    }
}
