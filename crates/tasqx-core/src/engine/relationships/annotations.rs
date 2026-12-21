//! `annotation.add`, `annotation.update` and `annotation.move`: a note
//! written, corrected in place, or put on another task.

use super::annotation_ref::annotation_id_on;
use super::*;

impl Engine {
    /// `annotation.add` — append a timestamped note to a task. Params: `ref`,
    /// `body`. Annotations are indexed alongside docs by `memory.search`, which
    /// is why the note is worth writing rather than editing into the title.
    pub fn annotation_add(&self, p: &Value) -> Result<Value, ApiError> {
        let _ = ref_param(p)?;
        let body = req_str(p, "body")?;
        let expected_rev = opt_i64(p, "expected_rev")?;

        let id = crate::clock::uuid_v7().to_string();
        let ts = now();
        let tx = self.begin_mutation()?;
        let task = self.resolve_ref_on(&tx, p)?;
        super::task::guard_rev(expected_rev, &task)?;
        super::write_note(&tx, &task, &id, &body, &ts)?;
        tx.commit()?;

        // The body comes BACK, and that is a ruling rather than an oversight
        // (D72). It reads as drift beside `memory.add`, which takes a longer
        // body and answers `{created, id, title}` — a field report measured
        // 594-680 bytes for a ~350-byte annotation against 292 for a ~700-byte
        // doc, and called the echo waste, which for the caller's own bytes it
        // is. Two things outrank that. The tool promises the body is stored
        // *verbatim*, newlines and markdown included, and the echo is the only
        // evidence of it a caller ever gets; and the annotation object here is
        // the same `ANNOTATION` shape `task.get` returns, frozen by D56, so
        // dropping the field would be a removal from a v1 result — the one
        // thing the freeze does not permit — while eliding it above some size
        // would make a frozen field's value depend on its length, which is
        // worse than the bytes.
        Ok(json!({
            "short_id": task.short_id,
            "annotation": { "id": id, "body": body, "created": ts },
        }))
    }

