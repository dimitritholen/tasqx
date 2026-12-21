//! What more than one module of this binary needs.

use jiff::SignedDuration;
use serde_json::json;
use tasqx_core::Engine;

/// An RFC3339 (UTC) instant `h` hours from now.
pub(super) fn plus_hours(h: i64) -> String {
    (tasqx_core::clock::now() + SignedDuration::from_hours(h)).to_string()
}

pub(super) fn count(r: &serde_json::Value) -> i64 {
    r["count"].as_i64().unwrap()
}

/// Seed the one state no current writer can produce: a task row whose `status`
/// column holds text `Status::parse` rejects. `store.import` used to accept it,
/// so the stores most likely to hold one are exactly the stores an upgrade must
/// not lock the user out of.
pub(super) fn store_with_an_unrecognized_status() -> (Engine, serde_json::Value) {
    let e = Engine::open_in_memory().unwrap();
    e.project_create(&json!({ "name": "work" })).unwrap();
    let sid = e.task_add(&json!({ "title": "important work" })).unwrap()["short_id"].clone();
    e.conn()
        .execute("UPDATE tasks SET status = 'Done'", [])
        .unwrap();
    (e, sid)
}
