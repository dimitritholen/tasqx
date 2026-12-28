//! D391: `undo` takes back a whole step, one after the other, or a named one.

mod common;

use common::{add, call, engine, ok};
use serde_json::{json, Value};
use tasqx_core::{handle_envelope, ApiError, Engine};

fn undo(e: &Engine, params: Value) -> Result<Value, ApiError> {
    call(e, "event.revert", params)
}

fn as_agent(e: &Engine, method: &str, params: Value) -> Value {
    let call = json!({ "tasqx": "1", "method": method, "params": params, "actor": "bot" });
    let mut answer = handle_envelope(e, &call.to_string());
    assert_eq!(answer["ok"], true, "{answer}");
    answer["result"].take()
}

fn agent_sets(e: &Engine, a: i64, fields: Value) -> i64 {
    as_agent(e, "task.modify", json!({ "ref": a, "set": fields }));
    last(e)
}

fn set(e: &Engine, a: i64, fields: Value) -> i64 {
    ok(e, "task.modify", json!({ "ref": a, "set": fields }));
    last(e)
}

fn last(e: &Engine) -> i64 {
    ok(e, "event.steps", json!({ "limit": 1 }))["steps"][0]["step"]
        .as_i64()
        .expect("a step")
}

fn get(e: &Engine, a: i64) -> Value {
    ok(e, "task.get", json!({ "ref": a }))
}

/// What a task is, without what every write moves and without the marks of the
/// notes an undo took out, which stay for the next sync (D389).
fn content(e: &Engine, a: i64) -> Value {
    let mut task = get(e, a);
    for moving in ["_rev", "modified", "urgency", "annotations_removed"] {
        task.as_object_mut().expect("a task").remove(moving);
    }
    // The time of a running clock grows while the test runs.
    if !task["active_since"].is_null() {
        task.as_object_mut().expect("a task").remove("tracked");
    }
    task
}

/// Every kind of change that has an undo, on one task and in a row, goes back
/// step by step to where it began.
#[test]
fn undo_after_undo_walks_all_the_way_back() {
    let e = engine();
    let (a, b) = (add(&e, "first"), add(&e, "blocker"));
    ok(&e, "dependency.add", json!({ "ref": a, "depends_on": b }));
    ok(&e, "task.start", json!({ "ref": a }));
    let changes = [
        ("task.stop", json!({ "ref": a })),
        ("dependency.remove", json!({ "ref": a, "depends_on": b })),
        (
            "task.modify",
            json!({ "ref": a, "set": { "title": "one" } }),
        ),
        ("tag.add", json!({ "ref": a, "tags": ["x", "y"] })),
        (
            "task.modify",
            json!({ "ref": a, "set": { "title": "two" } }),
        ),
        ("tag.remove", json!({ "ref": a, "tags": ["x"] })),
        (
            "task.adjust_tracked",
            json!({ "ref": a, "delta": "PT5M", "reason": "lunch" }),
        ),
        ("annotation.add", json!({ "ref": a, "body": "a note" })),
        ("task.done", json!({ "ref": a, "annotation": "delivered" })),
    ];
    let mut before = Vec::new();
    for (method, params) in changes.clone() {
        before.push(content(&e, a));
        ok(&e, method, params);
    }
    for ((method, _), was) in changes.iter().zip(before).rev() {
        undo(&e, json!({})).unwrap_or_else(|err| panic!("{method}: {err:?}"));
        assert_eq!(content(&e, a), was, "{method}");
    }
    let start = undo(&e, json!({})).expect_err("a start has no undo yet");
    assert!(start.message.contains("`start`"), "{}", start.message);
}

