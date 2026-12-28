//! D392: `undo` of an `add` cancels the task.

mod common;

use common::{add, call, engine, ok};
use serde_json::{json, Value};
use tasqx_core::{handle_envelope, ApiError, Engine};

fn undo(e: &Engine) -> Result<Value, ApiError> {
    call(e, "event.revert", json!({}))
}

/// Why `undo` refuses, after a check that `undo --list` says the same.
fn refused(e: &Engine, step: i64) -> String {
    let listed = ok(e, "event.steps", json!({}));
    let mut rows = listed["steps"].as_array().expect("steps").iter();
    let row = rows.find(|row| row["step"] == step).expect("the step");
    assert_eq!(row["state"], "refused", "{row}");
    let error = call(e, "event.revert", json!({ "step": step })).expect_err("refused");
    error.message
}

fn as_agent(e: &Engine, method: &str, params: Value) {
    let call = json!({ "tasqx": "1", "method": method, "params": params, "actor": "bot" });
    let answer = handle_envelope(e, &call.to_string());
    assert_eq!(answer["ok"], true, "{answer}");
}

fn last(e: &Engine) -> i64 {
    let steps = ok(e, "event.steps", json!({ "limit": 1 }));
    steps["steps"][0]["step"].as_i64().expect("a step")
}

fn get(e: &Engine, n: i64) -> Value {
    ok(e, "task.get", json!({ "ref": n }))
}

/// The whole call is one change, and a `reopen` gives the task back with all it
/// was made with.
#[test]
fn an_undone_add_is_cancelled_and_a_reopen_gives_it_back_whole() {
    let e = engine();
    add(&e, "blocker");
    let whole = json!({
        "title": "a mistake", "tags": ["x"], "checks": ["even coat"], "depends_on": [1],
        "annotation": "why it was made",
    });
    ok(&e, "task.add", whole);
    let before = get(&e, 2);
    let listed = ok(&e, "event.steps", json!({ "limit": 1 }));
    assert_eq!(listed["steps"][0]["state"], "undoable", "{listed}");
    let answer = undo(&e).expect("the add");
    assert_eq!(answer["changes"].as_array().map(Vec::len), Some(1));
    assert_eq!(answer["restored"], json!({ "status": "cancelled" }));
    assert_eq!(get(&e, 2)["status"], "cancelled");
    let next = ok(&e, "task.add", json!({ "title": "next" }));
    assert_eq!(next["short_id"], 3, "the number is not given out again");

    ok(&e, "task.reopen", json!({ "ref": 2 }));
    let after = get(&e, 2);
    for kept in "status tags checks depends_on annotations project".split(' ') {
        assert_eq!(after[kept], before[kept], "{kept}");
    }
    assert_eq!(after["annotations"][0]["body"], "why it was made");
}

/// Your own later step comes first; what an agent wrote on the task stays on it.
#[test]
fn an_add_waits_for_your_own_later_step_and_not_for_a_note_of_an_agent() {
    let e = engine();
    add(&e, "one");
    let added = last(&e);
    ok(&e, "tag.add", json!({ "ref": 1, "tags": ["x"] }));
    let tagged = last(&e);
    let why = refused(&e, added);
    assert!(
        why.contains(&format!("step {tagged}")) && why.contains("#1"),
        "{why}"
    );
    undo(&e).expect("the tag");
    as_agent(
        &e,
        "annotation.add",
        json!({ "ref": 1, "body": "read this" }),
    );
    undo(&e).expect("the add");
    let task = get(&e, 1);
    assert_eq!(task["status"], "cancelled");
    assert_eq!(task["annotations"][0]["body"], "read this");
}

/// Tokens that you counted yourself are such a step too: the task did cost them.
#[test]
fn an_add_waits_for_your_own_token_count() {
    let e = engine();
    add(&e, "one");
    let added = last(&e);
    let mut count = json!({ "ref": 1, "input_tokens": 9, "tool": "t", "confidence": "low" });
    count["source"] = json!("self-report");
    ok(&e, "token.add", count);
    let why = refused(&e, added);
    assert!(why.contains("`token.add`"), "{why}");
}

/// A cancel would be wrong while somebody else works on the task, claims it,
/// took it out of triage, or waits on it. What is named can be taken back.
#[test]
fn an_add_that_somebody_else_counts_on_is_refused() {
    let by_bot: [(&str, Value, &str); 4] = [
        ("task.start", json!({ "ref": 1 }), "bot's clock"),
        ("task.claim", json!({ "ref": 1 }), "claimed by bot"),
        (
            "task.triage",
            json!({ "action": "accept", "ref": 1 }),
            "accepted",
        ),
        ("task.cancel", json!({ "ref": 1 }), "cancelled"),
    ];
    for (method, params, says) in by_bot {
        let e = engine();
        let triage = method == "task.triage";
        let status = if triage { "triage" } else { "pending" };
        ok(&e, "task.add", json!({ "title": "one", "status": status }));
        let added = last(&e);
        let mut params = params;
        if !triage {
            params["actor"] = json!("bot");
        }
        as_agent(&e, method, params);
        let why = refused(&e, added);
        assert!(why.contains(says) && why.contains("#1"), "{method}: {why}");
    }

    let e = engine();
    add(&e, "one");
    let added = last(&e);
    add(&e, "two");
    ok(&e, "dependency.add", json!({ "ref": 2, "depends_on": 1 }));
    let why = refused(&e, added);
    assert!(why.contains("`tasqx undep 2 1`"), "{why}");
    ok(
        &e,
        "dependency.remove",
        json!({ "ref": 2, "depends_on": 1 }),
    );
    call(&e, "event.revert", json!({ "step": added })).expect("nothing waits on it");
}

/// The task was a mistake, so nobody closed work.
#[test]
fn an_undone_add_is_no_closed_task_in_a_report() {
    let e = engine();
    add(&e, "one");
    undo(&e).expect("the add");
    let outcomes = ok(&e, "report.outcomes", json!({}));
    assert_eq!(outcomes["groups"], json!([]), "{outcomes}");
    ok(&e, "task.reopen", json!({ "ref": 1 }));
    ok(&e, "task.cancel", json!({ "ref": 1 }));
    let outcomes = ok(&e, "report.outcomes", json!({}));
    assert_eq!(outcomes["groups"][0]["closed"], 1, "{outcomes}");
}
