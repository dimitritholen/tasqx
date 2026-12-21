//! The transitions of a task: start, stop, done, cancel and reopen, and the wait
//! or schedule that parks one in backlog.

use crate::common::{count, engine};
use rusqlite::params;
use serde_json::{json, Value};
use tasqx_core::{Engine, ErrorCode};

// ---- lifecycle --------------------------------------------------------------

#[test]
fn lifecycle_start_stop_done() {
    let e = engine();
    let sid = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();

    let started = e.task_start(&json!({ "ref": sid })).unwrap();
    assert_eq!(started["status"], "active");

    let stopped = e.task_stop(&json!({ "ref": sid })).unwrap();
    assert_eq!(stopped["status"], "pending");

    let done = e.task_done(&json!({ "ref": sid })).unwrap();
    assert_eq!(done["status"], "done");
    assert!(done["completed"].is_string());
}

/// The whole transition table, every verb from every status, pinned here in
/// `tasqx-core`. Before this was a matrix it tried two cells (stop and start
/// on a done task), so widening `task_stop` to accept pending/backlog or
/// `task_done` to accept a terminal status survived this crate and was caught
/// only by fixtures in other crates.
#[test]
fn invalid_transition_returns_conflict() {
    type Verb = fn(&Engine, &Value) -> Result<Value, tasqx_core::ApiError>;
    let verbs: [(&str, Verb, &str); 5] = [
        ("start", Engine::task_start, "active"),
        ("stop", Engine::task_stop, "pending"),
        ("done", Engine::task_done, "done"),
        ("cancel", Engine::task_cancel, "cancelled"),
        ("reopen", Engine::task_reopen, "pending"),
    ];
    // (from, verbs that are allowed from it). Everything else is a conflict.
    // `start` on an active task is D105's idempotent observation.
    let table: [(&str, &[&str]); 5] = [
        ("backlog", &["cancel"]),
        ("pending", &["start", "done", "cancel"]),
        ("active", &["start", "stop", "done", "cancel"]),
        ("done", &["reopen"]),
        ("cancelled", &["reopen"]),
    ];

    for (from, allowed) in table {
        for (verb, call, lands_in) in verbs {
            let e = engine();
            // `wait` in the future is what parks a task in `backlog`.
            let add = if from == "backlog" {
                json!({ "title": "t", "wait": "2999-01-01T00:00:00Z" })
            } else {
                json!({ "title": "t" })
            };
            let sid = e.task_add(&add).unwrap()["short_id"].clone();
            let r = json!({ "ref": sid });
            match from {
                "active" => drop(e.task_start(&r).unwrap()),
                "done" => drop(e.task_done(&r).unwrap()),
                "cancelled" => drop(e.task_cancel(&r).unwrap()),
                _ => {}
            }
            assert_eq!(
                e.task_get(&r).unwrap()["status"],
                from,
                "fixture must actually be {from}"
            );

            let got = call(&e, &r);
            if allowed.contains(&verb) {
                assert!(got.is_ok(), "{verb} from {from} must be allowed: {got:?}");
                assert_eq!(
                    e.task_get(&r).unwrap()["status"],
                    lands_in,
                    "{verb} from {from}"
                );
            } else {
                let err = got.expect_err(&format!("{verb} from {from} must be refused"));
                assert_eq!(err.code, ErrorCode::Conflict, "{verb} from {from}");
                assert_eq!(
                    e.task_get(&r).unwrap()["status"],
                    from,
                    "a refused {verb} changes nothing"
                );
            }
        }
    }
}

