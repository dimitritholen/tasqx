//! D394: `redo` does again what the last `undo` took back.

mod common;

use common::{add, call, engine, ok};
use serde_json::{json, Value};
use tasqx_core::{handle_envelope, Engine};

fn undo(e: &Engine) -> Value {
    ok(e, "event.revert", json!({}))
}

fn redo(e: &Engine) -> Value {
    ok(e, "event.redo", json!({}))
}

/// Why `redo` refuses, and that it wrote nothing.
fn refused(e: &Engine) -> String {
    let before = ok(e, "event.steps", json!({}));
    let error = call(e, "event.redo", json!({})).expect_err("refused");
    assert_eq!(ok(e, "event.steps", json!({})), before);
    error.message
}

fn get(e: &Engine, n: i64) -> Value {
    ok(e, "task.get", json!({ "ref": n }))
}

fn as_agent(e: &Engine, method: &str, params: Value) {
    let call = json!({ "tasqx": "1", "method": method, "params": params, "actor": "bot" });
    let answer = handle_envelope(e, &call.to_string());
    assert_eq!(answer["ok"], true, "{answer}");
}

fn retitle(e: &Engine, title: &str) {
    ok(
        e,
        "task.modify",
        json!({ "ref": 1, "set": { "title": title } }),
    );
}

/// One, two and three undos come back in the order the work was done, and go
/// again with `undo`.
#[test]
fn redo_brings_back_what_was_undone_in_the_order_it_was_done() {
    let titles = ["a", "b", "c", "d"];
    for undos in 1..=3 {
        let e = engine();
        add(&e, titles[0]);
        titles[1..].iter().for_each(|title| retitle(&e, title));
        for _round in 0..2 {
            for back in 1..=undos {
                undo(&e);
                assert_eq!(get(&e, 1)["title"], titles[3 - back]);
            }
            for title in &titles[4 - undos..] {
                redo(&e);
                assert_eq!(get(&e, 1)["title"], *title);
            }
            assert!(refused(&e).contains("every undo of yours is redone"));
        }
    }
}

/// Your own new change ends it, and an undo of that change is the next to redo.
#[test]
fn a_new_change_of_your_own_ends_the_redo() {
    let e = engine();
    add(&e, "a");
    assert!(refused(&e).contains("it is no undo"));
    retitle(&e, "b");
    undo(&e);
    add(&e, "other");
    let steps = ok(&e, "event.steps", json!({ "limit": 1 }));
    let why = refused(&e);
    let newest = format!("step {} is your newest change", steps["steps"][0]["step"]);
    assert!(why.contains(&newest), "{why}");
    undo(&e);
    redo(&e);
    assert_eq!(get(&e, 2)["status"], "pending");
    assert_eq!(get(&e, 1)["title"], "a");
}

/// Somebody else's work does not end it, unless it is on the same field.
#[test]
fn a_change_of_somebody_else_stands_in_the_way_on_the_same_field_only() {
    let e = engine();
    add(&e, "a");
    let change = |e: &Engine, set: Value| {
        as_agent(e, "task.modify", json!({ "ref": 1, "set": set }));
    };
    retitle(&e, "b");
    undo(&e);
    change(&e, json!({ "priority": "H" }));
    redo(&e);
    assert_eq!(get(&e, 1)["title"], "b");
    undo(&e);
    change(&e, json!({ "title": "of the bot" }));
    let why = refused(&e);
    assert!(why.contains("by bot,") && why.contains("#1"), "{why}");
    let listed = ok(&e, "event.steps", json!({}));
    assert!(listed["redo"].is_null(), "{listed}");
    assert_eq!(get(&e, 1)["title"], "of the bot");
}

/// A redone completion ends now, and counts the time since its start once.
#[test]
fn a_redone_completion_counts_its_time_once() {
    let e = engine();
    add(&e, "a");
    ok(&e, "task.start", json!({ "ref": 1 }));
    std::thread::sleep(std::time::Duration::from_millis(2100));
    let done = ok(&e, "task.done", json!({ "ref": 1 }))["completed"].clone();
    undo(&e);
    redo(&e);
    assert_ne!(get(&e, 1)["completed"], done);
    let tracked = get(&e, 1)["tracked"].clone();
    assert!(
        ["PT2S", "PT3S"].contains(&tracked.as_str().unwrap()),
        "{tracked}"
    );
    let since =
        json!({ "since": "2020-01-01", "group_by": "project", "metrics": ["tracked_total"] });
    let summary = ok(&e, "report.summary", since);
    assert_eq!(summary["groups"][0]["tracked_total"], tracked);
}

/// The text goes where the note goes: no copy of it outlives the new note, so
/// removing that one for good removes the text.
#[test]
fn a_redone_note_leaves_no_copy_of_its_text() {
    let e = engine();
    add(&e, "a");
    ok(&e, "annotation.add", json!({ "ref": 1, "body": "secret" }));
    let kept = || -> i64 {
        let sql = "SELECT COUNT(*) FROM undone_notes";
        e.conn().query_row(sql, [], |r| r.get(0)).unwrap()
    };
    let old = get(&e, 1)["annotations"][0]["id"].clone();
    undo(&e);
    ok(&e, "event.steps", json!({}));
    assert_eq!(kept(), 1, "asking whether it goes keeps the text");
    redo(&e);
    let new = get(&e, 1)["annotations"][0].clone();
    assert_eq!(new["body"], "secret");
    assert_ne!(
        new["id"], old,
        "the other computer keeps the old id removed"
    );
    assert_eq!(kept(), 0);
}

/// Removed for good, there is nothing to bring back.
#[test]
fn a_note_whose_text_is_gone_is_refused() {
    let e = engine();
    add(&e, "a");
    ok(&e, "annotation.add", json!({ "ref": 1, "body": "secret" }));
    let id = get(&e, 1)["annotations"][0]["id"].clone();
    undo(&e);
    as_agent(
        &e,
        "annotation.remove",
        json!({ "ref": 1, "annotation_id": id }),
    );
    let why = refused(&e);
    assert!(
        why.contains("`annotation.remove`") && why.contains("#1"),
        "{why}"
    );
}

/// No undo and no redo changes a claim, and starting under one may renew it
/// (D392).
#[test]
fn a_start_on_a_claimed_task_is_refused() {
    let e = engine();
    add(&e, "a");
    ok(&e, "task.start", json!({ "ref": 1 }));
    undo(&e);
    as_agent(&e, "task.claim", json!({ "ref": 1, "actor": "bot" }));
    let why = refused(&e);
    assert!(why.contains("`claim`") && why.contains("#1"), "{why}");

    let e = engine();
    add(&e, "a");
    let held = json!({ "ref": 1, "actor": "bot", "lease": "4h" });
    ok(&e, "task.claim", held);
    ok(&e, "task.start", json!({ "ref": 1, "actor": "bot" }));
    undo(&e);
    let why = refused(&e);
    assert!(
        why.contains("claimed by bot") && why.contains("#1"),
        "{why}"
    );
}
