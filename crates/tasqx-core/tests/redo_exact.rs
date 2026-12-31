//! D394: `redo` repeats a step exactly, or says why not and writes nothing.

mod common;

use common::{add, call, engine, ok};
use serde_json::{json, Value};
use tasqx_core::{handle_envelope, Engine};

fn undo(e: &Engine) {
    ok(e, "event.revert", json!({}));
}

fn redo(e: &Engine) -> Value {
    ok(e, "event.redo", json!({}))
}

fn get(e: &Engine, n: i64) -> Value {
    ok(e, "task.get", json!({ "ref": n }))
}

fn as_agent(e: &Engine, method: &str, params: Value) {
    let call = json!({ "tasqx": "1", "method": method, "params": params, "actor": "bot" });
    let answer = handle_envelope(e, &call.to_string());
    assert_eq!(answer["ok"], true, "{answer}");
}

fn sql(e: &Engine, sql: &str) {
    e.conn().execute_batch(sql).expect(sql);
}

/// Every row of the tables that a redo can write to.
fn stored(e: &Engine) -> Vec<String> {
    let tables = [
        "tasks",
        "events",
        "steps",
        "annotations",
        "undone_notes",
        "checks",
        "task_tags",
        "dependencies",
        "token_usage",
    ];
    let rows_of = |table: &&str| -> Vec<String> {
        let mut all = e
            .conn()
            .prepare(&format!("SELECT * FROM {table}"))
            .expect(table);
        let width = all.column_count();
        let row = |r: &rusqlite::Row| {
            let cells = (0..width).map(|i| r.get_ref(i).map(|cell| format!("{cell:?}")));
            Ok(format!(
                "{table} {}",
                cells.collect::<Result<Vec<_>, _>>()?.join("|")
            ))
        };
        all.query_map([], row)
            .unwrap()
            .map(Result::unwrap)
            .collect()
    };
    tables.iter().flat_map(rows_of).collect()
}

/// `redo` and `undo --list` refuse with the same words, which have each of
/// `parts` in them, and nothing in the store is another.
fn refuses(e: &Engine, parts: &[&str]) {
    let before = stored(e);
    let listed = ok(e, "event.steps", json!({}));
    let error = call(e, "event.redo", json!({})).expect_err("refused");
    assert_eq!(stored(e), before, "{}", error.message);
    assert_eq!(listed["redo"], Value::Null, "{listed}");
    let mut steps = listed["steps"].as_array().unwrap().iter();
    assert!(steps.any(|row| row["why"] == error.message), "{listed}");
    for part in parts {
        assert!(error.message.contains(part), "{part}: {}", error.message);
    }
}

fn bulk(refs: &[i64], changes: Value) -> Value {
    let tasks: Vec<Value> = refs.iter().map(|n| json!({ "ref": n })).collect();
    json!({ "tasks": tasks, "changes": changes })
}

fn tag(tags: &[&str]) -> Value {
    json!([{ "method": "tag.add", "params": { "tags": tags } }])
}

#[test]
fn a_change_on_a_note_that_came_back_under_a_new_id_is_refused() {
    let e = engine();
    add(&e, "paint");
    ok(&e, "annotation.add", json!({ "ref": 1, "body": "one" }));
    let id = get(&e, 1)["annotations"][0]["id"].clone();
    let edit = json!({ "ref": 1, "annotation_id": id, "body": "two" });
    ok(&e, "annotation.update", edit);
    undo(&e);
    undo(&e);
    redo(&e);
    let before = stored(&e);
    let error = call(&e, "event.redo", json!({})).expect_err("refused");
    assert_eq!(stored(&e), before);
    let why = error.message;
    assert!(
        why.contains("a note a new id") && why.contains("#1"),
        "{why}"
    );
}

#[test]
fn a_change_on_a_next_task_that_came_back_under_a_new_id_is_refused() {
    let e = engine();
    let weekly = json!({ "title": "water", "due": "2030-01-01", "recurrence": "weekly" });
    ok(&e, "task.add", weekly);
    ok(&e, "task.done", json!({ "ref": 1 }));
    let next = ok(&e, "task.list", json!({ "filter": "status:pending" }));
    let next = next["tasks"][0]["short_id"].clone();
    ok(&e, "tag.add", json!({ "ref": next, "tags": ["x"] }));
    undo(&e);
    undo(&e);
    redo(&e);
    let before = stored(&e);
    let error = call(&e, "event.redo", json!({})).expect_err("refused");
    assert_eq!(stored(&e), before);
    assert!(
        error.message.contains("a next task a new id"),
        "{}",
        error.message
    );
}