#[test]
fn start_autostops_previous_active() {
    // D6: single active by default.
    let e = engine();
    let a = e.task_add(&json!({ "title": "a" })).unwrap()["short_id"].clone();
    let b = e.task_add(&json!({ "title": "b" })).unwrap()["short_id"].clone();

    e.task_start(&json!({ "ref": a })).unwrap();
    e.task_start(&json!({ "ref": b })).unwrap();

    // Exactly one active task, and it is b.
    assert_eq!(
        count(&e, "SELECT COUNT(*) FROM tasks WHERE status='active'"),
        1
    );
    let a_status: String = e
        .conn()
        .query_row(
            "SELECT status FROM tasks WHERE short_id = ?1",
            params![a.as_i64().unwrap()],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(a_status, "pending");
}

#[test]
fn wait_in_future_starts_in_backlog() {
    let e = engine();
    let r = e
        .task_add(&json!({ "title": "later", "wait": "2999-01-01T00:00:00Z" }))
        .unwrap();
    assert_eq!(r["status"], "backlog");
}

// ---- task.modify status is not a lifecycle backdoor -------------------------

#[test]
fn modify_status_only_permits_cancel() {
    let e = engine();
    let sid = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();

    // Arbitrary lifecycle jumps via modify are rejected — no backdoor around
    // the start/stop/done state machine.
    let bad = e
        .task_modify(&json!({ "ref": sid, "set": { "status": "active" } }))
        .unwrap_err();
    assert_eq!(bad.code, ErrorCode::BadRequest);
    let bad2 = e
        .task_modify(&json!({ "ref": sid, "set": { "status": "done" } }))
        .unwrap_err();
    assert_eq!(bad2.code, ErrorCode::BadRequest);

    // Cancellation is the one sanctioned status edit (DESIGN §7).
    let ok = e
        .task_modify(&json!({ "ref": sid, "set": { "status": "cancelled" } }))
        .unwrap();
    assert!(ok["_rev"].is_i64());
    let st: String = e
        .conn()
        .query_row(
            "SELECT status FROM tasks WHERE short_id = ?1",
            params![sid.as_i64().unwrap()],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(st, "cancelled");

    // Cancelling an already-terminal task is a conflict.
    let conflict = e
        .task_modify(&json!({ "ref": sid, "set": { "status": "cancelled" } }))
        .unwrap_err();
    assert_eq!(conflict.code, ErrorCode::Conflict);
}

#[test]
fn modify_cancel_closes_active_interval() {
    // Cancelling a running task must close its open interval and clear
    // active_since, exactly as stop/done do — leaving no orphan `active` state.
    let e = engine();
    let sid = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();
    e.task_start(&json!({ "ref": sid })).unwrap();

    e.task_modify(&json!({ "ref": sid, "set": { "status": "cancelled" } }))
        .unwrap();

    assert_eq!(
        count(&e, "SELECT COUNT(*) FROM tasks WHERE status='active'"),
        0
    );
    let active_since: Option<String> = e
        .conn()
        .query_row(
            "SELECT active_since FROM tasks WHERE short_id = ?1",
            params![sid.as_i64().unwrap()],
            |r| r.get(0),
        )
        .unwrap();
    assert!(active_since.is_none());
}

// ---- B1: backlog -> pending when the wait/scheduled instant passes ----------

/// DESIGN's `backlog --> pending: wait/schedule reached` transition, from the
/// only angle a user has: what the read surfaces say. A task parked behind a
/// future `wait` was invisible forever — moving the wait into the past left it
/// in `backlog`, out of the default view, with no verb able to release it.
#[test]
fn a_passed_wait_releases_the_task_to_pending() {
    let e = engine();
    let sid = e
        .task_add(&json!({ "title": "waiter", "wait": "2999-01-01T00:00:00Z" }))
        .unwrap()["short_id"]
        .clone();

    e.task_modify(&json!({ "ref": sid, "set": { "wait": "2020-01-01T00:00:00Z" } }))
        .unwrap();

    let got = e.task_get(&json!({ "ref": sid })).unwrap();
    assert_eq!(
        got["status"], "pending",
        "task.get must report the released status"
    );

    let listed = e.task_list(&json!({ "filter": "" })).unwrap();
    assert_eq!(
        listed["tasks"][0]["status"], "pending",
        "task.list must agree with task.get"
    );

    // And it must be startable — the guard reads the same status the user sees.
    assert_eq!(
        e.task_start(&json!({ "ref": sid })).unwrap()["status"],
        "active"
    );
}

/// A future `scheduled` holds the task in the backlog just like `wait` does,
/// and neither release happens while the instant is still ahead.
#[test]
fn a_future_scheduled_still_holds_the_task_in_backlog() {
    let e = engine();
    let sid = e
        .task_add(&json!({ "title": "soon", "scheduled": "2999-01-01T00:00:00Z" }))
        .unwrap()["short_id"]
        .clone();
    assert_eq!(
        e.task_get(&json!({ "ref": sid })).unwrap()["status"],
        "backlog"
    );

    e.task_modify(&json!({ "ref": sid, "set": { "scheduled": "2020-01-01T00:00:00Z" } }))
        .unwrap();
    assert_eq!(
        e.task_get(&json!({ "ref": sid })).unwrap()["status"],
        "pending"
    );
}

/// #157, amending D29: `task.modify <ref> {set:{wait:<future>}}` on an
/// already-`pending` task used to print the new value and change nothing
/// else — the task stayed fully visible in `list` for the whole deferred
/// span, unlike `task.add` with the identical `wait`, which parks the task in
/// `backlog` immediately. `task.modify` itself never touches the `status`
/// column (see its handler); this closes purely by extending the read-side
/// derivation every load already goes through, so no new write path exists.
#[test]
fn a_future_wait_set_by_modify_parks_an_already_pending_task_in_backlog() {
    let e = engine();
    let sid = e.task_add(&json!({ "title": "modwait" })).unwrap()["short_id"].clone();
    assert_eq!(
        e.task_get(&json!({ "ref": sid })).unwrap()["status"],
        "pending",
        "no wait yet: an ordinary pending task"
    );

    e.task_modify(&json!({ "ref": sid, "set": { "wait": "2999-01-01T00:00:00Z" } }))
        .unwrap();

    let got = e.task_get(&json!({ "ref": sid })).unwrap();
    assert_eq!(
        got["status"], "backlog",
        "task.get must report the same status `add` would have given this wait"
    );

    let listed = e.task_list(&json!({ "filter": "status:pending" })).unwrap();
    assert_eq!(
        listed["count"], 0,
        "task.list must agree with task.get: not in the pending set any more"
    );

    // Clearing the wait releases it again — the derivation is total, not a
    // one-way trapdoor.
    e.task_modify(&json!({ "ref": sid, "set": { "wait": Value::Null } }))
        .unwrap();
    assert_eq!(
        e.task_get(&json!({ "ref": sid })).unwrap()["status"],
        "pending"
    );
}

/// The recurrence spawn computes the same rule on the shifted timestamps, so it
/// must reach the same answer: an instance whose shifted `wait` has already
/// passed is actionable, not parked.
#[test]
fn a_spawned_instance_is_parked_or_released_by_its_shifted_wait() {
    // `next_after` collapses missed slots, so the spawned `due` always lands
    // within one day *after* now. The wait rides along at the same offset, so
    // the offset alone decides the answer — no wall clock in the assertion.
    for (wait, expect) in [
        ("2020-01-08T12:00:00Z", "pending"),
        ("2020-01-15T12:00:00Z", "backlog"),
    ] {
        let e = engine();
        let sid = e
            .task_add(&json!({
                "title": "daily",
                "due": "2020-01-10T12:00:00Z",
                "recurrence": "every 1 days",
            }))
            .unwrap()["short_id"]
            .clone();
        // `wait` is due-2d in the first case, due+5d in the second — the
        // latter is `wait` AFTER `due`, which `task.add` now refuses (#141:
        // it hides a task past its own deadline). This fixture is not
        // exercising that refusal; it is exercising what the SPAWN carries
        // forward once the offset already exists on a task, the same way
        // `store_with_an_unrecognized_status` (reports/summary_tests.rs) reaches a
        // shape no current writer can produce — so it is written directly,
        // bypassing the guard, rather than through `task.add`.
        e.conn()
            .execute(
                "UPDATE tasks SET wait = ?1 WHERE short_id = ?2",
                params![wait, sid.as_i64().unwrap()],
            )
            .unwrap();
        e.task_done(&json!({ "ref": sid })).unwrap();

        let listed = e
            .task_list(&json!({ "filter": format!("status:{expect}") }))
            .unwrap();
        assert_eq!(listed["count"], 1, "wait {wait} => {expect}, got {listed}");
    }
}

/// `task.reopen` reports what it put back into `blocked`, the way `task.done`
/// reports what it released.
///
/// The reported failure: completing #1 answered `unblocked: [2]`, reopening it
/// answered `{short_id, status}`, and #2 went back to blocked with nothing
/// saying so. An agent that reopens a task it closed too early was removing
/// work from its own actionable set unannounced.
#[test]
fn reopen_names_the_dependents_it_put_back_into_blocked() {
    let e = Engine::open_in_memory().expect("open");
    e.task_add(&json!({ "title": "blocker" })).expect("add");
    e.task_add(&json!({ "title": "dependent" })).expect("add");
    e.task_add(&json!({ "title": "unrelated" })).expect("add");
    e.dependency_add(&json!({ "ref": 2, "depends_on": 1 }))
        .expect("dep");

    let done = e.task_done(&json!({ "ref": 1 })).expect("done");
    assert_eq!(done["unblocked"], json!([2]), "completing releases #2");

    let back = e.task_reopen(&json!({ "ref": 1 })).expect("reopen");
    assert_eq!(
        back["blocked"],
        json!([2]),
        "reopening the blocker puts #2 back, and has to say so"
    );
}

/// Only the dependents that actually flipped, and only the open ones.
///
/// A dependent held by a SECOND unresolved blocker was blocked before this
/// reopen and is blocked after it: nothing changed for it, so naming it would
/// be a claim the caller could not act on. A dependent that is itself done is
/// not waiting on anything.
#[test]
fn reopen_names_only_the_dependents_whose_state_actually_changed() {
    let e = Engine::open_in_memory().expect("open");
    for title in [
        "blocker",
        "other blocker",
        "flips",
        "already stuck",
        "closed",
    ] {
        e.task_add(&json!({ "title": title })).expect("add");
    }
    // #3 waits on #1 alone; #4 waits on #1 AND #2 (open); #5 waits on #1 but is done.
    e.dependency_add(&json!({ "ref": 3, "depends_on": 1 }))
        .expect("dep");
    e.dependency_add(&json!({ "ref": 4, "depends_on": 1 }))
        .expect("dep");
    e.dependency_add(&json!({ "ref": 4, "depends_on": 2 }))
        .expect("dep");
    e.dependency_add(&json!({ "ref": 5, "depends_on": 1 }))
        .expect("dep");
    e.task_done(&json!({ "ref": 1 })).expect("done blocker");
    e.task_done(&json!({ "ref": 5 })).expect("done dependent");

    let back = e.task_reopen(&json!({ "ref": 1 })).expect("reopen");
    assert_eq!(
        back["blocked"],
        json!([3]),
        "#4 was already blocked by #2 and #5 is closed; only #3 flipped"
    );
}

/// A reopen that releases nothing still answers the key, empty.
///
/// Absent-when-empty would make every client branch on presence for a list
/// that is empty most of the time — the shape D63 rejected for
/// `annotations_next_offset`.
#[test]
fn reopen_answers_an_empty_blocked_list_rather_than_omitting_it() {
    let e = Engine::open_in_memory().expect("open");
    e.task_add(&json!({ "title": "alone" })).expect("add");
    e.task_done(&json!({ "ref": 1 })).expect("done");
    let back = e.task_reopen(&json!({ "ref": 1 })).expect("reopen");
    assert_eq!(back["blocked"], json!([]));
}
