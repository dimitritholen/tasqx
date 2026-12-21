//! What a write to one task does: `task.modify` sets, clears and guards, a note is
//! added, and an unreadable config aborts `task.add`.

use crate::common::engine;
use crate::support::plus_hours;
use serde_json::json;
use tasqx_core::ErrorCode;

#[test]
fn annotation_add_and_get() {
    let e = engine();
    let sid = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();
    let res = e
        .annotation_add(&json!({ "ref": sid, "body": "a note" }))
        .unwrap();
    assert_eq!(res["annotation"]["body"], "a note");

    let got = e.task_get(&json!({ "ref": sid })).unwrap();
    let anns = got["annotations"].as_array().unwrap();
    assert_eq!(anns.len(), 1);
    assert_eq!(anns[0]["body"], "a note");
}

// ---- modify: set + clear round-trip (DESIGN §5, §12-D13) --------------------

/// Every field the CLI's `modify` steers must survive a set → read → clear →
/// read round-trip through the real API. The CLI's `--clear <field>` compiles to
/// exactly the `null` asserted here, so this pins the contract that syntax rides
/// on: a null CLEARS, it is not "no change".
#[test]
fn modify_sets_then_clears_every_steering_field() {
    let e = engine();
    // D23: every explicit project must name a live project row.
    e.project_create(&json!({ "name": "p" })).unwrap();
    e.project_create(&json!({ "name": "work.x" })).unwrap();
    let added = e
        .task_add(&json!({ "title": "Original", "project": "p", "priority": "L" }))
        .unwrap();
    let r = added["short_id"].clone();

    e.task_modify(&json!({
        "ref": r,
        "set": {
            "title": "Renamed",
            "project": "work.x",
            "priority": "H",
            "due": plus_hours(24),
            "scheduled": plus_hours(2),
            "wait": plus_hours(1),
            "estimate": "PT4H",
            "recurrence": "every 3 days",
            "remind": "-1h",
        }
    }))
    .unwrap();

    let got = e.task_get(&json!({ "ref": r })).unwrap();
    assert_eq!(got["title"], "Renamed");
    assert_eq!(got["project"], "work.x");
    assert_eq!(got["priority"], "H");
    assert!(got["due"].is_string());
    assert!(got["scheduled"].is_string());
    assert!(got["wait"].is_string());
    assert_eq!(got["estimate"], "PT4H");
    assert_eq!(got["recurrence"], "every 3 days");
    assert_eq!(got["remind"], "-1h");

    // Clearing: null on every nullable field, exactly as `--clear` emits.
    e.task_modify(&json!({
        "ref": r,
        "set": {
            "project": null, "priority": null, "due": null, "scheduled": null,
            "wait": null, "estimate": null, "recurrence": null, "remind": null,
        }
    }))
    .unwrap();

    let got = e.task_get(&json!({ "ref": r })).unwrap();
    for field in [
        "project",
        "priority",
        "due",
        "scheduled",
        "wait",
        "estimate",
        "recurrence",
        "remind",
    ] {
        assert_eq!(got[field], json!(null), "{field} must be cleared");
    }
    // The title is untouched by a clear-everything sweep — it has no null form.
    assert_eq!(got["title"], "Renamed");
}

/// `modify --expected-rev` must actually protect a concurrent edit. The CLI
/// passes the flag straight through, so this is the guarantee behind it.
#[test]
fn modify_expected_rev_rejects_a_stale_write() {
    let e = engine();
    let added = e.task_add(&json!({ "title": "Contended" })).unwrap();
    let r = added["short_id"].clone();

    let first = e
        .task_modify(&json!({ "ref": r, "set": { "priority": "H" } }))
        .unwrap();
    let rev = first["_rev"].as_i64().unwrap();

    // Someone else moves the task on.
    e.task_modify(&json!({ "ref": r, "set": { "priority": "L" } }))
        .unwrap();

    // Our stale rev must lose, and must not clobber.
    let err = e
        .task_modify(&json!({ "ref": r, "set": { "priority": "M" }, "expected_rev": rev }))
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::Conflict);
    let got = e.task_get(&json!({ "ref": r })).unwrap();
    assert_eq!(
        got["priority"], "L",
        "the losing write must not have applied"
    );

    // At the current rev it goes through.
    let cur = got["_rev"]
        .as_i64()
        .or_else(|| got["rev"].as_i64())
        .unwrap();
    e.task_modify(&json!({ "ref": r, "set": { "priority": "M" }, "expected_rev": cur }))
        .unwrap();
    assert_eq!(e.task_get(&json!({ "ref": r })).unwrap()["priority"], "M");
}

/// `project` is the one nullable field with no parser in front of it, so
/// `--project ""` wrote an empty string where every sibling field rejects one
/// (`--due/--scheduled/--wait ""` -> "empty date expression", `--estimate ""`
/// -> "empty duration"). That minted a nameless project bucket: `projects`
/// never lists it, `report` shows a blank-named row containing the task. Two
/// different states for "no project", one of them invisible. `--clear project`
/// stays the single sanctioned way to empty it.
#[test]
fn modify_rejects_an_empty_project_rather_than_minting_a_nameless_bucket() {
    let e = engine();
    e.project_create(&json!({ "name": "realwork" })).unwrap(); // D23
    e.task_add(&json!({ "title": "x", "project": "realwork" }))
        .unwrap();

    let err = e
        .task_modify(&json!({ "ref": 1, "set": { "project": "" } }))
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::BadRequest);
    assert!(
        err.message.contains("clear"),
        "must point at --clear, got: {}",
        err.message
    );

    // Whitespace is the same mistake wearing a hat.
    assert!(e
        .task_modify(&json!({ "ref": 1, "set": { "project": "   " } }))
        .is_err());

    // The rejected write changed nothing.
    assert_eq!(
        e.task_get(&json!({ "ref": 1 })).unwrap()["project"],
        json!("realwork")
    );

    // And the sanctioned path still empties the field to a real NULL.
    e.task_modify(&json!({ "ref": 1, "set": { "project": null } }))
        .unwrap();
    assert_eq!(
        e.task_get(&json!({ "ref": 1 })).unwrap()["project"],
        json!(null)
    );
}

#[test]
fn config_read_failure_aborts_task_add() {
    let e = engine();
    e.conn()
        .execute_batch("DROP TABLE config")
        .expect("damage config schema");

    let err = e
        .task_add(&json!({ "title": "must not be written" }))
        .expect_err("a store read failure must not be treated as an absent default");
    assert_eq!(err.code, ErrorCode::Internal);

    let tasks: i64 = e
        .conn()
        .query_row("SELECT COUNT(*) FROM tasks", [], |row| row.get(0))
        .expect("task count");
    let events: i64 = e
        .conn()
        .query_row("SELECT COUNT(*) FROM events", [], |row| row.get(0))
        .expect("event count");
    assert_eq!(tasks, 0, "the failed read must abort the task write");
    assert_eq!(events, 0, "the failed read must abort its event too");
}
