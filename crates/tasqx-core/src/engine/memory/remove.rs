//! `memory.remove`: delete one doc.

use super::doc_write::delete_doc;
use super::get::require_uuid_shape;
use super::*;

impl Engine {
    /// `memory.remove` — delete one doc by `id`. An id that matches nothing is
    /// `not_found`, not a silent no-op: "I deleted it" and "there was nothing
    /// there" are different answers to the caller.
    pub fn memory_remove(&self, p: &Value) -> Result<Value, ApiError> {
        let id = req_str(p, "id")?;
        require_uuid_shape(&id)?;
        let tx = self.begin_mutation()?;
        // D197: the event names the doc's `source` as well as its id, because
        // two stores that each imported one file hold it under two ids (D183)
        // and a merge carrying this removal finds the other copy by its
        // source; `project` scopes the event in a filtered export, the way
        // the doc itself was scoped (D171).
        let held: Option<(Option<String>, Option<String>)> = tx
            .query_row(
                "SELECT source, project FROM docs WHERE id = ?1",
                params![id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((source, project)) = held else {
            return Err(ApiError::not_found(
                format!("no memory doc with id {id}"),
                None,
            ));
        };
        delete_doc(&tx, &id)?;
        insert_event(
            &tx,
            Entity::Doc,
            &id,
            "memory.remove",
            &json!({ "id": id, "source": source, "project": project }),
        )?;
        tx.commit()?;
        Ok(json!({ "id": id, "removed": true }))
    }
}
