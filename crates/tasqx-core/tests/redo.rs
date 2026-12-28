//! D394: `redo` does again what the last `undo` took back.

mod common;

use common::{add, call, engine, ok};
use serde_json::{json, Value};
use tasqx_core::engine::UNDOABLE_OPS;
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

/// `undo --list` promises the redo, the redo makes the tasks as they were, and
/// an undo takes that back.
#[test]
fn every_undoable_operation_can_be_redone_and_undone_again() {
    let mut tried = Vec::new();
    for at in 0..calls(&stocked()).len() {
        let e = stocked();
        let (op, method, params) = calls(&e).swap_remove(at);
        tried.push(op);
        ok(&e, method, params);
        let after = seen(&e);
        undo(&e);
        let undone = seen(&e);
        assert_ne!(undone, after, "{op}");
        for _ in 0..2 {
            let listed = ok(&e, "event.steps", json!({ "limit": 1 }));
            assert_eq!(listed["steps"][0]["state"], "redoable", "{op}: {listed}");
            assert_eq!(seen(&e), undone, "{op}: asking changes nothing");
            assert_eq!(redo(&e)["op"], op);
            assert_eq!(seen(&e), after, "{op} redone");
            undo(&e);
            assert_eq!(seen(&e), undone, "{op} undone again");
        }
    }
    let missing = UNDOABLE_OPS.iter().filter(|op| !tried.contains(op));
    assert_eq!(missing.collect::<Vec<_>>(), Vec::<&&str>::new());
}

/// A call for each undoable operation, on what [`stocked`] holds.
fn calls(e: &Engine) -> Vec<(&'static str, &'static str, Value)> {
    let mut all = calls_on_the_task(e);
    all.extend(calls_on_the_other_tasks());
    all
}

fn calls_on_the_task(e: &Engine) -> Vec<(&'static str, &'static str, Value)> {
    let work = get(e, 1);
    let note = &work["annotations"][0]["id"];
    let check = &work["checks"][0]["id"];
    let mut right = count(7);
    right["correct"] = json!(true);
    let set = json!({ "due": "tomorrow", "estimate": "2h", "priority": "H" });
    let adjusted = json!({ "ref": 1, "delta": "30m", "reason": "forgot" });
    let finished = json!({ "ref": 1, "force": true, "checks_passed": [check],
                           "evidence": "seen", "annotation": "why" });
    let edited = json!({ "ref": 1, "annotation_id": note, "body": "new" });
    let moved = json!({ "ref": 1, "annotation_id": note, "to": 2 });
    let off = json!({ "ref": 1, "depends_on": 2 });
    let tags = |tags: Value| json!({ "ref": 1, "tags": tags });
    let more = json!({ "ref": 1, "body": "more" });
    vec![
        ("start", "task.start", json!({ "ref": 1, "holder": "me" })),
        ("done", "task.done", finished),
        ("cancel", "task.cancel", json!({ "ref": 1 })),
        ("modify", "task.modify", json!({ "ref": 1, "set": set })),
        ("tag.add", "tag.add", tags(json!(["x", "y"]))),
        ("tag.remove", "tag.remove", tags(json!(["old"]))),
        ("dependency.remove", "dependency.remove", off),
        ("annotation.add", "annotation.add", more),
        ("annotation.update", "annotation.update", edited),
        ("annotation.move", "annotation.move", moved),
        ("adjust_tracked", "task.adjust_tracked", adjusted),
        ("token.correct", "token.add", right),
    ]
}

fn calls_on_the_other_tasks() -> Vec<(&'static str, &'static str, Value)> {
    let made = json!({ "title": "new", "annotation": "n", "checks": ["c"] });
    let decline = json!({ "ref": 4, "action": "decline", "reason": "no" });
    let accept = json!({ "ref": 4, "action": "accept" });
    let changed = json!({
        "tasks": [{ "ref": 1 }, { "ref": 2 }],
        "changes": [
            { "method": "task.modify", "params": { "set": { "priority": "L" } } },
            { "method": "tag.add", "params": { "tags": ["many"] } },
        ],
    });
    let done = json!({ "method": "task.done", "params": { "force": true } });
    let closed = json!({ "tasks": [{ "ref": 1 }, { "ref": 3 }], "changes": [done] });
    vec![
        ("add", "task.add", made),
        ("stop", "task.stop", json!({ "ref": 3 })),
        ("cancel", "task.triage", decline),
        ("accept", "task.triage", accept),
        ("tag.add", "task.bulk", changed),
        ("done", "task.bulk", closed),
    ]
}

/// Four tasks: one with everything on it, its blocker, a running one and a
/// proposal.
fn stocked() -> Engine {
    let e = engine();
    let work = json!({
        "title": "work", "tags": ["old"], "checks": ["c"], "annotation": "first",
        "due": "2030-01-01", "recurrence": "weekly",
    });
    ok(&e, "task.add", work);
    add(&e, "blocker");
    add(&e, "running");
    ok(
        &e,
        "task.add",
        json!({ "title": "proposal", "status": "triage" }),
    );
    ok(&e, "dependency.add", json!({ "ref": 1, "depends_on": 2 }));
    ok(&e, "task.start", json!({ "ref": 3 }));
    ok(&e, "token.add", count(9));
    e
}

fn count(input: i64) -> Value {
    json!({ "ref": 1, "input_tokens": input, "tool": "t", "source": "self-report",
            "confidence": "low" })
}

/// What the tasks say, without their ids and times: a next occurrence and a note
/// that come back are new ones.
fn seen(e: &Engine) -> Vec<Value> {
    let part = |rows: &Value, keys: &[&str]| -> Vec<Value> {
        let rows = rows.as_array().into_iter().flatten();
        let of = |row: &Value| keys.iter().map(|key| row[*key].clone()).collect();
        rows.map(of).collect()
    };
    let one = |t: Value| {
        let plain = "title status due estimate priority tags".split(' ');
        let mut out: Vec<Value> = plain.map(|key| t[key].clone()).collect();
        // The timer of #3 runs, or ran while this test did.
        if t["short_id"] != 3 && t["status"] != "active" {
            out.push(t["tracked"].clone());
        }
        out.extend(part(&t["checks"], &["state", "evidence"]));
        out.extend(part(&t["annotations"], &["body"]));
        out.extend(part(&t["tokens"], &["input_tokens", "source"]));
        out.push(json!(t["depends_on"].as_array().map(Vec::len)));
        json!(out)
    };
    let tasks = (1..=9).filter_map(|n| call(e, "task.get", json!({ "ref": n })).ok());
    tasks.map(one).collect()
}
