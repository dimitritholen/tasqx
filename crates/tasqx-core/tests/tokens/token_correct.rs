//! `token.add` with `correct` (D375): the caller's own self-reported count is
//! replaced, and nothing else is.

use crate::common::{count, engine, revert};
use serde_json::{json, Value};
use tasqx_core::{dispatch, Engine, ErrorCode};

/// One self-report of `input` tokens by `actor`, with `more` on top.
fn report(actor: &str, input: i64, more: Value) -> Value {
    let mut p = json!({
        "ref": 1, "tool": "t", "source": "self-report", "confidence": "medium",
        "input_tokens": input, "actor": actor,
    });
    for (k, v) in more.as_object().expect("an object") {
        p[k] = v.clone();
    }
    p
}

fn one_task() -> Engine {
    let e = engine();
    e.task_add(&json!({ "title": "t", "budget_tokens": 1_000 }))
        .unwrap();
    e
}

/// The input counts the task holds, oldest first.
fn counts(e: &Engine) -> Vec<i64> {
    let task = e.task_get(&json!({ "ref": 1 })).unwrap();
    let rows = task["tokens"].as_array().unwrap();
    rows.iter()
        .map(|m| m["input_tokens"].as_i64().unwrap())
        .collect()
}

fn newest_event(e: &Engine) -> Value {
    e.event_list(&json!({ "limit": 1 })).unwrap()["events"][0].clone()
}

#[test]
fn a_correction_replaces_the_callers_counts_in_one_call() {
    let e = one_task();
    e.token_add(&report("me", 4_200, json!({}))).unwrap();
    e.token_add(&report("me", 300, json!({}))).unwrap();
    assert_eq!(counts(&e), [4_200, 300], "without `correct` counts add up");

    let r = e
        .token_add(&report("me", 100, json!({ "correct": true })))
        .unwrap();
    assert_eq!(counts(&e), [100]);
    assert_eq!(r["measurement"]["input_tokens"], 100, "{r}");
    let replaced = r["replaced"].as_array().unwrap();
    let old: Vec<_> = replaced.iter().map(|m| m["input_tokens"].clone()).collect();
    assert_eq!(old, [4_200, 300], "{r}");
}

/// The history has both numbers, and who reported the new one.
#[test]
fn the_event_of_a_correction_holds_the_old_and_the_new_count() {
    let e = one_task();
    e.token_add(&report("me", 4_200, json!({}))).unwrap();
    e.token_add(&report("me", 100, json!({ "correct": true })))
        .unwrap();
    let ev = newest_event(&e);
    assert_eq!(ev["op"], "token.correct", "{ev}");
    assert_eq!(ev["payload"]["input_tokens"], 100, "{ev}");
    assert_eq!(ev["payload"]["replaced"][0]["input_tokens"], 4_200, "{ev}");
    assert_eq!(ev["payload"]["actor"], "me", "{ev}");
}

#[test]
fn reports_and_the_budget_use_the_corrected_count() {
    let e = one_task();
    e.token_add(&report("me", 4_200, json!({}))).unwrap();
    let task = |e: &Engine| e.task_get(&json!({ "ref": 1 })).unwrap();
    assert_eq!(task(&e)["over"], true);
    e.token_add(&report("me", 100, json!({ "correct": true })))
        .unwrap();
    assert_eq!(task(&e)["fresh_tokens"], 100);
    assert_eq!(task(&e)["over"], false);
    let summary = dispatch(
        &e,
        "report.summary",
        &json!({ "group_by": "project", "metrics": ["tokens_in"] }),
    )
    .unwrap();
    assert_eq!(summary["groups"][0]["tokens_in"], 100, "{summary}");
}

/// A correction is about spend already reported, so a report over a period
/// counts it where the count it replaces was.
#[test]
fn a_correction_stays_in_the_period_of_the_count_it_replaces() {
    let e = one_task();
    let first = e.token_add(&report("me", 4_200, json!({}))).unwrap();
    let fixed = e
        .token_add(&report("me", 100, json!({ "correct": true })))
        .unwrap();
    assert_eq!(
        fixed["measurement"]["created"],
        first["measurement"]["created"]
    );
}