/// The person's undo looks past an agent's step, and the agent's past the
/// person's; a change of the same field stops both.
#[test]
fn undo_takes_back_only_your_own_steps() {
    let e = engine();
    let a = add(&e, "first");
    let mine = set(&e, a, json!({ "priority": "H" }));
    let theirs = agent_sets(&e, a, json!({ "title": "theirs" }));

    let gone = undo(&e, json!({})).expect("past the agent");
    assert_eq!(gone["step"], mine);
    assert_eq!(get(&e, a)["title"], "theirs");

    let mine = set(&e, a, json!({ "due": "2030-01-01" }));
    let same = agent_sets(&e, a, json!({ "due": "2031-01-01" }));
    let error = undo(&e, json!({})).expect_err("the same field");
    let named = format!("step {same}, by bot, later changed what step {mine} changed on #1");
    assert!(error.message.contains(&named), "{}", error.message);
    assert_eq!(error.data.expect("data")["step"], same);

    let gone = as_agent(&e, "event.revert", json!({}));
    assert_eq!(gone["step"], same, "the agent's own newest");
    undo(&e, json!({})).expect("nothing is in the way any more");
    undo(&e, json!({ "step": theirs })).expect("another's, by its number");
    assert_eq!(get(&e, a)["title"], "first");
}

/// A named step goes back from under later ones, unless one of them wrote the
/// same: a field, a tag, a note, an edge.
#[test]
fn a_named_step_goes_back_unless_a_later_one_wrote_the_same() {
    let e = engine();
    let a = add(&e, "first");
    let title = set(&e, a, json!({ "title": "one" }));
    ok(&e, "tag.add", json!({ "ref": a, "tags": ["x"] }));
    let tag = last(&e);
    let note = ok(&e, "annotation.add", json!({ "ref": a, "body": "n" }));
    let noted = last(&e);
    let id = &note["annotation"]["id"];
    let edit = json!({ "ref": a, "annotation_id": id, "body": "better" });
    ok(&e, "annotation.update", edit);
    let edited = last(&e);
    ok(&e, "tag.remove", json!({ "ref": a, "tags": ["x"] }));
    let untag = last(&e);

    for (step, by) in [(tag, untag), (noted, edited)] {
        let error = undo(&e, json!({ "step": step })).expect_err("written since");
        assert_eq!(error.data.expect("data")["step"], by);
    }
    undo(&e, json!({ "step": title })).expect("nobody touched the title");
    assert_eq!(get(&e, a)["title"], "first");
    let again = undo(&e, json!({ "step": title })).expect_err("once");
    assert!(
        again.message.contains("undone already"),
        "{}",
        again.message
    );
    let none = undo(&e, json!({ "step": 999 })).expect_err("no such step");
    assert!(none.message.contains("no step 999"), "{}", none.message);
}

/// One change of a step is stuck, so all of it stays. Also when others in it
/// could go back, and were written back before the refusal.
#[test]
fn one_stuck_change_keeps_the_whole_step() {
    let e = engine();
    let (a, b) = (add(&e, "first"), add(&e, "second"));
    set(&e, a, json!({ "title": "one" }));
    let first = last(&e);
    set(&e, b, json!({ "title": "two" }));
    let sql = "UPDATE events SET step = ?1 WHERE step = ?2";
    e.conn()
        .execute(sql, [first, last(&e)])
        .expect("one step on two tasks");
    let sql = "UPDATE tasks SET title = 'outside the log' WHERE short_id = ?1";
    e.conn().execute(sql, [a]).expect("another program");

    let error = undo(&e, json!({})).expect_err("a is stuck");
    assert!(error.message.contains("`title` of #1"), "{}", error.message);
    assert_eq!(get(&e, b)["title"], "two", "and b waits for it");
}