#[test]
fn a_completion_that_passed_checks_is_refused() {
    let e = engine();
    ok(
        &e,
        "task.add",
        json!({ "title": "paint", "checks": ["dry"] }),
    );
    let check = get(&e, 1)["checks"][0]["id"].clone();
    let done = json!({ "ref": 1, "checks_passed": [check], "evidence": "touched it" });
    ok(&e, "task.done", done);
    undo(&e);
    refuses(&e, &["#1 paint", "passed checks"]);
    let kept = "SELECT COUNT(*) FROM undone_notes";
    let kept: i64 = e.conn().query_row(kept, [], |r| r.get(0)).unwrap();
    assert_eq!(kept, 0, "undo keeps the text of notes only");
}

fn both_have_it() -> Engine {
    let e = engine();
    for title in ["a", "b"] {
        ok(&e, "task.add", json!({ "title": title, "tags": ["old"] }));
    }
    e
}

/// What each task really got counts, not what was asked for.
#[test]
fn a_bulk_change_gives_each_task_the_tags_that_were_new_on_it() {
    let e = both_have_it();
    ok(&e, "task.bulk", bulk(&[1, 2], tag(&["old", "new"])));
    undo(&e);
    for n in [1, 2] {
        as_agent(&e, "tag.remove", json!({ "ref": n, "tags": ["old"] }));
    }
    redo(&e);
    for n in [1, 2] {
        assert_eq!(
            get(&e, n)["tags"],
            json!(["new"]),
            "`old` was not added then"
        );
    }

    for tags in [&["old", "new"][..], &["old"]] {
        let e = both_have_it();
        add(&e, "c");
        ok(&e, "task.bulk", bulk(&[1, 3], tag(tags)));
        let was = [1, 3].map(|n| get(&e, n)["tags"].clone());
        undo(&e);
        redo(&e);
        assert_eq!([1, 3].map(|n| get(&e, n)["tags"].clone()), was);
        // The tag that #1 had before the step is not of the step.
        undo(&e);
        assert_eq!(get(&e, 1)["tags"], json!(["old"]));
        assert_eq!(get(&e, 3)["tags"], json!([]));
    }
}

/// Each task gets its own tags, and is still held to them.
#[test]
fn a_task_whose_tags_changed_since_is_refused() {
    let add_old = |e: &Engine| {
        add(e, "c");
        ok(e, "task.bulk", bulk(&[1, 3], tag(&["old"])));
        undo(e);
    };
    // It would get `old` from the step now.
    let e = both_have_it();
    add_old(&e);
    as_agent(&e, "tag.remove", json!({ "ref": 1, "tags": ["old"] }));
    refuses(&e, &["#1", "come out differently"]);
    // It has `old` from somebody else now.
    let e = both_have_it();
    add_old(&e);
    as_agent(&e, "tag.add", json!({ "ref": 3, "tags": ["old"] }));
    refuses(&e, &["#3"]);
}

#[test]
fn a_step_that_differs_in_anything_else_is_refused() {
    let e = both_have_it();
    let low = json!([{ "method": "task.modify", "params": { "set": { "priority": "L" } } }]);
    ok(&e, "task.bulk", bulk(&[1, 2], low));
    undo(&e);
    sql(
        &e,
        "UPDATE events SET payload = json_set(payload, '$.after.priority', 'H') \
         WHERE op = 'modify' AND entity_id = (SELECT id FROM tasks WHERE short_id = 2)",
    );
    refuses(&e, &["all of its tasks in the same way"]);
}

/// Somebody began a timer under your name since, on a task that the step did not
/// touch. The `start` would stop that one too.
#[test]
fn a_start_that_would_stop_another_timer_is_refused() {
    let e = engine();
    for title in ["a", "b", "c"] {
        add(&e, title);
    }
    ok(&e, "task.start", json!({ "ref": 2, "holder": "me" }));
    ok(&e, "task.start", json!({ "ref": 1, "holder": "me" }));
    undo(&e);
    as_agent(
        &e,
        "task.start",
        json!({ "ref": 3, "holder": "me", "keep": true }),
    );
    refuses(&e, &["`stop` on #3", "which the step did not do"]);
}

