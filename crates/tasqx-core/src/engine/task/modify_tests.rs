//! `task.modify`: the fields it takes and what it refuses.

use super::test_fixtures::seeded;
use super::*;
use crate::ErrorCode;

/// A caller who knows the history is long must be able to ask for less of
/// it, and what they get must be the RECENT end.
///
/// `task.get` had no bound of any kind: no limit, no offset, no
/// newest-first. An MCP client hit its tool-output limit on a real task
/// whose annotations had accumulated over five days and could not ask for a
/// smaller answer — the task with the richest history was the one the tool
/// could not return. Newest-first because in every use that hit this, the
/// recent annotations were the wanted ones and the oldest were the reason
/// the payload was large.
///
/// The page itself stays in chronological order: it is read as a history,
/// and reversing it would make the rendered view disagree with every other
/// surface that prints annotations.
/// Finding #7 (audit-2026-09): an `expected_rev` conflict named the two
/// numbers and nothing else — no next step, unlike every other refusal in
/// this tool. The message must name the retry, and `data` must carry
/// enough of the current row that a caller can retry in one round trip
/// rather than two (a re-read then a retry).
#[test]
fn expected_rev_conflict_names_the_retry_and_carries_the_current_state() {
    let e = Engine::open_in_memory().unwrap();
    e.task_add(&json!({ "title": "first edit" })).unwrap();
    e.task_modify(&json!({ "ref": 1, "set": { "title": "second edit" } }))
        .unwrap(); // bumps rev to 2

    let err = e
        .task_modify(&json!({
            "ref": 1,
            "set": { "title": "third edit" },
            "expected_rev": 1,
        }))
        .unwrap_err();
    assert!(
        err.message.contains("tasqx show") || err.message.contains("--expected-rev"),
        "the message must name the retry step: {}",
        err.message
    );
    let data = err
        .data
        .expect("a conflict on expected_rev must carry data");
    assert_eq!(data["expected"], json!(1));
    assert_eq!(data["current"], json!(2));
    assert_eq!(data["task"]["short_id"], json!(1));
    assert_eq!(data["task"]["title"], json!("second edit"));
}

/// `task.modify` must catch the same inversion when it is reached one
/// field at a time: a `due` already in the past relative to an existing
/// `wait` is exactly as hidden-past-deadline as setting both in one call.
#[test]
fn modify_refuses_a_due_that_lands_before_an_existing_wait() {
    let e = Engine::open_in_memory().unwrap();
    e.task_add(&json!({ "title": "x", "wait": "2026-12-01T00:00:00Z" }))
        .unwrap();
    let err = e
        .task_modify(&json!({ "ref": 1, "set": { "due": "2026-07-16T00:00:00Z" } }))
        .expect_err("a due before the existing wait must be refused");
    assert_eq!(err.code, ErrorCode::BadRequest);
}

/// Same gap, the `task.modify` arm.
#[test]
fn task_modify_invalid_priority_names_the_accepted_set() {
    let e = seeded();
    let err = e
        .task_modify(&json!({ "ref": 1, "set": { "priority": "URGENT" } }))
        .unwrap_err();
    assert!(
        err.message.contains('H') && err.message.contains('M') && err.message.contains('L'),
        "expected the accepted set (H, M, L) in the refusal, got {:?}",
        err.message
    );
}

/// `task.modify` must catch the same hazard reached the other way: adding
/// an offset remind to a task that already has no `due`.
#[test]
fn modify_refuses_setting_an_offset_remind_when_due_is_absent() {
    let e = Engine::open_in_memory().unwrap();
    e.task_add(&json!({ "title": "no due" })).unwrap();
    let err = e
        .task_modify(&json!({ "ref": 1, "set": { "remind": "-30m" } }))
        .expect_err("setting an offset remind with no due must be refused");
    assert_eq!(err.code, ErrorCode::BadRequest);
}

/// And the mirror: clearing `due` out from under an existing offset
/// remind leaves the same dangling symbolic offset.
#[test]
fn modify_refuses_clearing_due_while_an_offset_remind_remains() {
    let e = Engine::open_in_memory().unwrap();
    e.task_add(&json!({
        "title": "remind+due",
        "due": "2026-07-16T00:00:00Z",
        "remind": "-1h",
    }))
    .unwrap();
    let err = e
        .task_modify(&json!({ "ref": 1, "set": { "due": null } }))
        .expect_err("clearing due under a live offset remind must be refused");
    assert_eq!(err.code, ErrorCode::BadRequest);
}

/// Clearing `due` while ALSO clearing (or never having) `remind` is fine
/// — the refusal is about the combination, not about clearing `due` at
/// all.
#[test]
fn modify_allows_clearing_due_when_remind_is_cleared_too() {
    let e = Engine::open_in_memory().unwrap();
    e.task_add(&json!({
        "title": "remind+due",
        "due": "2026-07-16T00:00:00Z",
        "remind": "-1h",
    }))
    .unwrap();
    e.task_modify(&json!({ "ref": 1, "set": { "due": null, "remind": null } }))
        .expect("clearing both together must be allowed");
}

/// `task.modify`'s `set` map is a bare `object` in the MCP schema — the
/// one closed vocabulary in this tool with no schema an agent can read
/// ahead of the call — so the refusal is the caller's only source for the
/// accepted keys.
#[test]
fn task_modify_unmodifiable_field_names_the_modifiable_set() {
    let e = seeded();
    let err = e
        .task_modify(&json!({ "ref": 1, "set": { "nosuchfield": "x" } }))
        .unwrap_err();
    assert!(
        err.message.contains("title") && err.message.contains("priority"),
        "expected the modifiable field list in the refusal, got {:?}",
        err.message
    );
}

/// `MODIFIABLE_FIELDS`' doc comment used to claim a test asserted it
/// against the `match` arms of `plan_modify`; no such test existed, so a name could
/// be dropped from the list (or from the arms) with nothing to catch it.
/// This is that test, for the direction it CAN check: every name in
/// `MODIFIABLE_FIELDS` must actually be wired to an arm, i.e. sending it
/// through `set` must never come back as `field not modifiable`. Removing
/// a name from `MODIFIABLE_FIELDS` only shrinks what this loop iterates,
/// so that mutation stays green — it does not exercise the guard. Watched
/// red by renaming the `"estimate"` match arm to `"estimate_typo"`
/// while leaving `"estimate"` in `MODIFIABLE_FIELDS`: the arm no longer
/// matched, `task_modify` fell through to the wildcard's `field not
/// modifiable` error, and the assertion failed on it. Reverted and it
/// passes.
#[test]
fn modifiable_fields_are_all_accepted() {
    let sample = |field: &str| -> Value {
        match field {
            "title" => json!("a new title"),
            "priority" => json!("M"),
            "project" => json!("some-project"),
            "due" => json!("today"),
            "scheduled" => json!("today"),
            "wait" => json!("today"),
            "estimate" => json!("1h"),
            "recurrence" => json!("every 1 days"),
            "remind" => json!("-1h"),
            "budget_tokens" => json!(1_000),
            "tracked" => json!("1h"),
            "status" => json!("cancelled"),
            other => panic!("no sample value wired for {other:?} — add one"),
        }
    };
    for field in Engine::MODIFIABLE_FIELDS {
        let e = seeded();
        let err = e
            .task_modify(&json!({ "ref": 1, "set": { (*field): sample(field) } }))
            .err();
        if let Some(err) = err {
            assert!(
                !err.message.starts_with("field not modifiable"),
                "field {field:?} is listed in MODIFIABLE_FIELDS but has no match arm: {}",
                err.message
            );
        }
    }
}