#[test]
fn a_correction_leaves_a_measured_count_and_another_holders_alone() {
    let e = one_task();
    let measured = json!({ "source": "log-parse", "confidence": "low" });
    e.token_add(&report("me", 7_000, measured)).unwrap();
    e.token_add(&report("other", 50, json!({}))).unwrap();
    e.token_add(&report("me", 4_200, json!({}))).unwrap();
    e.token_add(&report("me", 100, json!({ "correct": true })))
        .unwrap();
    assert_eq!(counts(&e), [7_000, 50, 100]);
}

/// Nothing of the caller's is there: a new count would add up, which is what
/// `correct` was sent to prevent. The refusal says whose counts are there.
#[test]
fn a_correction_with_nothing_of_its_own_to_replace_is_refused() {
    let e = one_task();
    let none = e
        .token_add(&report("me", 100, json!({ "correct": true })))
        .unwrap_err();
    assert_eq!(none.code, ErrorCode::Conflict, "{}", none.message);
    e.token_add(&report("other", 50, json!({}))).unwrap();
    let theirs = e
        .token_add(&report("me", 100, json!({ "correct": true })))
        .unwrap_err();
    assert_eq!(theirs.code, ErrorCode::Conflict);
    assert!(theirs.message.contains("`other`"), "{}", theirs.message);
    assert_eq!(counts(&e), [50]);
}

/// A count from before the log said who reported it is nobody's.
#[test]
fn a_count_without_a_recorded_holder_is_not_the_callers() {
    let e = one_task();
    e.token_add(&report("user", 50, json!({}))).unwrap();
    e.conn()
        .execute(
            "UPDATE events SET payload = json_remove(payload, '$.actor') WHERE op = 'token.add'",
            [],
        )
        .unwrap();
    let err = e
        .token_add(&report("user", 100, json!({ "correct": true })))
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::Conflict);
    assert!(err.message.contains("token.remove"), "{}", err.message);
    assert_eq!(counts(&e), [50]);
}

#[test]
fn a_correction_needs_a_count_and_a_self_report() {
    let e = one_task();
    e.token_add(&report("me", 50, json!({}))).unwrap();
    let mut empty = report("me", 0, json!({ "correct": true }));
    empty.as_object_mut().unwrap().remove("input_tokens");
    let measured = report(
        "me",
        1,
        json!({ "correct": true, "source": "otel", "confidence": "high" }),
    );
    for bad in [empty, measured] {
        let err = e.token_add(&bad).unwrap_err();
        assert_eq!(err.code, ErrorCode::BadRequest, "{}", err.message);
    }
    assert_eq!(counts(&e), [50]);
    e.token_add(&report("me", 0, json!({ "correct": true })))
        .expect("a named zero is a count");
    assert_eq!(counts(&e), [0]);
}

/// What `task.done` counted is a self-report of its actor too.
#[test]
fn a_count_given_at_completion_can_be_corrected() {
    let e = one_task();
    e.task_done(&json!({ "ref": 1, "tool": "t", "input_tokens": 4_200, "actor": "me" }))
        .unwrap();
    e.token_add(&report("me", 100, json!({ "correct": true })))
        .unwrap();
    assert_eq!(counts(&e), [100]);
}

/// A retry after a lost answer: each call banks once, and a late retry of the
/// count that was replaced does not put it back.
#[test]
fn a_retry_with_its_key_changes_nothing_after_a_correction() {
    let e = one_task();
    let first = report("me", 4_200, json!({ "idempotency_key": "k1" }));
    let fix = report(
        "me",
        100,
        json!({ "idempotency_key": "k1", "correct": true }),
    );
    e.token_add(&first).unwrap();
    let fixed = e.token_add(&fix).unwrap();
    assert_eq!(
        counts(&e),
        [100],
        "the key of the wrong count does not stop it"
    );

    for again in [&fix, &first] {
        let r = e.token_add(again).unwrap();
        assert_eq!(r["measurement"]["id"], fixed["measurement"]["id"], "{r}");
    }
    let second = report(
        "me",
        90,
        json!({ "idempotency_key": "k2", "correct": true }),
    );
    e.token_add(&second).unwrap();
    e.token_add(&fix).unwrap();
    e.token_add(&first).unwrap();
    assert_eq!(counts(&e), [90]);
    let written = "SELECT COUNT(*) FROM events WHERE op = 'token.correct'";
    assert_eq!(count(&e, written), 2);
}