/// Whoever has the claim may finish the task, and that ends the claim. A redo
/// does not do that, not even theirs.
#[test]
fn nothing_that_ends_a_claim_is_redone() {
    let bulk_of = |method: &str| bulk(&[1, 2], json!([{ "method": method, "params": {} }]));
    let status = json!({ "ref": 1, "set": { "status": "cancelled" } });
    let decline = json!({ "ref": 1, "action": "decline", "reason": "no" });
    for (from, method, params) in [
        ("pending", "task.done", json!({ "ref": 1 })),
        ("pending", "task.cancel", json!({ "ref": 1 })),
        ("pending", "task.modify", status),
        ("triage", "task.triage", decline),
        ("pending", "task.bulk", bulk_of("task.done")),
        ("pending", "task.bulk", bulk_of("task.cancel")),
        ("pending", "task.start", json!({ "ref": 1 })),
    ] {
        let e = engine();
        ok(&e, "task.add", json!({ "title": "a", "status": from }));
        add(&e, "b");
        as_agent(&e, method, params);
        as_agent(&e, "event.revert", json!({}));
        // It has the claim since before the step, and the undo gave it back.
        sql(
            &e,
            "UPDATE tasks SET claimed_by = 'bot', claim_expires = '2999-01-01T00:00:00Z' \
             WHERE short_id = 1",
        );
        let before = stored(&e);
        let call = json!({ "tasqx": "1", "method": "event.redo", "actor": "bot" });
        let why = handle_envelope(&e, &call.to_string())["error"]["message"].to_string();
        assert!(why.contains("#1 is claimed by bot"), "{method}: {why}");
        assert_eq!(stored(&e), before, "{method}");
    }
}

#[test]
fn a_modify_sets_tracked_again_and_refuses_what_the_log_does_not_say() {
    let e = engine();
    add(&e, "a");
    let set = json!({ "tracked": "1h", "priority": "H" });
    ok(&e, "task.modify", json!({ "ref": 1, "set": set }));
    undo(&e);
    redo(&e);
    let task = get(&e, 1);
    assert_eq!(
        (&task["tracked"], &task["priority"]),
        (&json!("PT1H"), &json!("H"))
    );
    undo(&e);
    sql(
        &e,
        "UPDATE events SET payload = json_set(payload, '$.colour', 'red') WHERE op = 'modify'",
    );
    refuses(&e, &["#1 a", "what it set `colour` to"]);
}

/// The log is of a newer tasqx, or a handler writes something new: what does not
/// come out the same is not kept.
#[test]
fn a_redo_that_comes_out_differently_is_refused() {
    let e = engine();
    add(&e, "a");
    ok(
        &e,
        "task.adjust_tracked",
        json!({ "ref": 1, "delta": "30m", "reason": "forgot" }),
    );
    undo(&e);
    sql(&e, "UPDATE events SET payload = json_set(payload, '$.colour', 'red') WHERE op = 'adjust_tracked'");
    refuses(
        &e,
        &["`adjust_tracked` on #1", "would come out differently"],
    );
}

