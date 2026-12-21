//! `expected_rev` on the writes the board sends: lifecycle verbs, undo and the card
//! panel (#638, #639).

use crate::common::{count, engine};
use serde_json::{json, Value};
use tasqx_core::{dispatch, Engine, ErrorCode};

// ---- #638: the board's guarded writes ---------------------------------------

fn rev(e: &Engine, sid: i64) -> i64 {
    e.task_get(&json!({ "ref": sid })).unwrap()["_rev"]
        .as_i64()
        .unwrap()
}

/// The lifecycle verbs take `task.modify`'s `expected_rev`: a stale one is a
/// `conflict` that writes nothing, a current one lands and moves the rev by
/// exactly one — the step the board's Undo counts on.
#[test]
fn every_lifecycle_verb_honours_expected_rev() {
    let e = engine();
    let sid = e.task_add(&json!({ "title": "guarded" })).unwrap()["short_id"]
        .as_i64()
        .unwrap();
    type Verb = fn(&Engine, &Value) -> Result<Value, tasqx_core::ApiError>;
    let steps: [(&str, Verb); 5] = [
        ("start", Engine::task_start),
        ("stop", Engine::task_stop),
        ("done", Engine::task_done),
        ("reopen", Engine::task_reopen),
        ("cancel", Engine::task_cancel),
    ];
    for (name, verb) in steps {
        let at = rev(&e, sid);
        let events = count(&e, "SELECT COUNT(*) FROM events");
        let err = verb(&e, &json!({ "ref": sid, "expected_rev": at - 1 }))
            .expect_err(&format!("{name} with a stale rev must refuse"));
        assert_eq!(err.code, ErrorCode::Conflict, "{name}");
        assert_eq!(err.data.as_ref().unwrap()["current"], json!(at), "{name}");
        assert_eq!(
            count(&e, "SELECT COUNT(*) FROM events"),
            events,
            "{name}: nothing written"
        );
        verb(&e, &json!({ "ref": sid, "expected_rev": at }))
            .unwrap_or_else(|err| panic!("{name} at the current rev: {}", err.message));
        assert_eq!(rev(&e, sid), at + 1, "{name} moves the rev by one");
    }
}

/// `event.revert {ref, expected_rev}` undoes only when the newest event is that
/// task's and the task is still at that rev, so a board's Undo can never take
/// back somebody else's later write.
#[test]
fn a_guarded_undo_refuses_when_anything_happened_since() {
    let e = engine();
    let a = e.task_add(&json!({ "title": "mine" })).unwrap()["short_id"].clone();
    let b = e.task_add(&json!({ "title": "theirs" })).unwrap()["short_id"].clone();
    e.task_modify(&json!({ "ref": a, "set": { "priority": "H" } }))
        .unwrap();
    let mine = rev(&e, a.as_i64().unwrap());

    let stale = e
        .event_revert_with(&json!({ "ref": a, "expected_rev": mine - 1 }))
        .expect_err("a stale rev refuses");
    assert_eq!(stale.code, ErrorCode::Conflict);

    e.task_modify(&json!({ "ref": b, "set": { "priority": "L" } }))
        .unwrap();
    let other = e
        .event_revert_with(&json!({ "ref": a, "expected_rev": mine }))
        .expect_err("the newest event is another task's");
    assert_eq!(other.code, ErrorCode::Conflict);
    assert_eq!(
        e.task_get(&json!({ "ref": b })).unwrap()["priority"],
        "L",
        "the other task's write stands"
    );

    let lone = e
        .event_revert_with(&json!({ "expected_rev": mine }))
        .expect_err("expected_rev needs its ref");
    assert_eq!(lone.code, ErrorCode::BadRequest);

    let fresh = e.task_add(&json!({ "title": "undo me" })).unwrap()["short_id"].clone();
    e.task_modify(&json!({ "ref": fresh, "set": { "priority": "M" } }))
        .unwrap();
    let at = rev(&e, fresh.as_i64().unwrap());
    let out = e
        .event_revert_with(&json!({ "ref": fresh, "expected_rev": at }))
        .expect("the newest event is this task's, at this rev");
    assert_eq!(out["reverted"]["op"], "modify");
    assert!(e.task_get(&json!({ "ref": fresh })).unwrap()["priority"].is_null());
}

// ---- #639: the card panel's guarded writes ----------------------------------

/// `check.set`, `annotation.add`, `dependency.add` and `dependency.remove` take
/// the same `expected_rev`: stale is a `conflict` that writes nothing, current
/// lands and moves the rev by exactly one.
#[test]
fn the_panel_writes_honour_expected_rev() {
    let e = engine();
    let sid = e.task_add(&json!({ "title": "edited" })).unwrap()["short_id"]
        .as_i64()
        .unwrap();
    let other = e.task_add(&json!({ "title": "blocker" })).unwrap()["short_id"].clone();
    let check = e
        .check_add(&json!({ "ref": sid, "body": "it works" }))
        .unwrap()["check"]["id"]
        .clone();
    let calls: [(&str, Value); 5] = [
        (
            "check.set",
            json!({ "ref": sid, "check_id": check, "state": "passed" }),
        ),
        (
            "annotation.add",
            json!({ "ref": sid, "body": "names crates/x.rs" }),
        ),
        ("dependency.add", json!({ "ref": sid, "depends_on": other })),
        (
            "dependency.remove",
            json!({ "ref": sid, "depends_on": other }),
        ),
        ("dependency.add", json!({ "ref": sid, "depends_on": other })),
    ];
    for (method, params) in calls {
        let at = rev(&e, sid);
        let events = count(&e, "SELECT COUNT(*) FROM events");
        let mut stale = params.clone();
        stale["expected_rev"] = json!(at - 1);
        let err = dispatch(&e, method, &stale).expect_err("a stale rev must refuse");
        assert_eq!(err.code, ErrorCode::Conflict, "{method}");
        assert_eq!(err.data.as_ref().unwrap()["current"], json!(at), "{method}");
        assert_eq!(
            count(&e, "SELECT COUNT(*) FROM events"),
            events,
            "{method}: nothing written"
        );
        let mut fresh = params;
        fresh["expected_rev"] = json!(at);
        dispatch(&e, method, &fresh).unwrap_or_else(|err| panic!("{method}: {}", err.message));
        assert_eq!(rev(&e, sid), at + 1, "{method} moves the rev by one");
    }
}
