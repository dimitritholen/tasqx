//! A task's status: cancelling and reopening, the round trip of every status, and
//! one the reader does not know.

use crate::common::engine;
use crate::support::store_with_an_unrecognized_status;
use serde_json::json;
use tasqx_core::{Engine, ErrorCode};

#[test]
fn task_cancel_closes_active_interval() {
    let e = engine();
    let sid = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();
    e.task_start(&json!({ "ref": sid })).unwrap();

    let res = e.task_cancel(&json!({ "ref": sid })).unwrap();
    assert_eq!(res["status"], "cancelled");

    let got = e.task_get(&json!({ "ref": sid })).unwrap();
    assert_eq!(got["status"], "cancelled");
    // Interval closed: no active tasks remain.
    let active: i64 = e
        .conn()
        .query_row(
            "SELECT COUNT(*) FROM tasks WHERE status='active'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(active, 0);

    // Cancelling a terminal task is a conflict.
    let err = e.task_cancel(&json!({ "ref": sid })).unwrap_err();
    assert_eq!(err.code, ErrorCode::Conflict);
}

#[test]
fn task_reopen_from_done_and_cancelled() {
    let e = engine();
    let s1 = e.task_add(&json!({ "title": "done one" })).unwrap()["short_id"].clone();
    e.task_done(&json!({ "ref": s1 })).unwrap();
    let re = e.task_reopen(&json!({ "ref": s1 })).unwrap();
    assert_eq!(re["status"], "pending");
    assert!(e.task_get(&json!({ "ref": s1 })).unwrap()["completed"].is_null());

    // Reopening a pending task is a conflict.
    let err = e.task_reopen(&json!({ "ref": s1 })).unwrap_err();
    assert_eq!(err.code, ErrorCode::Conflict);

    let s2 = e.task_add(&json!({ "title": "cancelled one" })).unwrap()["short_id"].clone();
    e.task_cancel(&json!({ "ref": s2 })).unwrap();
    let re = e.task_reopen(&json!({ "ref": s2 })).unwrap();
    assert_eq!(re["status"], "pending");
    assert_eq!(
        e.task_get(&json!({ "ref": s2 })).unwrap()["status"],
        "pending"
    );
}

/// A done task is closed; cancelling it would keep its `completed` stamp while
/// silently dropping it out of `report.summary`'s D24 scope. The only way out
/// of `done` is `task.reopen`.
#[test]
fn a_done_task_cannot_be_cancelled() {
    let e = engine();
    let sid = e.task_add(&json!({ "title": "shipped" })).unwrap()["short_id"].clone();
    e.task_done(&json!({ "ref": sid })).unwrap();
    let err = e.task_cancel(&json!({ "ref": sid })).unwrap_err();
    assert_eq!(err.code, ErrorCode::Conflict);
    assert_eq!(
        e.task_get(&json!({ "ref": sid })).unwrap()["status"],
        "done"
    );
}

/// #229 item 15: "cannot reopen a active task" — the transition-conflict
/// message is machine-assembled (`"cannot reopen a {} task"`), and `active`
/// is the one status in the set that starts with a vowel, so it is the one
/// case that reads wrong. `task.start` is what puts a task in the one status
/// `task.reopen` cannot reach from `done`/`cancelled`, which is exactly what
/// makes this reachable rather than theoretical.
#[test]
fn reopening_an_active_task_uses_the_correct_article() {
    let e = engine();
    let sid = e.task_add(&json!({ "title": "grammar" })).unwrap()["short_id"].clone();
    e.task_start(&json!({ "ref": sid })).unwrap();

    let err = e.task_reopen(&json!({ "ref": sid })).unwrap_err();
    assert_eq!(err.code, ErrorCode::Conflict);
    assert!(
        err.message.contains("an active task"),
        "must read \"an active task\", not \"a active task\": {}",
        err.message
    );
}

// ---- status write/read round trip -------------------------------------------

/// Every `Status` variant must be reachable through the API and read back as
/// itself. This closes a silent-corruption path that no test covered.
///
/// The engine WRITES status as bare SQL literals (`SET status='done'`, six of
/// them) while `storage/task_row.rs` READS with `Status::parse(..).unwrap_or(Pending)`.
/// Those are two independent hand-written spellings of the same five names,
/// joined by a fallback that cannot fail loudly. Rename a variant in `types.rs`
/// — exactly what `as_str_and_parse_round_trip` exists to protect against — and
/// the UPDATEs keep emitting the old string, `parse` returns `None`, and every
/// affected row silently becomes `pending`. A finished task would quietly
/// reappear as actionable work, with no error anywhere.
///
/// `as_str_and_parse_round_trip` cannot catch this: it checks the two matches in
/// `types.rs` against each other, never against what the writers actually emit.
/// This drives the real transitions through SQLite instead.
#[test]
fn every_status_survives_a_write_read_round_trip() {
    use tasqx_core::types::Status;

    // Exhaustive: a new variant fails to compile until someone names the
    // transition that reaches it, rather than silently going untested.
    for want in Status::ALL {
        let e = engine();
        let r = match want {
            Status::Triage => e
                .task_add(&json!({ "title": "t", "status": "triage" }))
                .unwrap()["short_id"]
                .clone(),
            Status::Pending => e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone(),
            Status::Backlog => e
                .task_add(&json!({ "title": "t", "wait": "2999-01-01T00:00:00Z" }))
                .unwrap()["short_id"]
                .clone(),
            Status::Active => {
                let r = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();
                e.task_start(&json!({ "ref": r })).unwrap();
                r
            }
            Status::Done => {
                let r = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();
                e.task_done(&json!({ "ref": r })).unwrap();
                r
            }
            Status::Cancelled => {
                let r = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();
                e.task_cancel(&json!({ "ref": r })).unwrap();
                r
            }
        };

        let got = e.task_get(&json!({ "ref": r })).unwrap();
        assert_eq!(
            got["status"],
            want.as_str(),
            "a {} task did not read back as {} — the write literal and \
             Status::as_str have diverged, and the read fallback hid it",
            want.as_str(),
            want.as_str()
        );
    }
}

/// The transitions back out of a terminal state, for the same reason: `stop` and
/// `reopen` each carry their own `SET status='pending'` literal, and the silent
/// read fallback is *also* `Pending` — so a desync in exactly these two writes
/// would be invisible to the round trip above, which only ever asserts the
/// happy value they coincidentally share.
#[test]
fn stop_and_reopen_write_a_readable_pending() {
    use tasqx_core::types::Status;
    let e = engine();

    let started = e.task_add(&json!({ "title": "a" })).unwrap()["short_id"].clone();
    e.task_start(&json!({ "ref": started })).unwrap();
    e.task_stop(&json!({ "ref": started })).unwrap();
    assert_eq!(
        e.task_get(&json!({ "ref": started })).unwrap()["status"],
        Status::Pending.as_str()
    );

    let finished = e.task_add(&json!({ "title": "b" })).unwrap()["short_id"].clone();
    e.task_done(&json!({ "ref": finished })).unwrap();
    e.task_reopen(&json!({ "ref": finished })).unwrap();
    assert_eq!(
        e.task_get(&json!({ "ref": finished })).unwrap()["status"],
        Status::Pending.as_str()
    );
}

/// Every read path stays open. `export` matters most: it is the only way to get
/// data out of a store the reader dislikes, so making it fail leaves a user who
/// hit the *old* bug unable to read OR rescue their tasks.
#[test]
fn an_unrecognized_status_still_lists_shows_and_exports() {
    let (e, sid) = store_with_an_unrecognized_status();

    let list = e
        .task_list(&json!({}))
        .expect("list must survive an unreadable status");
    assert_eq!(
        list["tasks"].as_array().unwrap().len(),
        1,
        "the row must not vanish either"
    );
    let shown = e
        .task_get(&json!({ "ref": sid }))
        .expect("show must survive it");
    let exported = e
        .store_export(&json!({}))
        .expect("export is the escape hatch; it must survive");

    // The stored bytes reach the export verbatim — a rescue that silently
    // rewrote the value would lose the only evidence of what went wrong.
    assert_eq!(exported["tasks"][0]["status"], json!("Done"));
    assert_eq!(list["tasks"][0]["status"], json!("Done"));
    assert_eq!(shown["status"], json!("Done"));
}

/// The anomaly is *reported*, not laundered. Calling it `pending` invents open
/// work out of a row nobody could read, with `completed` still set and nothing
/// on any surface saying so — the exact bug this cluster set out to fix.
#[test]
fn an_unrecognized_status_is_reported_rather_than_passed_off_as_pending() {
    let (e, sid) = store_with_an_unrecognized_status();
    for (surface, task) in [
        ("task.get", e.task_get(&json!({ "ref": sid })).unwrap()),
        (
            "task.list",
            e.task_list(&json!({})).unwrap()["tasks"][0].clone(),
        ),
        (
            "store.export",
            e.store_export(&json!({})).unwrap()["tasks"][0].clone(),
        ),
    ] {
        assert_ne!(
            task["status"],
            json!("pending"),
            "{surface} laundered the anomaly"
        );
        assert_eq!(
            task["status_unrecognized"],
            json!(true),
            "{surface} must flag the anomaly for machine consumers: {task}"
        );
    }
}

/// The asymmetry is the point: refuse bad data at the door, never become unable
/// to read data already inside. Re-importing the rescue export therefore fails
/// loudly and names the value, which is what tells the user what to edit.
#[test]
fn the_rescue_export_is_still_refused_on_the_way_back_in() {
    let (e, _) = store_with_an_unrecognized_status();
    let exported = e.store_export(&json!({})).unwrap();
    let err = Engine::open_in_memory()
        .unwrap()
        .store_import(&exported)
        .expect_err("store.import must stay strict");
    assert!(
        err.message.contains("Done"),
        "the error must name the value: {}",
        err.message
    );
}
