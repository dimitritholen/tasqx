//! A link as a row: its relations, and how one is written and read.

use super::node::Node;
use super::*;

/// The relations `link.add` accepts (D160).
///
/// A closed vocabulary refused by name on a typo (D34), and the source of truth
/// for the engine's validation and its rejection message — the shape
/// [`CHECK_STATES`] established. Fixed for now and persisted as a STRING, so
/// the day a sixth relation is agreed it costs a line here and no migration:
/// the schema deliberately puts no CHECK on the column.
///
/// `duplicates` (D238) is what `task.triage {action: duplicate}` writes from
/// the cancelled proposal to the task it repeats. `pins` (D246) runs from a
/// task to a memory doc that every session on that task is handed in full.
pub const LINK_RELATIONS: [&str; 7] = [
    "references",
    "supersedes",
    "implements_decision",
    "derived_from",
    "contradicts",
    "duplicates",
    "pins",
];

/// Insert one new link row and its `link.add` event, returning the link's id.
/// The caller has validated the relation and the endpoints and holds the write
/// lock; shared by `link.add` and the D238 writes (`discovered_from`,
/// `duplicate`), so the row and the event a store replays cannot differ by door.
pub(in crate::engine) fn insert_link(
    tx: &Transaction,
    from: &Node,
    to: &Node,
    relation: &str,
    metadata: Option<&Value>,
    ts: &str,
) -> Result<String, ApiError> {
    let id = crate::clock::uuid_v7().to_string();
    tx.execute(
        "INSERT INTO links \
         (id, from_type, from_id, to_type, to_id, relation, metadata, created, created_by) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'user')",
        params![
            id,
            from.0.as_str(),
            from.1,
            to.0.as_str(),
            to.1,
            relation,
            metadata.map(Value::to_string),
            ts,
        ],
    )?;
    insert_event(
        tx,
        Entity::Link,
        &id,
        "link.add",
        &json!({ "from": node_id(from), "to": node_id(to), "relation": relation }),
    )?;
    Ok(id)
}

/// D238: link two tasks, a no-op when the same edge is already there.
pub(in crate::engine) fn link_tasks(
    tx: &Transaction,
    from_id: &str,
    to_id: &str,
    relation: &str,
    ts: &str,
) -> Result<(), ApiError> {
    let exists: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM links WHERE from_type = 'task' AND from_id = ?1 \
         AND to_type = 'task' AND to_id = ?2 AND relation = ?3)",
        params![from_id, to_id, relation],
        |r| r.get(0),
    )?;
    if !exists {
        let node = |id: &str| (NodeType::Task, id.to_string());
        insert_link(tx, &node(from_id), &node(to_id), relation, None, ts)?;
    }
    Ok(())
}

/// The columns every link row is read with, so the two readers cannot disagree
/// about what a link IS (`task_tags`' rule, one table over).
///
/// `created_by` is stored and deliberately not read: it exists so a later
/// promotion of an inferred edge (D160) can record that a machine proposed one,
/// and publishing a column whose only value is `'user'` would freeze a field
/// that says nothing yet.
pub(in crate::engine) const LINK_COLS: &str =
    "id, from_type, from_id, to_type, to_id, relation, metadata, created";

/// Read a `link.list` / `link.add` row off a statement selecting [`LINK_COLS`].
///
/// One function for both readers, so the duplicate `link.add` hands back and
/// the rows `link.list` pages cannot come to disagree about what a link row is.
/// `store.export` is the third (D181), for the same reason: the archive states
/// a link in the one spelling every reader here already speaks.
pub(in crate::engine) fn link_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Value> {
    let metadata: Option<String> = r.get(6)?;
    Ok(json!({
        "id": r.get::<_, String>(0)?,
        "from": format!("{}:{}", r.get::<_, String>(1)?, r.get::<_, String>(2)?),
        "to": format!("{}:{}", r.get::<_, String>(3)?, r.get::<_, String>(4)?),
        "relation": r.get::<_, String>(5)?,
        "metadata": metadata
            .as_deref()
            .and_then(|s| serde_json::from_str::<Value>(s).ok())
            .unwrap_or(Value::Null),
        "created_at": r.get::<_, String>(7)?,
    }))
}
