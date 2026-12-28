//! One change of the log, as its inverse reads it.

use std::collections::HashSet;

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
    /// The step that this one did again (D394).
    pub(super) redoes: Option<i64>,
    /// The next occurrence that this `done` made.
    pub(super) spawn: Option<Box<Change>>,
}

impl Change {
    /// Whether this one goes back with the `add` that made a task of `added`, in
    /// the same step.
    pub(super) fn is_part_of_an_add(&self, added: &HashSet<String>) -> bool {
        match self.op.as_str() {
            "check.add" | "dependency.add" | "annotation.add" => added.contains(&self.entity_id),
            // The link to the task it was found during.
            "link.add" => {
                let from = self.payload["from"].as_str();
                from.and_then(|from| from.strip_prefix("task:"))
                    .is_some_and(|from| added.contains(from))
            }
            _ => false,
        }
    }

    pub(super) fn from_row(r: &rusqlite::Row) -> rusqlite::Result<Change> {
        // A payload that will not parse cannot be inverted from. `Value::Null`
        // rather than an error here so the per-op arms each say what they
        // needed and did not find, naming the key — a bare "malformed payload"
        // tells the operator nothing about which undo failed or why.
        let payload: Option<String> = r.get(3)?;
        let payload = payload.and_then(|s| serde_json::from_str(&s).ok());
        let mut payload: Value = payload.unwrap_or(Value::Null);
        let mut op: String = r.get(2)?;
        let redoes = r.get(8)?;
        // The redo of an `add` reopens the task, and its undo cancels it again.
        if op == "reopen" && Option::is_some(&redoes) {
            op = "add".to_string();
            payload["status"] = payload["to"].take();
        }
        Ok(Change {
            id: r.get(0)?,
            entity_id: r.get(1)?,
            op,
            payload,
            ts: r.get(4)?,
            step: r.get(5)?,
            actor: r.get(6)?,
            undid: r.get(7)?,
            redoes,
            spawn: None,
        })
    }
}
