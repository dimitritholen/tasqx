//! `annotation.remove`, and the scrub that takes the text out of the store and
//! out of the event log.

use super::annotation_ref::{annotation_id_on, first_words};
use super::*;

impl Engine {
    /// `annotation.remove` — tombstone one annotation by id (D113). Params:
    /// `ref`, `annotation_id`.
    ///
    /// **This is a scrub, not a soft-delete-and-hide.** The row named by
    /// `annotation_id` stays — `id`, `task_id`, `created` and the new `removed`
    /// timestamp are the audit trail that a note existed and when it went — but
    /// `body` is overwritten with `""` in the same statement, and the FTS5
    /// trigger re-indexes the empty string so `memory.search` cannot go on
    /// finding text that is no longer in the file. The alternative — flip a
    /// `removed` flag and leave `body` alone — would satisfy every reader that
    /// filters on the flag while leaving a secret sitting in the `.db` file for
    /// anything that reads the table directly (`store.export`, a hex editor, a
    /// backup). D113's threat model is exactly a caller who pasted one, so the
    /// text has to actually leave, not merely become invisible to this API.
    ///
    /// **The removal event never carries the body.** Recording what was removed
    /// in the `annotation.remove` event's payload would recreate, in the
    /// append-only event log, the exact leak this method exists to close — so
    /// the payload is `{"id": …}` and nothing else, and the response echoes
    /// only the id and the timestamp, never the text.
    ///
    /// An unknown id, or one already removed, is `not_found`: there is nothing
    /// left to remove either way, and conflating "never existed" with "already
    /// scrubbed" would make a caller unable to tell a typo from a job already
    /// done — the same reasoning `tag.remove` applies to a tag the task never
    /// had.
    pub fn annotation_remove(&self, p: &Value) -> Result<Value, ApiError> {
        let _ = ref_param(p)?;

        let ts = now();
        let tx = self.begin_mutation()?;
        let task = self.task_to_remove_from(&tx, p)?;
        let annotation_id = annotation_id_on(&tx, &task, p)?;

        let existing: Option<Option<String>> = tx
            .query_row(
                "SELECT removed FROM annotations WHERE id = ?1 AND task_id = ?2",
                params![annotation_id, task.id],
                |r| r.get(0),
            )
            .optional()?;

        let Some(removed) = existing else {
            // #624: a typo on a hard delete is worth a list of what IS there,
            // live notes only (a scrubbed one has no text and nothing left to
            // remove), newest first and capped, since a task can carry many.
            let mut stmt = tx.prepare(
                "SELECT id, body FROM annotations WHERE task_id = ?1 AND removed IS NULL \
                 ORDER BY id DESC LIMIT 11",
            )?;
            let live: Vec<(String, String)> = stmt
                .query_map(params![task.id], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<Result<_, _>>()?;
            let listed = match live.len() {
                0 => "it has no annotations".to_string(),
                n => format!(
                    "its {}annotations are: {}",
                    if n > 10 { "10 newest " } else { "" },
                    live.iter()
                        .take(10)
                        .map(|(id, body)| format!("{id} \"{}\"", first_words(body)))
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            };
            return Err(ApiError::not_found(
                format!(
                    "#{} has no annotation with id {annotation_id}; {listed} — nothing was \
                     removed.",
                    task.short_id
                ),
                None,
            ));
        };
        if removed.is_some() {
            return Err(ApiError::not_found(
                format!(
                    "annotation {annotation_id} on #{} was already removed — its body is \
                     already gone from the store; nothing further to remove.",
                    task.short_id
                ),
                None,
            ));
        }

        scrub_annotation(&tx, &annotation_id, &ts)?;
        tx.execute(
            "UPDATE tasks SET rev=?1, modified=?2 WHERE id=?3",
            params![task.rev + 1, ts, task.id],
        )?;

        insert_event(
            &tx,
            Entity::Task,
            &task.id,
            "annotation.remove",
            &json!({ "id": annotation_id }),
        )?;
        tx.commit()?;

        Ok(json!({
            "short_id": task.short_id,
            "removed": { "id": annotation_id, "removed": ts },
        }))
    }
}

/// Tombstone annotation `annotation_id` of task `task_id` at `ts` and redact
/// every event that carried its text: `annotation.remove`'s scrub (D113),
/// shared with the merge that carries one (D197). A row already tombstoned
/// keeps its `removed` stamp, so running this twice changes nothing.
///
/// D113's own text used to promise this in part (2) and contradict it in
/// part (1): the `annotations` row and its FTS index are scrubbed here, but
/// until then the ORIGINAL `annotation.add` event — append-only, readable
/// forever via `event.list` and `store.export` — still carried the full
/// plaintext body. That is the exact leak the finding named: a secret pasted
/// into a note, "removed", still sitting in the file.
///
/// This is a narrow, deliberate exception to append-only, not a second
/// precedent: ONLY the `annotation.add` event's own `body` field is redacted,
/// ONLY in the SAME transaction as the tombstone, and ONLY for an annotation
/// its caller has established is being removed — `annotation_remove`, or a
/// merge whose log holds its removal — so a live annotation's `add` event is
/// never touched by this code path. `id` is kept so `event.list` still shows
/// which note this record was for, and `undo`'s `revert_annotation_add` never
/// reads this payload's `body` at all (it re-reads `annotations.body` fresh,
/// and by this point `annotation.remove` is the newest event, which refuses
/// `undo` by name — see D54/D113(3) — so the redacted payload is never even a
/// candidate for restoration). A note can carry more than one
/// `annotation.add` event, and after `annotation.move` (D211) they sit on the
/// task it came from, so this scans every task's by a cheap `instr` on the
/// payload and then matches the payload's own `id`, tolerantly (a malformed payload is skipped, never a hard failure
/// — matching how event payloads are read elsewhere, `commands.rs`).
///
/// D165: every `annotation.update` event for the note is redacted by the same
/// rule, because each carries a body (the new one and the one it replaced —
/// the latter is what makes the edit undoable).
///
/// D389: so is the `undo` of an `annotation.add`, which answered with the text of
/// the note it took. That one can be all that is left of the note: the row need
/// not be here.
pub(in crate::engine) fn scrub_annotation(
    tx: &rusqlite::Transaction,
    annotation_id: &str,
    ts: &str,
) -> Result<(), ApiError> {
    tx.execute(
        "UPDATE annotations SET body = '', removed = COALESCE(removed, ?1) WHERE id = ?2",
        params![ts, annotation_id],
    )?;
    let mut redact = Vec::new();
    for (event_id, op, v) in
        events_with(tx, &["annotation.add", "annotation.update"], annotation_id)?
    {
        if opt_str(&v, "id").ok().flatten().as_deref() != Some(annotation_id) {
            continue;
        }
        if op == "annotation.update" {
            let bare =
                json!({ "id": annotation_id, "body": null, "previous": null, "redacted": true });
            redact.push((event_id, bare));
            continue;
        }
        for (undo, _, mut v) in events_with(tx, &["undo"], &event_id)? {
            if v["reverted"] == event_id.as_str() {
                v["restored"] = json!({ "annotation": null, "redacted": true });
                redact.push((undo, v));
            }
        }
        let bare = json!({ "id": annotation_id, "body": null, "redacted": true });
        redact.push((event_id, bare));
    }
    for (event_id, scrubbed) in redact {
        tx.execute(
            "UPDATE events SET payload = ?1 WHERE id = ?2",
            params![scrubbed.to_string(), event_id],
        )?;
    }
    Ok(())
}

/// Every event with one of `ops` and `text` in its payload, as
/// `(id, op, payload)`. One whose payload does not parse is skipped.
fn events_with(
    tx: &rusqlite::Transaction,
    ops: &[&str],
    text: &str,
) -> Result<Vec<(String, String, Value)>, ApiError> {
    let mut stmt = tx.prepare(
        "SELECT id, op, payload FROM events \
         WHERE op IN (SELECT value FROM json_each(?1)) AND instr(payload, ?2) > 0",
    )?;
    let rows = stmt.query_map(params![json!(ops).to_string(), text], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
        ))
    })?;
    let mut found = Vec::new();
    for row in rows {
        let (id, op, payload) = row?;
        if let Ok(v) = serde_json::from_str(&payload) {
            found.push((id, op, v));
        }
    }
    Ok(found)
}
