//! A task's annotations.

use super::super::ids::child_owner;
use super::*;

impl Engine {
    /// Replace one task's annotations from its import object — the
    /// annotations half of `store_import`'s per-task child-table work,
    /// self-contained: it reads `tv` (the task document), never the request
    /// params, which is what keeps it invisible to dispatch's key-scan on
    /// purpose.
    ///
    /// `merge` (D185) keeps every row this store already holds and upserts the
    /// payload's beside them, keyed on each annotation's own id, so a note
    /// written on either machine since the export survives. Without it the
    /// payload's task object stays authoritative about its own child rows
    /// (D138) and they are replaced wholesale.
    ///
    /// `take_payload` decides a note both stores hold under ONE id (task
    /// #802). An annotation carries only `created` — there is no per-row stamp
    /// to compare, the way a check has its own `modified` — so it follows the
    /// task-level winner: the stored body stands when the store's `modified`
    /// is the later one, and an older replica cannot overwrite an edit written
    /// since. An id this task does not hold is inserted either way.
    ///
    /// `removed` (D197) answers whether a merge's union log removed a row by
    /// key; such a note is never written back, so a tombstone on this side
    /// does not get its text again from an older copy.
    pub(super) fn import_annotations(
        tx: &rusqlite::Transaction,
        id: &str,
        tv: &Value,
        merge: bool,
        take_payload: bool,
        removed: &dyn Fn(String) -> bool,
    ) -> Result<(), ApiError> {
        if !merge {
            tx.execute("DELETE FROM annotations WHERE task_id = ?1", params![id])?;
        }
        if let Some(anns) = import_field("task", id, "annotations", opt_array(tv, "annotations"))? {
            for a in anns {
                // `Value::get` answers None on a non-object, so every field
                // fell back to its default: `annotations:[42]` MINTED a
                // blank annotation with a fresh uuid, and `{"text":"hi"}`
                // stored an empty body. Fabricating a row is worse than
                // dropping one — the caller's note is gone and something
                // stands in its place.
                import_keys(
                    &format!("task {id}, "),
                    "annotations[]",
                    a,
                    IMPORT_ANNOTATION_KEYS,
                )?;
                let aid = import_field("task", id, "annotations[].id", opt_str_nonempty(a, "id"))?
                    .unwrap_or_else(|| crate::clock::uuid_v7().to_string());
                let body = import_field("task", id, "annotations[].body", req_str(a, "body"))?;
                let acreated = import_field(
                    "task",
                    id,
                    "annotations[].created",
                    opt_str_nonempty(a, "created"),
                )?
                .unwrap_or_else(now);
                let holder = child_owner(
                    tx,
                    "annotations",
                    "annotations[].id",
                    "annotation",
                    id,
                    &aid,
                )?;
                // D185 (task #802): the task-level winner decides a note both
                // stores hold, because an annotation has no stamp of its own.
                // Keeping the stored row is the whole of it — the store won,
                // so its body stands and nothing is written.
                if merge && !take_payload && holder.is_some() {
                    continue;
                }
                if removed(merge_removals::annotation_key(&aid)) {
                    continue;
                }
                // ON CONFLICT DO UPDATE, never INSERT OR REPLACE: REPLACE
                // deletes the old row WITHOUT firing the delete trigger
                // (recursive_triggers is off), so a payload that rewrote an
                // annotation's body left a dangling entry in annotations_fts
                // — and once the freed rowid was reused, memory.search
                // answered the OLD text with an UNRELATED annotation. The
                // UPDATE path keeps the rowid and fires annotations_fts_au,
                // which does the delete+insert pair the index needs (D41
                // review finding).
                tx.execute(
                    "INSERT INTO annotations (id, task_id, body, created) \
                     VALUES (?1,?2,?3,?4) \
                     ON CONFLICT(id) DO UPDATE SET \
                     task_id=excluded.task_id, body=excluded.body, created=excluded.created",
                    params![aid, id, body, acreated],
                )?;
            }
        }
        Ok(())
    }

    /// Give each note of task `id` the text of its latest edit in either log
    /// (D389). The rows went by the later `modified` of the whole task, which a
    /// new title moves too, so an older text could win. Answers whether a note
    /// changed.
    pub(super) fn write_edited_notes(
        tx: &rusqlite::Transaction,
        id: &str,
        ledger: &merge_removals::Ledger,
    ) -> Result<bool, ApiError> {
        let mut changed = false;
        for (note, text) in ledger.edited_notes() {
            changed |= tx.execute(
                "UPDATE annotations SET body = ?1 \
                 WHERE id = ?2 AND task_id = ?3 AND removed IS NULL AND body <> ?1",
                params![text, note, id],
            )? > 0;
        }
        Ok(changed)
    }
}
