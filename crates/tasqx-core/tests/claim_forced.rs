//! D376: a refusal over a claim names the holder as data, and a start can be
//! forced past a claim, which ends it.

mod common;

use common::{add, call, engine};
use serde_json::{json, Value};
use tasqx_core::{ApiError, Engine, ErrorCode};

fn claimed(e: &Engine, by: &str) -> i64 {
    let t = add(e, "theirs");
    call(e, "task.claim", json!({ "ref": t, "actor": by })).expect("claim");
    t
}

fn get(e: &Engine, r: i64) -> Value {
    call(e, "task.get", json!({ "ref": r })).expect("task.get")
}

fn ops(e: &Engine, r: i64) -> Vec<Value> {
    call(e, "event.list", json!({ "ref": r })).expect("event.list")["events"]
        .as_array()
        .expect("events")
        .clone()
}

fn assert_names_the_claim(err: &ApiError, task: &Value) {
    assert_eq!(err.code, ErrorCode::Conflict);
    let data = err.data.as_ref().expect("the claim as data");
    assert_eq!(data["claimed_by"], "builder-2", "{data}");
    assert_eq!(data["claim_expires"], task["claim_expires"], "{data}");
}

#[test]
fn a_refusal_over_a_claim_says_whose_it_is_as_data() {
    let e = engine();
    let t = claimed(&e, "builder-2");
    for method in ["task.start", "task.done", "task.cancel", "task.claim"] {
        let err = call(&e, method, json!({ "ref": t })).expect_err(method);
        assert_names_the_claim(&err, &get(&e, t));
    }
    call(&e, "task.start", json!({ "ref": t, "actor": "builder-2" })).expect("start");
    let err = call(&e, "task.stop", json!({ "ref": t })).expect_err("task.stop");
    assert_names_the_claim(&err, &get(&e, t));
}

#[test]
fn a_forced_start_ends_the_claim_in_one_step_and_logs_whose_it_was() {
    let e = engine();
    let t = claimed(&e, "builder-2");
    let rev = get(&e, t)["_rev"].as_i64().expect("rev");
    call(
        &e,
        "task.start",
        json!({ "ref": t, "force_claim": true, "expected_rev": rev }),
    )
    .expect("forced start");
    let task = get(&e, t);
    assert_eq!(task["status"], "active");
    assert_eq!(task["claimed_by"], Value::Null);
    assert_eq!(task["_rev"], rev + 1, "one write, one rev");
    let release = ops(&e, t)
        .into_iter()
        .find(|ev| ev["op"] == "release")
        .expect("a release event");
    assert_eq!(release["payload"]["holder"], "builder-2", "{release}");
    assert_eq!(release["payload"]["claim_forced"], "builder-2", "{release}");
    // The clock and the task are the starter's now.
    call(&e, "task.stop", json!({ "ref": t })).expect("stop");
}

#[test]
fn a_forced_start_that_is_refused_leaves_the_claim() {
    let e = engine();
    let t = claimed(&e, "builder-2");
    let stale = json!({ "ref": t, "force_claim": true, "expected_rev": 1 });
    let err = call(&e, "task.start", stale).expect_err("stale revision");
    assert!(err.data.expect("data")["current"].is_i64());
    assert_eq!(get(&e, t)["claimed_by"], "builder-2");

    call(
        &e,
        "task.modify",
        json!({ "ref": t, "set": { "wait": "in 5 days" } }),
    )
    .expect("park");
    assert_eq!(get(&e, t)["status"], "backlog");
    call(&e, "task.start", json!({ "ref": t, "force_claim": true })).expect_err("backlog");
    assert_eq!(get(&e, t)["claimed_by"], "builder-2");
}

#[test]
fn a_forced_start_can_claim_the_task_for_the_starter() {
    let e = engine();
    let t = claimed(&e, "builder-2");
    let p = json!({ "ref": t, "actor": "builder-3", "claim": true, "force_claim": true });
    call(&e, "task.start", p).expect("take over");
    assert_eq!(get(&e, t)["claimed_by"], "builder-3");
}

/// A start of what already runs writes nothing (D236), forced or not.
#[test]
fn a_forced_start_of_a_running_task_takes_no_claim() {
    let e = engine();
    let t = claimed(&e, "builder-2");
    call(&e, "task.start", json!({ "ref": t, "actor": "builder-2" })).expect("start");
    let before = get(&e, t);
    let out = call(&e, "task.start", json!({ "ref": t, "force_claim": true })).expect("no-op");
    assert_eq!(out["already_running"], true, "{out}");
    let after = get(&e, t);
    assert_eq!(after["claimed_by"], "builder-2");
    assert_eq!(after["_rev"], before["_rev"]);
}
