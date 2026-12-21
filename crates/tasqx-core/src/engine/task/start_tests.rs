//! `task.start`: a task already running, and the backlog refusal.

use super::*;

/// Finding #9 (audit-2026-09): a re-`start` on an already-active task
/// answered exactly the same "Started" line as a genuine start, so a human
/// re-running a lost command could not tell whether the timer had just
/// been reset. The idempotent path must SAY it changed nothing.
#[test]
fn restarting_an_active_task_says_it_was_already_running() {
    let e = Engine::open_in_memory().unwrap();
    e.task_add(&json!({ "title": "restart" })).unwrap();
    let first = e.task_start(&json!({ "ref": 1 })).unwrap();
    assert_eq!(first["already_running"], json!(false));

    let second = e.task_start(&json!({ "ref": 1 })).unwrap();
    assert_eq!(second["already_running"], json!(true));
    assert_eq!(
        second["interval_started"], first["interval_started"],
        "the timer must not have reset"
    );
}

/// A backlog task refuses `done`/`start` with a message that stops at the
/// transition table and names no way out — every other refusal in this
/// tool names the verb that gets a caller unstuck (`undo`'s messages,
/// `tasqx init {name}` for an unknown project). Reproduces tasqx audit
/// #160: the message must name the field still holding a future date and
/// the exact `--clear` command that releases the task.
#[test]
fn a_backlog_refusal_names_the_field_and_the_escape() {
    let e = Engine::open_in_memory().unwrap();
    e.task_add(&json!({ "title": "call the bank", "scheduled": "2999-12-01" }))
        .unwrap();

    let err = e.task_done(&json!({ "ref": 1 })).unwrap_err();
    assert!(
        err.message.contains("scheduled") && err.message.contains("2999-12-01"),
        "refusal must name the field and its date, got: {}",
        err.message
    );
    assert!(
        err.message.contains("--clear scheduled"),
        "refusal must name the exact escape, got: {}",
        err.message
    );

    let err = e.task_start(&json!({ "ref": 1 })).unwrap_err();
    assert!(
        err.message.contains("--clear scheduled"),
        "task.start's refusal must name the same escape, got: {}",
        err.message
    );
}

/// Both deferring fields, both named — clearing only one leaves the task
/// in `backlog` and a message naming only `wait` would send the caller
/// back into the same refusal.
#[test]
fn a_backlog_refusal_names_both_fields_when_both_defer_it() {
    let e = Engine::open_in_memory().unwrap();
    e.task_add(&json!({
        "title": "call the bank",
        "wait": "2999-06-01",
        "scheduled": "2999-12-01",
    }))
    .unwrap();

    let err = e.task_done(&json!({ "ref": 1 })).unwrap_err();
    assert!(
        err.message.contains("--clear wait") && err.message.contains("--clear scheduled"),
        "refusal must name both escapes, got: {}",
        err.message
    );
}
