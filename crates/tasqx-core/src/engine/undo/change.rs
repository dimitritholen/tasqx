//! One change of the log, as its inverse reads it.

use super::*;

#[derive(Clone)]
pub(super) struct Change {
    pub(super) id: String,
    pub(super) entity_id: String,
    pub(super) op: String,
    pub(super) payload: Value,
    pub(super) ts: String,
    /// `None` for what an import, a sync or an older tasqx wrote (D390).
    pub(super) step: Option<i64>,
    /// Who made the step, which is not always who the event names.
    pub(super) actor: Option<String>,
    /// The step that this `undo` took back.
    pub(super) undid: Option<i64>,
    /// The next occurrence that this `done` made.
    pub(super) spawn: Option<String>,
}

impl Change {
    pub(super) fn from_row(r: &rusqlite::Row) -> rusqlite::Result<Change> {
        // A payload that will not parse cannot be inverted from. `Value::Null`
        // rather than an error here so the per-op arms each say what they
        // needed and did not find, naming the key — a bare "malformed payload"
        // tells the operator nothing about which undo failed or why.
        let payload: Option<String> = r.get(3)?;
        let payload = payload.and_then(|s| serde_json::from_str(&s).ok());
        Ok(Change {
            id: r.get(0)?,
            entity_id: r.get(1)?,
            op: r.get(2)?,
            payload: payload.unwrap_or(Value::Null),
            ts: r.get(4)?,
            step: r.get(5)?,
            actor: r.get(6)?,
            undid: r.get(7)?,
            spawn: None,
        })
    }
}