/// The next occurrence may go only while nobody worked on it. A change of it that
/// was undone is no work.
#[test]
fn a_completion_goes_back_after_the_changes_to_what_it_made() {
    let e = engine();
    let weekly = json!({ "title": "w", "due": "tomorrow", "recurrence": "every week" });
    ok(&e, "task.add", weekly);
    ok(&e, "task.done", json!({ "ref": 1 }));
    let done = last(&e);
    let edit = set(&e, 2, json!({ "title": "next week" }));
    ok(&e, "tag.add", json!({ "ref": 2, "tags": ["n"] }));
    undo(&e, json!({})).expect("the tag");
    let error = undo(&e, json!({ "step": done })).expect_err("the title");
    assert_eq!(error.data.expect("data")["step"], edit);
    undo(&e, json!({})).expect("the title");
    undo(&e, json!({})).expect("the completion");
    assert_eq!(get(&e, 1)["status"], "pending");
    call(&e, "task.get", json!({ "ref": 2 })).expect_err("gone");
    // The occurrence went with its step, so the next undo is at the `add`.
    let error = undo(&e, json!({})).expect_err("an add has no undo yet");
    assert!(error.message.contains("holds `add`"), "{}", error.message);
}

/// Undo looks past what a sync or an import brought, and says so. What wrote the
/// same field stops it, and a store with nothing else says why.
#[test]
fn a_change_without_a_step_is_passed_over_or_in_the_way() {
    let e = engine();
    let a = add(&e, "first");
    set(&e, a, json!({ "title": "one" }));
    let other = engine();
    add(&other, "elsewhere");
    let mut doc = ok(&other, "store.export", json!({}));
    doc["merge"] = json!(true);
    ok(&e, "store.import", doc.clone());
    let gone = undo(&e, json!({})).expect("past the import");
    assert_eq!(gone["restored"]["fields"]["title"], "first");
    assert!(gone["passed_over"].as_i64() > Some(0), "{gone}");

    set(&e, a, json!({ "title": "two" }));
    let sql = "INSERT INTO events(id, ts, entity, entity_id, op, payload) \
               SELECT 'old', ts, entity, entity_id, op, payload FROM events \
               ORDER BY rowid DESC LIMIT 1";
    e.conn().execute(sql, []).expect("an older tasqx");
    let error = undo(&e, json!({})).expect_err("the same field");
    assert!(
        error.message.contains("an older tasqx"),
        "{}",
        error.message
    );

    let fresh = engine();
    ok(&fresh, "store.import", doc);
    let error = undo(&fresh, json!({})).expect_err("nothing of yours");
    assert!(
        error.message.contains("no step number"),
        "{}",
        error.message
    );
}

/// Each row of `event.steps` says what `event.revert` does with that step, also
/// far from the newest. Each is tried on a copy of the store.
#[test]
fn every_row_of_the_list_is_true() {
    let e = engine();
    let (a, b) = (add(&e, "first"), add(&e, "second"));
    set(&e, a, json!({ "title": "one", "priority": "H" }));
    agent_sets(&e, a, json!({ "priority": "L" }));
    ok(&e, "tag.add", json!({ "ref": b, "tags": ["x"] }));
    ok(&e, "task.done", json!({ "ref": b }));
    ok(&e, "task.reopen", json!({ "ref": b }));
    ok(&e, "task.cancel", json!({ "ref": a }));
    undo(&e, json!({})).expect("the cancel");

    let dir = tasqx_scratch::dir("undo-rows");
    let mut states = Vec::new();
    for row in ok(&e, "event.steps", json!({}))["steps"]
        .as_array()
        .unwrap()
    {
        let copy = dir.join(format!("{}.db", row["step"]));
        let copy = copy.to_str().expect("utf-8");
        e.conn().execute("VACUUM INTO ?1", [copy]).expect("copy");
        let tried = undo(&Engine::open(copy).unwrap(), json!({ "step": row["step"] }));
        assert_eq!(tried.is_ok(), row["state"] == "undoable", "{row}");
        if row["state"] == "refused" {
            assert_eq!(row["why"], tried.unwrap_err().message);
        }
        states.push(row["state"].as_str().unwrap().to_string());
    }
    let newest_first = [
        "undo", "undone", "refused", "refused", "undoable", "undoable", "refused", "refused",
        "refused",
    ];
    assert_eq!(states, newest_first);
}