    /// `annotation.update` — correct one note's body in place (D165). Params:
    /// `ref`, `annotation_id`, `body`, `expected_rev?`.
    ///
    /// The id, the `created` stamp and therefore the note's position are kept:
    /// the oldest note is the card's Description, and the only correction path
    /// before this — remove, then annotate again — promoted the next-oldest
    /// note to Description and put the fix where the card reads Delivered.
    /// The FTS5 update trigger re-indexes the body, so `memory.search` stops
    /// finding the sentence that was corrected.
    ///
    /// Annotations carry no rev of their own, so `expected_rev` is the TASK's
    /// `_rev`, exactly as on `task.modify`: a note is part of the task, and
    /// every other write to one bumps that counter.
    ///
    /// The event carries the replaced body as `previous`, which is what makes
    /// `undo` exact; `annotation.remove` redacts it with the rest (D113).
    /// A body identical to the stored one changes nothing and records nothing.
    pub fn annotation_update(&self, p: &Value) -> Result<Value, ApiError> {
        let _ = ref_param(p)?;
        let body = req_str(p, "body")?;
        let expected_rev = opt_i64(p, "expected_rev")?;

        let tx = self.begin_mutation()?;
        let task = self.resolve_ref_on(&tx, p)?;
        let annotation_id = annotation_id_on(&tx, &task, p)?;
        if let Some(exp) = expected_rev {
            if exp != task.rev {
                return Err(super::task::stale_rev(exp, &task));
            }
        }

        let existing: Option<(String, String, Option<String>)> = tx
            .query_row(
                "SELECT body, created, removed FROM annotations WHERE id = ?1 AND task_id = ?2",
                params![annotation_id, task.id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let Some((previous, created, removed)) = existing else {
            return Err(ApiError::not_found(
                format!(
                    "#{} has no annotation with id {annotation_id} — check the id \
                     `task.get` (or `tasqx show {} --json`) reports for it; nothing was edited.",
                    task.short_id, task.short_id
                ),
                None,
            ));
        };
        if removed.is_some() {
            return Err(ApiError::not_found(
                format!(
                    "annotation {annotation_id} on #{} was removed — its text is gone from \
                     the store, so there is nothing to edit. `tasqx annotate {} <text>` \
                     writes a fresh note.",
                    task.short_id, task.short_id
                ),
                None,
            ));
        }

        let mut rev = task.rev;
        if previous != body {
            let ts = now();
            rev += 1;
            tx.execute(
                "UPDATE annotations SET body = ?1 WHERE id = ?2",
                params![body, annotation_id],
            )?;
            tx.execute(
                "UPDATE tasks SET rev=?1, modified=?2 WHERE id=?3",
                params![rev, ts, task.id],
            )?;
            insert_event(
                &tx,
                Entity::Task,
                &task.id,
                "annotation.update",
                &json!({ "id": annotation_id, "body": body, "previous": previous }),
            )?;
            tx.commit()?;
        }

        Ok(json!({
            "short_id": task.short_id,
            "annotation": { "id": annotation_id, "body": body, "created": created },
            "_rev": rev,
        }))
    }

    /// `annotation.move` — put one note on another task (D211). Params: `ref`
    /// (the task it is on now), `annotation_id`, `to` (the task it goes to).
    ///
    /// The note keeps its id, body and `created` stamp: only `task_id`
    /// changes. Its position follows its `created` order on the new task, not
    /// the instant of the move. Both tasks' `_rev` and `modified` move.
    ///
    /// One `annotation.move` event is recorded, on the destination, and it
    /// carries ids only — never the body — so `annotation.remove`'s scrub has
    /// nothing in it to redact. `undo` puts the note back on the task it came
    /// from. Moving to the task the note is already on, or to a task that does
    /// not exist, is refused.
    pub fn annotation_move(&self, p: &Value) -> Result<Value, ApiError> {
        let _ = ref_param(p)?;
        let to = p
            .get("to")
            .ok_or_else(|| ApiError::bad_request("missing required field: to"))?;
        let tx = self.begin_mutation()?;
        let from = self.resolve_ref_on(&tx, p)?;
        let dest = self.resolve_ref_value_on(&tx, to)?;
        let annotation_id = annotation_id_on(&tx, &from, p)?;
        if from.id == dest.id {
            return Err(ApiError::conflict(format!(
                "the annotation is already on #{} — name another task in `to`; nothing was moved.",
                from.short_id
            )));
        }
        let (body, created, removed): (String, String, Option<String>) = tx
            .query_row(
                "SELECT body, created, removed FROM annotations WHERE id = ?1 AND task_id = ?2",
                params![annotation_id, from.id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?
            .ok_or_else(|| {
                ApiError::not_found(
                    format!(
                        "#{} has no annotation with id {annotation_id} — check the id \
                         `task.get` (or `tasqx show {} --json`) reports for it; nothing was moved.",
                        from.short_id, from.short_id
                    ),
                    None,
                )
            })?;
        if removed.is_some() {
            return Err(ApiError::not_found(
                format!(
                    "annotation {annotation_id} on #{} was removed — its text is gone, so \
                     there is nothing to move.",
                    from.short_id
                ),
                None,
            ));
        }

        let ts = now();
        tx.execute(
            "UPDATE annotations SET task_id = ?1 WHERE id = ?2",
            params![dest.id, annotation_id],
        )?;
        for t in [&from, &dest] {
            tx.execute(
                "UPDATE tasks SET rev=?1, modified=?2 WHERE id=?3",
                params![t.rev + 1, ts, t.id],
            )?;
        }
        insert_event(
            &tx,
            Entity::Task,
            &dest.id,
            "annotation.move",
            &json!({ "id": annotation_id, "from": from.id, "to": dest.id }),
        )?;
        tx.commit()?;

        Ok(json!({
            "short_id": from.short_id,
            "annotation": { "id": annotation_id, "body": body, "created": created },
            "to": { "short_id": dest.short_id, "title": dest.title },
        }))
    }
}
