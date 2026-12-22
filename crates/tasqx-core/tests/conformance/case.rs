//! What one conformance case is, and the tasks the cases seed.

use crate::vocabulary::Shape;
use serde_json::{json, Value};
use tasqx_core::Engine;

/// One conformance case: seed a store, call a method, freeze the answer.
#[derive(Clone, Copy)]
pub(super) struct Case {
    pub(super) method: &'static str,
    /// What this case exercises. Printed on failure, because two cases for one
    /// method ("with a recurrence" / "without one") are otherwise
    /// indistinguishable in a panic message.
    pub(super) note: &'static str,
    /// Seeds the engine and returns the params for the call.
    pub(super) setup: fn(&Engine) -> Value,
    /// The frozen `result` shape.
    pub(super) shape: Shape,
}

pub(super) const fn case(
    method: &'static str,
    note: &'static str,
    setup: fn(&Engine) -> Value,
    shape: Shape,
) -> Case {
    Case {
        method,
        note,
        setup,
        shape,
    }
}

/// A task carrying a value in every optional column, so the nullable keys are
/// pinned on their non-null branch and not only as `null`. The dates are
/// absolute and in the past, so the row lands `pending` (a future `wait` would
/// make it `backlog`) and nothing here depends on the wall clock.
pub(super) fn rich_task(e: &Engine) -> Value {
    e.project_create(&json!({ "name": "work", "description": "the day job" }))
        .expect("create project");
    e.task_add(&json!({
        "title": "ship the freeze",
        "project": "work",
        "priority": "H",
        "due": "2026-07-20T17:00:00Z",
        "scheduled": "2026-07-19T09:00:00Z",
        "wait": "2026-07-18T09:00:00Z",
        "estimate": "PT4H",
        "tags": ["release", "api"],
        "recurrence": "every 3 days",
        "remind": "-1h",
    }))
    .expect("add rich task")
}

pub(super) fn plain_task(e: &Engine) -> Value {
    e.task_add(&json!({ "title": "a plain task" }))
        .expect("add task")
}

/// A running task whose log and clock were last touched years ago (D359).
pub(super) fn stalled_task(e: &Engine) {
    plain_task(e);
    e.task_start(&json!({ "ref": 1, "actor": "agent-a" }))
        .expect("start");
    let long_ago = "2020-01-01T00:00:00Z";
    for sql in [
        "UPDATE events SET ts = ?1, \
         payload = json_replace(payload, '$.interval_started', ?1)",
        "UPDATE tasks SET active_since = ?1",
    ] {
        e.conn().execute(sql, [long_ago]).expect("backdate");
    }
}

/// Record a closed PR on `r` (D239), so the `git_refs` row shape is checked:
/// an empty array would leave every key under it unexamined.
pub(super) fn pr_on(e: &Engine, r: i64) {
    e.git_event(&json!({
        "event": "closed", "branch": "task/x", "task": r,
        "pr": "https://github.com/o/r/pull/7"
    }))
    .expect("git.event");
}

/// Write a note on `r` and scrub it, so the task carries one D113 tombstone.
///
/// Every `task.get` case calls this, because `annotations_removed` is a frozen
/// ARRAY SHAPE on every `task.get` answer and this suite fails a case whose
/// fixture leaves such an array empty — an unchecked row shape is a freeze
/// nobody is holding. It is also the only route to a tombstone: the row is
/// written by `annotation.add` and emptied by `annotation.remove`, and nothing
/// else in the API produces one.
pub(super) fn scrub_one(e: &Engine, r: i64) {
    let doomed = e
        .annotation_add(&json!({ "ref": r, "body": "pasted a secret by mistake" }))
        .expect("the note that should not have been written");
    e.annotation_remove(&json!({ "ref": r, "annotation_id": doomed["annotation"]["id"] }))
        .expect("scrub it");
}

/// A self-report measurement — the one `token.add` vocabulary the engine
/// accepts from a caller with a straight face (D50).
pub(super) fn self_report(r: i64) -> Value {
    json!({
        "ref": r,
        "tool": "claude-code",
        "source": "self-report",
        "model": "opus",
        "input_tokens": 120,
        "output_tokens": 40,
        "cache_read_tokens": 8,
        "cache_creation_tokens": 4,
        "confidence": "medium",
    })
}
