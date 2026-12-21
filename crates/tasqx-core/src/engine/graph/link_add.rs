//! `link.add`.

use super::node_ref::{check_node_rev, required_node_ref};
use super::*;

impl Engine {
    /// `link.add` — record an explicit edge between two nodes (D160). Params:
    /// `from`, `to` (node references), `relation`, `metadata?`, `expected_rev?`.
    ///
    /// **A duplicate is idempotent and says so.** Re-adding the same
    /// `(from, to, relation)` hands back the link that is already there with
    /// `created: false`, never a second row and never an error — the answer
    /// `dependency.add`'s `inserted` gives one table over, and for the same
    /// reason: a caller re-running a command after losing its scrollback has to
    /// be able to tell "this is new" from "this was already true".
    ///
    /// **Cycles are permitted**, unlike a dependency edge. "A supersedes B" and
    /// "B references A" are both statements about knowledge; nothing schedules
    /// work off a link, so there is no scheduler for a cycle to hang.
    ///
    /// **A self-link is refused.** An edge from a node to itself carries no
    /// information and every traversal would have to special-case it.
    ///
    /// `expected_rev` is `task.modify`'s optimistic-concurrency guard, applied
    /// to the `from` endpoint when that endpoint HAS a rev — a task or a doc.
    /// An annotation and a project carry none, so the guard is ignored rather
    /// than refused: a client that sends `expected_rev` uniformly must not have
    /// to know which endpoint kinds have a counter.
    pub fn link_add(&self, p: &Value) -> Result<Value, ApiError> {
        let from = required_node_ref(p, "from")?;
        let to = required_node_ref(p, "to")?;
        let relation = req_str(p, "relation")?;
        if !LINK_RELATIONS.contains(&relation.as_str()) {
            return Err(ApiError::bad_request(format!(
                "relation must be one of {} (got {relation:?})",
                LINK_RELATIONS.join(", ")
            )));
        }
        // The caller's own JSON, stored verbatim and never interpreted. A
        // non-object is refused rather than wrapped: the column's type must not
        // depend on who wrote the row.
        let metadata = match p.get("metadata") {
            None | Some(Value::Null) => None,
            Some(v) if v.is_object() => Some(v.clone()),
            Some(other) => {
                return Err(ApiError::bad_request(format!(
                    "`metadata` must be an object, but {} was given ({other}) — send {{ … }} or \
                     omit it",
                    crate::params::type_of(other)
                )))
            }
        };
        let expected_rev = opt_i64(p, "expected_rev")?;

        let ts = now();
        let tx = self.begin_mutation()?;
        let from = self.parse_node_ref_on(&tx, from)?;
        let to = self.parse_node_ref_on(&tx, to)?;
        if from == to {
            return Err(ApiError::bad_request(format!(
                "a node cannot link to itself ({})",
                node_id(&from)
            )));
        }
        if let Some(expected) = expected_rev {
            check_node_rev(&tx, &from, expected)?;
        }

        // The existence check and the INSERT share the write lock, so a
        // concurrent `link.add` of the same edge serializes against us and this
        // can neither report `created: true` for a row somebody else wrote nor
        // trip the UNIQUE constraint.
        let existing: Option<Value> = tx
            .query_row(
                &format!(
                    "SELECT {LINK_COLS} FROM links \
                     WHERE from_type = ?1 AND from_id = ?2 AND to_type = ?3 AND to_id = ?4 \
                       AND relation = ?5"
                ),
                params![from.0.as_str(), from.1, to.0.as_str(), to.1, relation],
                link_row,
            )
            .optional()?;
        if let Some(mut link) = existing {
            tx.commit()?;
            link["created"] = json!(false);
            return Ok(link);
        }

        let id = insert_link(&tx, &from, &to, &relation, metadata.as_ref(), &ts)?;
        tx.commit()?;

        Ok(json!({
            "id": id,
            "from": node_id(&from),
            "to": node_id(&to),
            "relation": relation,
            "metadata": metadata.unwrap_or(Value::Null),
            // `created_at` and not `created`: this response already answers
            // "did this call create it?" as a boolean, and one object cannot
            // carry two keys of the same name meaning different things.
            "created_at": ts,
            "created": true,
        }))
    }
}
