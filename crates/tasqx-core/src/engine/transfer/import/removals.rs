//! Applying the removals a merge finds in either log (D197).

use super::*;

impl Engine {
    /// D197: delete every stored doc whose removal is the latest word on it
    /// in `ledger`, through `memory.remove`'s own write, and answer the nodes
    /// that went.
    pub(super) fn delete_removed_docs(
        tx: &rusqlite::Transaction,
        ledger: &merge_removals::Ledger,
    ) -> Result<Vec<(NodeType, String)>, ApiError> {
        let mut candidates: HashSet<(String, Option<String>)> = HashSet::new();
        for key in ledger.removed_under("doc:") {
            let row = tx
                .query_row(
                    "SELECT id, source FROM docs WHERE id = ?1",
                    params![key],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            candidates.extend(row);
        }
        // D340: a source removed in one spelling removes the doc under any.
        for key in ledger.removed_under("source:") {
            let rows = super::memory::docs_under_source(tx, "id, source", key, |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?;
            candidates.extend(rows);
        }
        let mut gone = Vec::new();
        for (id, source) in candidates {
            let keys = merge_removals::doc_keys(&id, source.as_deref());
            if ledger.removal(&keys).is_some() && super::memory::delete_doc(tx, &id)? {
                gone.push((NodeType::Memory, id));
            }
        }
        Ok(gone)
    }

    /// D197: delete every stored link whose removal is the latest word on it
    /// in `ledger`, found by its id or by its edge.
    pub(super) fn delete_removed_links(
        tx: &rusqlite::Transaction,
        ledger: &merge_removals::Ledger,
    ) -> Result<(), ApiError> {
        const EDGE: &str = "SELECT id, from_type || ':' || from_id, to_type || ':' || to_id, \
                            relation FROM links";
        let row = |r: &rusqlite::Row| -> rusqlite::Result<(String, String, String, String)> {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        };
        let mut candidates = HashSet::new();
        for id in ledger.removed_under("link:") {
            candidates.extend(
                tx.query_row(&format!("{EDGE} WHERE id = ?1"), params![id], row)
                    .optional()?,
            );
        }
        for edge in ledger.removed_under("edge:") {
            let Some((from, to, relation)) = merge_removals::split_edge(edge) else {
                continue;
            };
            candidates.extend(
                tx.query_row(
                    &format!(
                        "{EDGE} WHERE from_type || ':' || from_id = ?1 \
                         AND to_type || ':' || to_id = ?2 AND relation = ?3"
                    ),
                    params![from, to, relation],
                    row,
                )
                .optional()?,
            );
        }
        for (id, from, to, relation) in candidates {
            let keys = merge_removals::link_keys(&id, &from, &to, &relation);
            if ledger.removal(&keys).is_some() {
                tx.execute("DELETE FROM links WHERE id = ?1", params![id])?;
            }
        }
        Ok(())
    }

    /// D197: apply to task `id`'s stored child rows every removal that is the
    /// latest word on its row in `ledger` — a tag, a check or a dependency
    /// edge is deleted, and an annotation takes D113's scrub, its tombstone
    /// stamped with the removal's own `ts`. Every removed annotation joins
    /// `gone`. Answers whether a row changed, which moves the task's `rev`.
    pub(super) fn apply_task_removals(
        tx: &rusqlite::Transaction,
        id: &str,
        ledger: &merge_removals::Ledger,
        gone: &mut HashSet<(NodeType, String)>,
    ) -> Result<bool, ApiError> {
        let mut changed = false;
        let stands = |key: String| ledger.removal(&[key]).is_some();
        for tag in ledger.removed_under("tag:") {
            if stands(merge_removals::tag_key(tag)) {
                changed |= tx.execute(
                    "DELETE FROM task_tags WHERE task_id = ?1 \
                     AND tag_id = (SELECT id FROM tags WHERE name = ?2)",
                    params![id, tag],
                )? > 0;
            }
        }
        for check in ledger.removed_under("check:") {
            if stands(merge_removals::check_key(check)) {
                changed |= tx.execute(
                    "DELETE FROM checks WHERE id = ?1 AND task_id = ?2",
                    params![check, id],
                )? > 0;
            }
        }
        for dep in ledger.removed_under("dependency:") {
            if stands(merge_removals::dependency_key(dep)) {
                changed |= tx.execute(
                    "DELETE FROM dependencies WHERE task_id = ?1 AND depends_on_id = ?2",
                    params![id, dep],
                )? > 0;
            }
        }
        for note in ledger.removed_under("annotation:") {
            let key = merge_removals::annotation_key(note);
            let Some(ts) = ledger.removal(&[key]) else {
                continue;
            };
            gone.insert((NodeType::Annotation, note.to_string()));
            changed |= match ledger.only_undone(note) {
                true => delete_undone_note(tx, id, note)?,
                false => scrub_removed_note(tx, id, note, ts)?,
            };
        }
        Ok(changed)
    }
}

/// D113's scrub of a note of task `id`. Answers whether the note was live.
fn scrub_removed_note(
    tx: &rusqlite::Transaction,
    id: &str,
    note: &str,
    ts: &str,
) -> Result<bool, ApiError> {
    let row: Option<(String, bool)> = tx
        .query_row(
            "SELECT task_id, removed IS NULL FROM annotations WHERE id = ?1",
            params![note],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    // An undo takes the row and leaves the text in the log, so a note without a
    // row is this task's when its log says that it was made here.
    let (here, live) = match row {
        Some((task, live)) => (task == id, live),
        None => (was_made_on(tx, id, note)?, false),
    };
    // A tombstone already here is scrubbed again all the same: the
    // events pass may just have written an older copy's `add` or
    // `update` carrying the text.
    if here {
        super::relationships::scrub_annotation(tx, note, ts)?;
    }
    Ok(here && live)
}

fn was_made_on(tx: &rusqlite::Transaction, id: &str, note: &str) -> Result<bool, ApiError> {
    let log = Engine::stored_task_events(tx, id, &HashSet::new())?;
    let made = |op: &str| matches!(op, "annotation.add" | "annotation.move");
    Ok(log.iter().any(|e| made(&e.op) && e.payload["id"] == note))
}

/// D389: take off task `id` a note whose `annotation.add` was undone, with the
/// links to it, as nothing else would clean those up. Answers whether it was here.
fn delete_undone_note(tx: &rusqlite::Transaction, id: &str, note: &str) -> Result<bool, ApiError> {
    let n = tx.execute(
        "DELETE FROM annotations WHERE id = ?1 AND task_id = ?2",
        params![note, id],
    )?;
    if n > 0 {
        tx.execute(
            "DELETE FROM links WHERE (from_type = ?1 AND from_id = ?2) \
                OR (to_type = ?1 AND to_id = ?2)",
            params![NodeType::Annotation.as_str(), note],
        )?;
    }
    Ok(n > 0)
}

/// D197: whether a link end names a node a removal took on this merge,
/// after the remap the docs and projects passes built.
pub(super) fn end_is_gone(
    reference: &str,
    remap: &HashMap<(NodeType, String), String>,
    gone: &HashSet<(NodeType, String)>,
) -> bool {
    let Some((ty, id)) = reference
        .split_once(':')
        .and_then(|(ty, id)| Some((NodeType::parse(ty)?, id.to_string())))
    else {
        return false;
    };
    let id = remap.get(&(ty, id.clone())).cloned().unwrap_or(id);
    gone.contains(&(ty, id))
}