/// The id of an imported task can read as the number of another one.
#[test]
fn a_task_is_found_by_its_id_alone() {
    let e = engine();
    add(&e, "a");
    add(&e, "b");
    ok(&e, "tag.add", json!({ "ref": 1, "tags": ["x"] }));
    ok(&e, "dependency.add", json!({ "ref": 1, "depends_on": 2 }));
    ok(
        &e,
        "dependency.remove",
        json!({ "ref": 1, "depends_on": 2 }),
    );
    sql(&e, "PRAGMA foreign_keys = OFF;
        UPDATE events SET entity_id = '2' WHERE entity_id = (SELECT id FROM tasks WHERE short_id = 1);
        UPDATE task_tags SET task_id = '2' WHERE task_id = (SELECT id FROM tasks WHERE short_id = 1);
        UPDATE tasks SET id = '2' WHERE short_id = 1;
        UPDATE events SET payload = replace(payload, (SELECT id FROM tasks WHERE short_id = 2), '1');
        UPDATE tasks SET id = '1' WHERE short_id = 2;
        PRAGMA foreign_keys = ON;");
    undo(&e);
    redo(&e);
    undo(&e);
    sql(
        &e,
        "PRAGMA foreign_keys = OFF; DELETE FROM tasks WHERE short_id = 2",
    );
    refuses(&e, &["#1 a", "a task it changed is gone"]);
}

/// The desktop app has the engine in its own process, so not every call comes in
/// by `dispatch`.
#[test]
fn a_direct_call_keeps_no_rehearsal_and_numbers_the_redo() {
    let e = engine();
    add(&e, "a");
    ok(&e, "tag.add", json!({ "ref": 1, "tags": ["x"] }));
    undo(&e);
    let before = stored(&e);
    let listed = e.event_steps(&json!({})).unwrap();
    assert_eq!(listed["steps"][0]["state"], "redoable");
    assert_eq!(stored(&e), before);
    let redone = e.event_redo().unwrap();
    assert_eq!((&redone["step"], &redone["redone"]), (&json!(4), &json!(2)));
    let changed = &redone["events"][0]["entity_id"];
    assert_eq!(&redone["tasks"][0]["id"], changed, "names it");
    assert_eq!(get(&e, 1)["tags"], json!(["x"]));
    assert!(e.event_redo().is_err(), "once");
}

/// Whoever opened the task again, or finished it, decided what it is. A sync has
/// no step.
#[test]
fn an_add_that_somebody_else_took_up_is_refused() {
    for (finish, synced) in [(false, false), (true, false), (false, true), (true, true)] {
        let e = engine();
        add(&e, "a");
        undo(&e);
        as_agent(&e, "task.reopen", json!({ "ref": 1 }));
        if finish {
            as_agent(&e, "task.done", json!({ "ref": 1 }));
        }
        if synced {
            sql(
                &e,
                "UPDATE events SET step = NULL WHERE op IN ('reopen', 'done')",
            );
        }
        let op = if finish { "`done`" } else { "`reopen`" };
        refuses(&e, &["on #1", op]);
    }
    let e = engine();
    add(&e, "a");
    undo(&e);
    as_agent(&e, "annotation.add", json!({ "ref": 1, "body": "too bad" }));
    redo(&e);
    assert_eq!(get(&e, 1)["status"], "pending", "a note is no obstacle");
}

#[test]
fn a_bulk_cancel_of_proposals_is_redone() {
    let e = engine();
    for title in ["a", "b"] {
        ok(
            &e,
            "task.add",
            json!({ "title": title, "status": "triage" }),
        );
    }
    let cancel = json!([{ "method": "task.cancel", "params": {} }]);
    ok(&e, "task.bulk", bulk(&[1, 2], cancel));
    undo(&e);
    assert_eq!(get(&e, 2)["status"], "triage");
    redo(&e);
    for n in [1, 2] {
        assert_eq!(get(&e, n)["status"], "cancelled");
    }
}

/// The next task copies what this one is now.
#[test]
fn a_completion_whose_next_task_would_be_another_is_refused() {
    let e = engine();
    let weekly = json!({ "title": "water", "due": "2030-01-01", "recurrence": "weekly" });
    ok(&e, "task.add", weekly);
    ok(&e, "task.done", json!({ "ref": 1 }));
    undo(&e);
    let monthly = json!({ "ref": 1, "set": { "recurrence": "monthly" } });
    as_agent(&e, "task.modify", monthly);
    refuses(&e, &["`done` on #1", "would come out differently"]);
}

/// Declined and opened again, a proposal is a proposal; accepted work is not one.
#[test]
fn an_add_that_would_come_back_as_a_proposal_is_refused() {
    let e = engine();
    add(&e, "a");
    undo(&e);
    let left = "UPDATE events SET payload = json_set(payload, '$.from', 'triage') \
                WHERE op = 'cancel'";
    sql(&e, left);
    refuses(&e, &["on #1", "would come out differently"]);
}

/// Only the time of a clock may be another, not a total that somebody gave.
#[test]
fn a_tracked_total_has_to_come_out_the_same() {
    let e = engine();
    add(&e, "a");
    let set = json!({ "ref": 1, "set": { "tracked": "1h" } });
    ok(&e, "task.modify", set);
    undo(&e);
    let less = "UPDATE events SET payload = json_set(payload, '$.after.tracked_seconds', 60) \
                WHERE op = 'modify'";
    sql(&e, less);
    refuses(&e, &["`modify` on #1", "would come out differently"]);
}

/// The redo of one step is what the next one stands on: a task that waits is
/// stored under another name then, and a clock began at another time.
#[test]
fn a_whole_row_of_steps_comes_back() {
    let e = engine();
    let steps = [
        ("task.add", json!({ "title": "a", "wait": "2099-01-01" })),
        ("task.cancel", json!({ "ref": 1 })),
        ("task.add", json!({ "title": "b" })),
        ("task.start", json!({ "ref": 2 })),
        ("task.stop", json!({ "ref": 2 })),
        ("task.start", json!({ "ref": 2 })),
        (
            "task.modify",
            json!({ "ref": 2, "set": { "status": "cancelled" } }),
        ),
    ];
    for (method, params) in &steps {
        ok(&e, method, params.clone());
    }
    for _ in 0..2 {
        steps.iter().for_each(|_| undo(&e));
        for _ in &steps {
            redo(&e);
        }
        for n in [1, 2] {
            assert_eq!(get(&e, n)["status"], "cancelled");
        }
    }
}