/// A link to the next occurrence, or to its note, is work on it: without the
/// occurrence it would point nowhere.
#[test]
fn a_linked_occurrence_keeps_the_completion() {
    for on_note in [false, true] {
        let e = engine();
        let weekly = json!({ "title": "w", "due": "tomorrow", "recurrence": "every week" });
        ok(&e, "task.add", weekly);
        ok(
            &e,
            "annotation.add",
            json!({ "ref": 1, "body": "what it is" }),
        );
        ok(&e, "task.done", json!({ "ref": 1 }));
        let done = last(&e);
        let next = get(&e, 2);
        let to = match on_note {
            true => format!(
                "annotation:{}",
                next["annotations"][0]["id"].as_str().unwrap()
            ),
            false => "2".to_string(),
        };
        let from = add(&e, "other");
        let link = json!({ "from": from, "to": to, "relation": "references" });
        ok(&e, "link.add", link);
        let error = undo(&e, json!({ "step": done })).expect_err("linked");
        assert!(error.message.contains("#2"), "{}", error.message);
        assert_eq!(get(&e, 1)["status"], "done");
        assert_eq!(get(&e, 2)["id"], next["id"]);
    }
}

/// One holder runs one task at a time (D236), also through a named undo.
#[test]
fn an_undone_stop_does_not_start_a_second_clock() {
    let e = engine();
    let (a, b) = (add(&e, "first"), add(&e, "second"));
    ok(&e, "task.start", json!({ "ref": a }));
    ok(&e, "task.stop", json!({ "ref": a }));
    let stop = last(&e);
    ok(&e, "task.start", json!({ "ref": b }));
    let error = undo(&e, json!({ "step": stop })).expect_err("b runs");
    assert!(error.message.contains("tasqx stop 2"), "{}", error.message);
    assert_eq!(get(&e, a)["status"], "pending");
}

/// The guard of the board speaks of the newest step, so it cannot vouch for a
/// named one.
#[test]
fn a_named_step_takes_no_guard() {
    let e = engine();
    let a = add(&e, "first");
    let step = set(&e, a, json!({ "title": "one" }));
    let rev = get(&e, a)["_rev"].clone();
    for guard in [
        json!({ "ref": a }),
        json!({ "ref": a, "expected_rev": rev }),
    ] {
        let mut params = guard;
        params["step"] = json!(step);
        let error = undo(&e, params).expect_err("both");
        assert_eq!(error.code, tasqx_core::ErrorCode::BadRequest);
    }
    assert_eq!(get(&e, a)["title"], "one");
}

#[test]
fn a_refusal_for_an_archived_project_names_the_task() {
    let e = engine();
    ok(&e, "project.create", json!({ "name": "old" }));
    ok(&e, "project.create", json!({ "name": "new" }));
    let a = ok(&e, "task.add", json!({ "title": "t", "project": "old" }))["short_id"].clone();
    let step = set(&e, a.as_i64().unwrap(), json!({ "project": "new" }));
    ok(&e, "project.archive", json!({ "name": "old" }));
    let error = undo(&e, json!({ "step": step })).expect_err("archived");
    assert!(error.message.contains("archived"), "{}", error.message);
    assert!(
        error.message.contains(&format!("#{a}")),
        "{}",
        error.message
    );
}

/// An undone `stop` closed nothing, so the time since then is on the clock in a
/// report over a window too.
#[test]
fn a_report_counts_on_after_an_undone_stop() {
    let e = engine();
    let a = add(&e, "first");
    ok(&e, "task.start", json!({ "ref": a }));
    ok(&e, "task.stop", json!({ "ref": a }));
    undo(&e, json!({})).expect("the stop");
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let ask = json!({ "since": "2020-01-01", "metrics": ["tracked_total"] });
    let summary = ok(&e, "report.summary", ask);
    assert_ne!(summary["groups"][0]["tracked_total"], "PT0S", "{summary}");
}
