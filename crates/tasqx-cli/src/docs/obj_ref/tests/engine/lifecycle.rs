//! Every move the Task page draws or tells, made in a store.

use serde_json::json;

use super::{Store, FAR};
use crate::docs::obj_ref::task::{lifecycle, LIFECYCLE};

#[test]
fn a_future_date_parks_a_task_until_no_date_holds_it() {
    let store = Store::new();
    let id = store.add(json!({ "wait": FAR, "scheduled": FAR }));
    assert_eq!(store.status(id), "backlog");
    store.refuses("task.start", json!({ "ref": id }));
    store.refuses("task.done", json!({ "ref": id }));
    store.set(id, json!({ "wait": null }));
    assert_eq!(store.status(id), "backlog", "the other date still holds it");
    store.set(id, json!({ "scheduled": null }));
    assert_eq!(store.status(id), "pending");
    store.set(id, json!({ "wait": FAR }));
    assert_eq!(store.status(id), "backlog");
    assert_eq!(store.after("cancel", id), "cancelled");
    assert_eq!(
        store.after("reopen", id),
        "backlog",
        "reopened with a future date"
    );
}

#[test]
fn starting_a_task_stops_the_one_that_ran() {
    let store = Store::new();
    let (a, b) = (store.add(json!({})), store.add(json!({})));
    assert_eq!(store.after("start", a), "active");
    store.after("start", b);
    assert_eq!(store.status(a), "pending");
    assert_eq!(store.after("stop", b), "pending");
    store.after("start", b);
    store.after("stop", b);
    store.call("event.revert", json!({}));
    assert_eq!(
        store.status(b),
        "active",
        "undoing a stop starts the clock again"
    );
}

#[test]
fn a_date_does_not_stop_a_running_clock_and_parks_the_task_after_it() {
    let store = Store::new();
    let (a, b) = (store.add(json!({})), store.add(json!({})));
    store.after("start", a);
    store.set(a, json!({ "scheduled": FAR }));
    assert_eq!(store.status(a), "active");
    assert_eq!(store.after("stop", a), "backlog");
    store.set(a, json!({ "scheduled": null }));
    store.after("start", a);
    store.set(a, json!({ "scheduled": FAR }));
    store.after("start", b);
    assert_eq!(
        store.status(a),
        "backlog",
        "stopped by the start of another"
    );
}

/// A start is refused only when it and the running clock both name an actor.
#[test]
fn two_actors_do_not_take_each_others_clock() {
    let store = Store::new();
    let (a, b) = (store.add(json!({})), store.add(json!({})));
    store.call("task.start", json!({ "ref": a, "actor": "a" }));
    store.refuses("task.start", json!({ "ref": b, "actor": "b" }));
    assert_eq!(store.status(a), "active");
    store.after("start", b);
    assert_eq!(
        store.status(a),
        "pending",
        "a start without an actor stops a named clock"
    );
    store.call("task.start", json!({ "ref": a, "actor": "b" }));
    assert_eq!(
        store.status(b),
        "pending",
        "and a named one stops a clock without"
    );
}

#[test]
fn a_blocked_task_closes_only_by_force_and_every_end_can_be_reopened() {
    let store = Store::new();
    let (a, b) = (store.add(json!({})), store.add(json!({})));
    store.refuses(
        "task.modify",
        json!({ "ref": b, "set": { "status": "done" } }),
    );
    store.call("dependency.add", json!({ "ref": b, "depends_on": a }));
    store.refuses("task.done", json!({ "ref": b }));
    store.call("task.done", json!({ "ref": b, "force": true }));
    assert_eq!(store.status(b), "done");
    store.refuses("task.stop", json!({ "ref": b }));
    assert_eq!(store.after("reopen", b), "pending");
    assert_eq!(store.after("cancel", b), "cancelled");
    assert!(
        store.get(b)["completed"].is_null(),
        "a cancelled task was stamped"
    );
    assert_eq!(store.after("reopen", b), "pending");
}

/// Spending tokens leaves a task's revision alone; a change to it does not.
#[test]
fn a_revision_is_about_the_task_itself() {
    let store = Store::new();
    let id = store.add(json!({}));
    let rev = store.get(id)["_rev"].clone();
    store.call(
        "token.add",
        json!({ "ref": id, "tool": "t", "source": "self-report", "confidence": "low",
                "input_tokens": 1 }),
    );
    assert_eq!(store.get(id)["_rev"], rev);
    store.call("tag.add", json!({ "ref": id, "tags": ["x"] }));
    assert_ne!(store.get(id)["_rev"], rev);
}

#[test]
fn a_proposal_waits_for_triage() {
    let store = Store::new();
    let (id, held) = (
        store.add(json!({ "status": "triage" })),
        store.add(json!({ "status": "triage", "wait": FAR })),
    );
    let triage = |id: i64, action: &str| {
        store.call("task.triage", json!({ "ref": id, "action": action }));
        store.status(id)
    };
    store.refuses("task.start", json!({ "ref": id }));
    store.refuses("task.done", json!({ "ref": id }));
    assert_eq!(store.status(held), "triage", "no clock moves a proposal");
    assert_eq!(
        triage(held, "accept"),
        "backlog",
        "accepted where its dates say"
    );
    store.refuses("task.triage", json!({ "ref": held, "action": "accept" }));
    for (action, status) in [("accept", "pending"), ("decline", "cancelled")] {
        assert_eq!(triage(id, action), status);
        store.call("event.revert", json!({}));
        assert_eq!(store.status(id), "triage", "undo puts it back");
    }
    store.call(
        "task.triage",
        json!({ "ref": id, "action": "duplicate", "of": held }),
    );
    assert_eq!(store.status(id), "cancelled");
    assert_eq!(
        store.after("reopen", id),
        "triage",
        "a reopened proposal is one again"
    );
    store.after("cancel", id);
    store.call("event.revert", json!({}));
    assert_eq!(store.status(id), "triage");
}

/// A future date overrides `pending`, so nothing may say a move ends there.
#[test]
fn the_page_says_what_the_moves_show() {
    let prose = lifecycle();
    assert!(!LIFECYCLE.contains("> pending"), "an arrow ends in pending");
    assert!(!prose.contains("goes back to <code>pending</code>"));
    assert!(prose.contains("once neither"), "the two dates");
    assert!(
        prose.contains("names an <code>actor</code>"),
        "the two actors"
    );
}
