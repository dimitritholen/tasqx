//! What more than one module of this binary needs.

use serde_json::{json, Value};
use tasqx_core::Engine;

/// A task carrying two tags, a note, a blocker it depends on, and a closed
/// interval — one fixture per undoable op, so each undo test can put the store
/// into the shape it needs with one more call.
pub(super) fn undo_fixture(e: &Engine) -> (Value, Value) {
    let blocker = e.task_add(&json!({ "title": "blocker" })).expect("add");
    let task = e.task_add(&json!({ "title": "Ship v1" })).expect("add");
    e.tag_add(&json!({ "ref": task["short_id"].clone(), "tags": ["api", "release"] }))
        .expect("tag.add");
    (task, blocker)
}