#[test]
fn undo_puts_the_replaced_counts_back_as_they_were() {
    let e = one_task();
    let keyed = report("me", 4_200, json!({ "idempotency_key": "k1" }));
    e.token_add(&keyed).unwrap();
    e.token_add(&report("me", 300, json!({}))).unwrap();
    let rows = |e: &Engine| e.task_get(&json!({ "ref": 1 })).unwrap()["tokens"].clone();
    let before = rows(&e);
    e.token_add(&report("me", 100, json!({ "correct": true })))
        .unwrap();
    let undone = revert(&e, &json!({})).unwrap();
    assert_eq!(undone["reverted"]["op"], "token.correct", "{undone}");
    assert_eq!(rows(&e), before);

    e.token_add(&keyed).expect("its key still answers");
    assert_eq!(rows(&e), before);
    e.token_add(&report("me", 90, json!({ "correct": true })))
        .expect("they are the caller's again");
    assert_eq!(counts(&e), [90]);
}

/// An export carries who reported what, so a restored store can be corrected.
#[test]
fn a_correction_survives_an_export_and_works_after_a_restore() {
    let a = one_task();
    a.token_add(&report("me", 4_200, json!({}))).unwrap();
    a.token_add(&report("me", 100, json!({ "correct": true })))
        .unwrap();
    let b = engine();
    b.store_import(&a.store_export(&json!({})).unwrap())
        .unwrap();
    assert_eq!(counts(&b), [100]);
    b.token_add(&report("me", 90, json!({ "correct": true })))
        .unwrap();
    assert_eq!(counts(&b), [90]);
}

/// The latest by time: a correction is a new row, so its id is later than that
/// of a count that somebody else made after the spend it corrects.
#[test]
fn a_correction_gets_the_latest_day_among_what_it_replaces() {
    let e = one_task();
    let row = |id: &str, created: &str| {
        json!({
            "id": id, "tool": "t", "source": "self-report", "confidence": "medium",
            "input_tokens": 40, "created": created,
        })
    };
    let mut doc = e.store_export(&json!({})).unwrap();
    // The fraction decides: as text, `.5Z` sorts before `Z`.
    let late = "2026-01-02T00:00:00.5Z";
    let rows = [
        ("01900000-0000-7000-8000-000000000001", late),
        (
            "01900000-0000-7000-8000-000000000002",
            "2026-01-02T00:00:00Z",
        ),
        (
            "01900000-0000-7000-8000-000000000003",
            "2026-01-01T00:00:00Z",
        ),
    ];
    doc["tasks"][0]["tokens"] = rows.iter().map(|(id, at)| row(id, at)).collect();
    let task = doc["tasks"][0]["id"].clone();
    let events = doc["events"].as_array_mut().unwrap();
    for (n, (id, at)) in rows.iter().enumerate() {
        events.push(json!({
            "id": format!("01900000-0000-7000-8000-00000000010{n}"), "ts": at,
            "entity": "task", "entity_id": task, "op": "token.add", "actor": "user",
            "payload": { "id": id, "actor": "me" },
        }));
    }
    let e = engine();
    e.store_import(&doc).unwrap();
    let fixed = e
        .token_add(&report("me", 100, json!({ "correct": true })))
        .unwrap();
    assert_eq!(fixed["replaced"].as_array().unwrap().len(), 3, "{fixed}");
    assert_eq!(fixed["measurement"]["created"], late);
}

