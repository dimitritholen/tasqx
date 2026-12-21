//! Tags put on or taken off, and a dependency removed.

use super::revert::event_field;
use super::*;

/// Take off the tags a `tag.add` attached (D215): the payload's `added`, not
/// its `tags` — a tag the task already carried is not this call's to remove.
pub(super) fn revert_tag_add(
    tx: &Transaction,
    task: &Task,
    payload: &Value,
) -> Result<Value, ApiError> {
    let added = payload["added"].as_array().ok_or_else(|| {
        ApiError::conflict(format!(
            "this `tag.add` event was written before tasqx recorded which tags it really \
                 attached, so undo cannot tell them from tags #{} already carried. Nothing was \
                 changed; `tasqx untag {} <tag>` removes exactly the one you name.",
            task.short_id, task.short_id
        ))
    })?;
    let tags = normalize_tags(
        added
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect(),
    )?;
    let present = task_tags(tx, &task.id)?;
    if let Some(gone) = tags.iter().find(|t| !present.contains(t)) {
        return Err(ApiError::conflict(format!(
            "#{} no longer carries `{gone}` — the tag this event attached has been removed by \
             something other than the log. Nothing was changed.",
            task.short_id
        )));
    }
    for tag in &tags {
        tx.execute(
            "DELETE FROM task_tags WHERE task_id = ?1 \
             AND tag_id = (SELECT id FROM tags WHERE name = ?2)",
            params![task.id, tag],
        )?;
    }
    Ok(json!({ "removed": tags }))
}

/// Re-attach the tags a `tag.remove` detached.
///
/// Exact because of D52's all-or-nothing pre-check: `tag.remove` verifies every
/// name is attached BEFORE it deletes any of them, so a `tag.remove` event in
/// the log is proof that each tag it lists was on the task and came off. There
/// is no "was it already there?" ambiguity to guess at — the ambiguity that
/// keeps `tag.add` out of the closed set.
///
/// Refuses if any of them is attached again. Nothing can have happened since, so
/// that means an external writer put it back, and re-attaching silently would
/// report a restoration that did not happen.
pub(super) fn revert_tag_remove(
    tx: &Transaction,
    task: &Task,
    payload: &Value,
) -> Result<Value, ApiError> {
    let tags = event_field(opt_str_array(payload, "tags"))?;
    // An event written before D172 can name `Perf`; the task now carries `perf`.
    let tags = normalize_tags(tags)?;
    if tags.is_empty() {
        return Err(ApiError::conflict(
            "this `tag.remove` event names no tags, so there is nothing for undo to put back. \
             Nothing was changed; `tasqx tag <ref> <tag>` attaches one by name.",
        ));
    }

    let present = task_tags(tx, &task.id)?;
    let back: Vec<&String> = tags.iter().filter(|t| present.contains(t)).collect();
    if !back.is_empty() {
        return Err(ApiError::conflict(format!(
            "#{} already carries {} — the removal this event records has been put back by \
             something other than the log, so undo would report a restoration that did not \
             happen. Nothing was changed.",
            task.short_id,
            back.iter()
                .map(|t| format!("`{t}`"))
                .collect::<Vec<_>>()
                .join(", ")
        )));
    }

    for tag in &tags {
        ensure_tag_link(tx, &task.id, tag)?;
    }
    Ok(json!({ "tags": tags }))
}

/// Re-insert the dependency edge a `dependency.remove` deleted.
///
/// The payload names the blocker by UUID, which is what makes this replayable at
/// all — a short_id is a display handle an import may re-mint.
///
/// Refuses if the edge is back already, and refuses if putting it back would
/// close a cycle. The second check is `dependency.add`'s own, run again, and it
/// is here for the reason the other three inverses already act on:
/// each of them re-verifies its effect is still undone, because an external
/// SQLite writer, a restore or a half-migrated file may have changed the store
/// since the event was written. This is the only inverse that writes a GRAPH
/// edge, so that same actor can have inserted the reverse edge while this one was
/// gone — and re-inserting without checking mints the mutual cycle
/// `dependency.add` refuses with `conflict`, leaving both tasks `blocked` with no
/// verb that unblocks them. D16 records exactly that corruption shipping once,
/// through `store.import` bypassing this same guard.
pub(super) fn revert_dependency_remove(
    tx: &Transaction,
    task: &Task,
    payload: &Value,
) -> Result<Value, ApiError> {
    let dep_id = event_field(opt_str(payload, "depends_on"))?.ok_or_else(|| {
        ApiError::conflict(
            "this `dependency.remove` event names no `depends_on`, so the log does not say \
             which edge came off. Nothing was changed; `tasqx dep <ref> <blocker>` adds the \
             edge you name.",
        )
    })?;

    // The FOREIGN KEY would refuse a missing blocker anyway, but as a bare
    // constraint violation naming a column. Reading the row first means the
    // refusal can say which task is gone and what that implies.
    let blocker: Option<i64> = tx
        .query_row(
            "SELECT short_id FROM tasks WHERE id = ?1",
            params![dep_id],
            |r| r.get(0),
        )
        .optional()?;
    let Some(blocker_short) = blocker else {
        return Err(ApiError::not_found(
            format!(
                "the blocker this edge pointed at ({dep_id}) is no longer in this store, so the \
                 dependency cannot be put back. Nothing was changed."
            ),
            Some(json!({ "depends_on": dep_id })),
        ));
    };

    // The same read `dependency.add` makes before the same INSERT, under the
    // same held write lock: the edge task -> blocker closes a cycle exactly when
    // the blocker already reaches the task. Skipping it on the strength of
    // "nothing has happened since" would be trusting a premise the three
    // siblings above each refuse to trust, on the one inverse where being wrong
    // costs a graph no verb can repair.
    if reaches(tx, &dep_id, &task.id)? {
        return Err(ApiError::conflict(format!(
            "putting this edge back would make #{} and #{blocker_short} block each other: \
             #{blocker_short} now depends on #{}, which it cannot have done when the edge came \
             off, so something other than the log has changed the graph. Restoring it would \
             leave both tasks blocked with no verb that unblocks them. Nothing was changed; \
             `tasqx undep {blocker_short} {}` breaks the other side first.",
            task.short_id, task.short_id, task.short_id
        )));
    }

    let inserted = tx.execute(
        "INSERT OR IGNORE INTO dependencies (task_id, depends_on_id) VALUES (?1, ?2)",
        params![task.id, dep_id],
    )?;
    if inserted == 0 {
        return Err(ApiError::conflict(format!(
            "#{} already depends on #{blocker_short} — the edge this event removed is back \
             already, put there by something other than the log. Nothing was changed.",
            task.short_id
        )));
    }
    Ok(json!({ "depends_on": blocker_short }))
}
