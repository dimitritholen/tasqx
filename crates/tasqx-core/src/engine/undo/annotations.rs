//! A note added, edited or moved.

use super::revert::event_field;
use super::*;

/// Delete the annotation an `annotation.add` created.
///
/// This is the one inverse that removes user text, and it is still exact: the
/// row it deletes is the whole of what the undone call created, named by the
/// `id` in that call's own event, and the note's body is returned so the answer
/// shows what went. The FTS5 delete trigger keeps `annotations_fts` in step, so
/// `tasqx memory search` cannot go on finding a note that is no longer there.
pub(super) fn revert_annotation_add(
    tx: &Transaction,
    task: &Task,
    payload: &Value,
) -> Result<Value, ApiError> {
    let id = event_field(opt_str(payload, "id"))?.ok_or_else(|| {
        ApiError::conflict(
            "this `annotation.add` event carries no annotation `id`, so undo cannot tell which \
             note it created. Nothing was changed.",
        )
    })?;

    let body: Option<String> = tx
        .query_row(
            "SELECT body FROM annotations WHERE id = ?1",
            params![id],
            |r| r.get(0),
        )
        .optional()?;
    let Some(body) = body else {
        return Err(ApiError::conflict(format!(
            "the note #{} recorded under id {id} is already gone, so undo has nothing to remove. \
             Nothing was changed.",
            task.short_id
        )));
    };

    tx.execute("DELETE FROM annotations WHERE id = ?1", params![id])?;
    Ok(json!({ "annotation": body }))
}

/// Put back the body an `annotation.update` replaced (D165).
///
/// Exact for the reason the other inverses are: nothing has happened since, and
/// the payload carries the replaced text as `previous`. Refuses when the note
/// no longer holds the body the edit wrote — removed, or changed outside the
/// log — because writing `previous` over some other text would restore a
/// state this event never saw. The restored object names the note by id and
/// carries no text: an undo event is not redacted by `annotation.remove`, so a
/// body in it would outlive a later scrub (D113).
pub(super) fn revert_annotation_update(
    tx: &Transaction,
    task: &Task,
    payload: &Value,
) -> Result<Value, ApiError> {
    let field = |key: &str| payload.get(key).and_then(Value::as_str);
    let (Some(id), Some(body), Some(previous)) = (field("id"), field("body"), field("previous"))
    else {
        return Err(ApiError::conflict(
            "this `annotation.update` event does not carry the note's `id`, its new `body` and \
             the `previous` one — the note was removed since and its text redacted, or the \
             event is malformed. Nothing was changed.",
        ));
    };
    let changed = tx.execute(
        "UPDATE annotations SET body = ?1 WHERE id = ?2 AND task_id = ?3 \
         AND removed IS NULL AND body = ?4",
        params![previous, id, task.id, body],
    )?;
    if changed == 0 {
        return Err(ApiError::conflict(format!(
            "the note on #{} recorded under id {id} no longer holds the text this edit wrote, \
             so putting the previous text back would overwrite something the log does not \
             account for. Nothing was changed.",
            task.short_id
        )));
    }
    Ok(json!({ "annotation_id": id }))
}

/// Put a moved note back on the task it left (D211).
///
/// Refuses when the note is no longer on the task the move sent it to —
/// removed, or moved again outside the log — because moving whatever is there
/// would act on a state this event never saw. The source task's `rev` moves
/// with it, as the destination's does in the caller.
pub(super) fn revert_annotation_move(
    tx: &Transaction,
    task: &Task,
    payload: &Value,
) -> Result<Value, ApiError> {
    let field = |key: &str| payload.get(key).and_then(Value::as_str);
    let (Some(id), Some(from)) = (field("id"), field("from")) else {
        return Err(ApiError::conflict(
            "this `annotation.move` event does not carry the note's `id` and the task it left. \
             Nothing was changed.",
        ));
    };
    let changed = tx.execute(
        "UPDATE annotations SET task_id = ?1 WHERE id = ?2 AND task_id = ?3 AND removed IS NULL",
        params![from, id, task.id],
    )?;
    if changed == 0 {
        return Err(ApiError::conflict(format!(
            "the note recorded under id {id} is no longer on #{}, so moving it back would act \
             on something the log does not account for. Nothing was changed.",
            task.short_id
        )));
    }
    let origin: i64 = tx.query_row(
        "UPDATE tasks SET rev = rev + 1, modified = ?2 WHERE id = ?1 RETURNING short_id",
        params![from, now()],
        |r| r.get(0),
    )?;
    Ok(json!({ "annotation_id": id, "task": origin }))
}
