//! The links that a merge removes: the ends that a removal names are first put on
//! the rows of this store.

use super::event_logs::union_log;
use super::event_rows::remap_ends;
use super::*;
use crate::engine::graph::node_exists;

impl ImportState {
    /// D197: delete the links whose removal is the latest word on them, over this
    /// store's link events and the payload's staged ones, and answer which those
    /// are. Every end is already on the row that the projects and docs passes
    /// kept, as a link is known by its ends: another store's removal names the
    /// project or the doc by the id that one has. The stored links go first, so
    /// the twin lookup never lands on a row about to go.
    pub(super) fn apply_link_removals(
        &self,
        tx: &rusqlite::Transaction,
    ) -> Result<merge_removals::Ledger, ApiError> {
        let staged = self
            .link_events
            .iter()
            .map(|(eid, entity_id, op, payload, ts, _)| {
                let mut payload = serde_json::from_str(payload).unwrap_or(Value::Null);
                remap_ends(&mut payload, &self.remap);
                let event = field_merge::LoggedEvent {
                    id: eid.clone(),
                    op: op.clone(),
                    payload,
                    ts: ts.clone(),
                };
                (entity_id.clone(), event)
            });
        let log = union_log(self.stored_link_events(tx)?, staged.collect());
        let ledger = merge_removals::link_ledger(&log);
        Engine::delete_removed_links(tx, &ledger)?;
        Ok(ledger)
    }

    /// The link events of this store. One that names an end by an id which this
    /// document's projects and docs show to be a row's here under another id is
    /// written again with that one: a merge from before D366 filed a project end
    /// as it came, and as such no removal finds its link, here or in a store that
    /// merges this one.
    fn stored_link_events(
        &self,
        tx: &rusqlite::Transaction,
    ) -> Result<Vec<(String, field_merge::LoggedEvent)>, ApiError> {
        let mut log = Engine::stored_entity_events(tx, Entity::Link)?;
        // An id that this store does have is no other row's.
        let mut elsewhere = HashMap::new();
        for ((kind, theirs), ours) in &self.remap {
            if theirs != ours && !node_exists(tx, *kind, theirs)? {
                elsewhere.insert((*kind, theirs.clone()), ours.clone());
            }
        }
        for (_, event) in &mut log {
            if remap_ends(&mut event.payload, &elsewhere) {
                tx.execute(
                    "UPDATE events SET payload = ?2 WHERE id = ?1",
                    params![event.id, event.payload.to_string()],
                )?;
            }
        }
        Ok(log)
    }
}
