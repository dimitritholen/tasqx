//! `task.add`: what it refuses.

use super::*;
use crate::ErrorCode;

/// #141: `wait`/`scheduled` set later than `due` hides a task past its own
/// deadline — no default surface (`@working`, `next`, `pick`) will ever
/// show a `backlog` task, so the deadline passes unseen. `task.add` must
/// refuse the combination, not file it silently.
#[test]
fn add_refuses_wait_after_due() {
    let e = Engine::open_in_memory().unwrap();
    let err = e
        .task_add(&json!({
            "title": "conflict1",
            "due": "2026-07-16T00:00:00Z",
            "wait": "2026-12-01T00:00:00Z",
        }))
        .expect_err("wait after due must be refused");
    assert_eq!(err.code, ErrorCode::BadRequest);
    assert!(
        err.message.contains("wait") && err.message.contains("due"),
        "the message must name both fields: {}",
        err.message
    );
}

/// D34's rule ("a closed vocabulary names its accepted set") already held
/// for `status:`, sort keys and `task.get`'s params. `task.add`'s
/// `priority` was one of the three that did not: it named nothing an
/// agent could retry against, unlike the CLI's own `--priority`, which
/// already prints `[possible values: H, M, L]`.
#[test]
fn task_add_invalid_priority_names_the_accepted_set() {
    let e = Engine::open_in_memory().unwrap();
    let err = e
        .task_add(&json!({ "title": "x", "priority": "URGENT" }))
        .unwrap_err();
    assert!(
        err.message.contains('H') && err.message.contains('M') && err.message.contains('L'),
        "expected the accepted set (H, M, L) in the refusal, got {:?}",
        err.message
    );
}

/// The `scheduled` sibling of the same rule.
#[test]
fn add_refuses_scheduled_after_due() {
    let e = Engine::open_in_memory().unwrap();
    let err = e
        .task_add(&json!({
            "title": "conflict2",
            "due": "2026-07-16T00:00:00Z",
            "scheduled": "2026-12-01T00:00:00Z",
        }))
        .expect_err("scheduled after due must be refused");
    assert_eq!(err.code, ErrorCode::BadRequest);
}

/// Equal instants are not an inversion — `wait` releasing exactly at
/// `due` still shows the task before it is overdue, not after.
#[test]
fn wait_equal_to_due_is_allowed() {
    let e = Engine::open_in_memory().unwrap();
    e.task_add(&json!({
        "title": "boundary",
        "due": "2026-07-16T00:00:00Z",
        "wait": "2026-07-16T00:00:00Z",
    }))
    .expect("wait == due must be allowed");
}

/// #142: a `due`-anchored offset `remind` on a task with no `due` can
/// never fire — `add -h` documents the offset as due-anchored, so the
/// caller believes they are covered and are not. `task.add` must refuse
/// rather than store a reminder pointing at nothing.
#[test]
fn add_refuses_an_offset_remind_with_no_due() {
    let e = Engine::open_in_memory().unwrap();
    let err = e
        .task_add(&json!({ "title": "case1", "remind": "-1h" }))
        .expect_err("an offset remind with no due must be refused");
    assert_eq!(err.code, ErrorCode::BadRequest);
    assert!(
        err.message.contains("due"),
        "the message must point at `due`: {}",
        err.message
    );
}

/// The documented working case must keep working: an offset remind WITH
/// a due in the same call is exactly what the offset is for.
#[test]
fn add_allows_an_offset_remind_with_a_due() {
    let e = Engine::open_in_memory().unwrap();
    e.task_add(&json!({
        "title": "remind+due",
        "due": "2026-07-16T00:00:00Z",
        "remind": "-1h",
    }))
    .expect("an offset remind anchored to a same-call due must be allowed");
}

/// An ABSOLUTE remind needs no anchor at all — only the offset form is
/// due-anchored, so a resolved instant must not be swept into the same
/// refusal.
#[test]
fn add_allows_an_absolute_remind_with_no_due() {
    let e = Engine::open_in_memory().unwrap();
    e.task_add(&json!({ "title": "case2", "remind": "2026-07-20T09:00:00Z" }))
        .expect("an absolute remind needs no due");
}