/// The revision does not move with a count, so it cannot say whether another
/// correction came in between, and undo does not guess.
#[test]
fn undo_with_a_revision_does_not_take_back_a_newer_correction() {
    let e = one_task();
    e.token_add(&report("me", 4_200, json!({}))).unwrap();
    e.token_add(&report("me", 100, json!({ "correct": true })))
        .unwrap();
    let rev = e.task_get(&json!({ "ref": 1 })).unwrap()["_rev"].clone();
    e.token_add(&report("other", 5, json!({}))).unwrap();
    e.token_add(&report("other", 80, json!({ "correct": true })))
        .unwrap();
    let err = revert(&e, &json!({ "ref": 1, "expected_rev": rev })).unwrap_err();
    assert_eq!(err.code, ErrorCode::Conflict, "{}", err.message);
    assert_eq!(counts(&e), [100, 80]);
    revert(&e, &json!({ "ref": 1 })).expect("undo");
    assert_eq!(counts(&e), [100, 5]);
}

/// A count that nobody is known to have reported stays beside the corrected
/// one, and the answer says so.
#[test]
fn a_correction_names_the_counts_it_left_because_nothing_says_whose_they_are() {
    let e = one_task();
    let old = e.token_add(&report("user", 4_200, json!({}))).unwrap();
    e.conn()
        .execute(
            "UPDATE events SET payload = json_remove(payload, '$.actor') WHERE op = 'token.add'",
            [],
        )
        .unwrap();
    e.token_add(&report("me", 100, json!({}))).unwrap();
    let fix = report("me", 90, json!({ "correct": true }));
    let r = e.token_add(&fix).unwrap();
    let left = json!([old["measurement"]]);
    assert_eq!(r["holder_unknown"], left, "{r}");
    e.token_remove(&json!({ "measurement_id": old["measurement"]["id"] }))
        .unwrap();
    let r = e.token_add(&fix).unwrap();
    assert!(r.get("holder_unknown").is_none(), "{r}");
}

/// Each undo gives the replaced count back with all it kept in this store, or
/// the next undo has no key to give back, and a late retry counts twice.
#[test]
fn two_undone_corrections_give_the_first_key_back() {
    let e = one_task();
    let first = report("me", 4_200, json!({ "idempotency_key": "k1" }));
    e.token_add(&first).unwrap();
    let extra = |e: &Engine| -> Option<String> {
        let sql = "SELECT extra FROM token_usage";
        e.conn().query_row(sql, [], |r| r.get(0)).unwrap()
    };
    let before = extra(&e);
    for count in [420, 42] {
        e.token_add(&report("me", count, json!({ "correct": true })))
            .unwrap();
    }
    for _ in 0..2 {
        revert(&e, &json!({})).unwrap();
    }
    assert_eq!(extra(&e), before);
    e.token_add(&first).unwrap();
    assert_eq!(counts(&e), [4_200], "the retry is the same count");
}

/// However many corrections there were, the key of the first count still
/// answers, and undo finds the way back through all of them.
#[test]
fn seventy_corrections_keep_the_first_key() {
    let e = one_task();
    let first = report("me", 4_200, json!({ "idempotency_key": "k0" }));
    e.token_add(&first).unwrap();
    for n in 1..=70 {
        let key = json!({ "correct": true, "idempotency_key": format!("k{n}") });
        e.token_add(&report("me", n, key)).unwrap();
    }
    e.token_add(&first).unwrap();
    assert_eq!(counts(&e), [70], "the retry is the first count");
    for _ in 0..69 {
        revert(&e, &json!({})).unwrap();
    }
    e.token_add(&first).unwrap();
    let key = json!({ "correct": true, "idempotency_key": "k1" });
    e.token_add(&report("me", 1, key)).unwrap();
    assert_eq!(counts(&e), [1], "both keys are back");
    revert(&e, &json!({})).unwrap();
    e.token_add(&first).unwrap();
    assert_eq!(counts(&e), [4_200]);
}

/// Keys that cannot be read are no "no keys": the count would be added twice.
#[test]
fn keys_that_cannot_be_read_stop_the_call() {
    let e = one_task();
    let first = report("me", 4_200, json!({ "idempotency_key": "k1" }));
    e.token_add(&first).unwrap();
    let sql = "UPDATE token_usage SET extra = '{'";
    e.conn().execute(sql, []).unwrap();
    e.token_add(&first).expect_err("a retry");
    e.token_add(&report("me", 42, json!({ "correct": true })))
        .expect_err("a correction");
    assert_eq!(counts(&e), [4_200]);
}
