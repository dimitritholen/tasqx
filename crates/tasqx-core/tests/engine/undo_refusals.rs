//! What `event.revert` refuses whatever the op: one it does not know or does not
//! take back, an empty log, and a store that has moved on.

use crate::common::{count, engine};
use crate::support::undo_fixture;
use rusqlite::params;
use serde_json::json;
use tasqx_core::ErrorCode;

/// An op this build has never heard of (a store written by a newer tasqx, D12)
/// must refuse by name and say it is unknown, not be given a guessed inverse.
/// No in-repo call writes such an op, so the event is seeded directly.
#[test]
fn undo_refuses_an_op_this_build_has_never_heard_of() {
    let e = engine();
    undo_fixture(&e);
    e.conn()
        .execute(
            "INSERT INTO events (id, entity, entity_id, op, payload, ts, actor) \
             SELECT 'zzz-future', 'task', id, 'task.teleport', '{}', '2030-01-01T00:00:00Z', 'user' \
             FROM tasks WHERE title = 'Ship v1'",
            [],
        )
        .expect("seed an event from a newer tasqx");
    let events_before = count(&e, "SELECT COUNT(*) FROM events");

    let err = e
        .event_revert_with(&json!({}))
        .expect_err("an unknown op must refuse, not guess an inverse");

    assert_eq!(err.code, ErrorCode::Conflict, "{}", err.message);
    assert!(
        err.message.contains("`task.teleport`"),
        "the refusal must name the op it will not reverse: {}",
        err.message
    );
    assert!(
        err.message.contains("never seen"),
        "the refusal must say the op is unknown to this build: {}",
        err.message
    );
    assert_eq!(
        count(&e, "SELECT COUNT(*) FROM events"),
        events_before,
        "a refused undo wrote an event"
    );
}

/// Rule 2's refusal path, and the reason it names the op rather than saying
/// "cannot undo that": every one of these has a different way back, and a
/// refusal that does not say which one leaves the user guessing at a store they
/// have just changed by accident.
///
/// The three chosen are the three whole classes of refusal: an operation whose
/// event records the NEW values only (`modify`), one whose effect is compound
/// (`done` — recurrence spawn plus token measurement), and one that cannot be
/// reversed without deleting a row the log still names (`add`).
#[test]
fn undo_refuses_an_operation_outside_the_closed_set_and_names_the_way_back() {
    for (setup, op, way_back) in [
        ("start", "start", "tasqx stop"),
        ("reopen", "reopen", "tasqx done"),
        ("add", "add", "tasqx cancel"),
    ] {
        let e = engine();
        let (task, _) = undo_fixture(&e);
        let by_ref = json!({ "ref": task["short_id"].clone() });
        match setup {
            "start" => {
                e.task_start(&by_ref).expect("start");
            }
            "reopen" => {
                e.task_done(&by_ref).expect("done");
                e.task_reopen(&by_ref).expect("reopen");
            }
            // `add` needs no setup: the fixture's own last event is the tag.add,
            // so add one more task and its `add` is the newest event.
            _ => {
                e.task_add(&json!({ "title": "oops" })).expect("add");
            }
        }
        let events_before = count(&e, "SELECT COUNT(*) FROM events");

        let err = e
            .event_revert_with(&json!({}))
            .expect_err("an op outside the closed set must refuse, not guess an inverse");

        assert_eq!(err.code, ErrorCode::Conflict, "{}", err.message);
        assert!(
            err.message.contains(&format!("`{op}`")),
            "the refusal must name the operation it will not reverse: {}",
            err.message
        );
        assert!(
            err.message.contains(way_back),
            "the refusal must say what DOES take it back (expected `{way_back}`): {}",
            err.message
        );
        assert!(
            err.message.contains("tag.remove"),
            "the refusal must publish the closed set, or there is no way to learn it: {}",
            err.message
        );
        assert_eq!(
            count(&e, "SELECT COUNT(*) FROM events"),
            events_before,
            "a refused undo wrote an event — the daemon would push it as a change"
        );
    }
}

/// There is no redo, and the reason is not squeamishness: `undo` reaches only
/// the newest event, so undoing an undo would toggle one change back and forth
/// forever. The refusal has to say that, because a second `tasqx undo` is
/// exactly what a user reaches for when the first one was not enough.
#[test]
fn undoing_an_undo_refuses_rather_than_toggling_forever() {
    let e = engine();
    let (task, _) = undo_fixture(&e);
    e.tag_remove(&json!({ "ref": task["short_id"].clone(), "tags": ["api"] }))
        .expect("tag.remove");
    e.event_revert_with(&json!({})).expect("the first undo");

    let err = e
        .event_revert_with(&json!({}))
        .expect_err("undo of an undo must refuse");
    assert_eq!(err.code, ErrorCode::Conflict, "{}", err.message);
    assert!(
        err.message.contains("`undo`") && err.message.contains("no redo"),
        "the refusal must name the op and say there is no redo: {}",
        err.message
    );
    assert_eq!(
        e.task_get(&json!({ "ref": task["short_id"].clone() }))
            .unwrap()["tags"],
        json!(["api", "release"]),
        "the refused second undo must have changed nothing"
    );
}

/// An empty log is `not_found`, not a silent success. "There was nothing to
/// undo" and "I undid something" are different answers, and exit 4 is the only
/// thing a script can branch on.
#[test]
fn undo_on_an_empty_log_is_not_found() {
    let e = engine();
    let err = e
        .event_revert_with(&json!({}))
        .expect_err("an empty log has nothing to undo");
    assert_eq!(err.code, ErrorCode::NotFound, "{}", err.message);
    assert!(err.message.contains("nothing to undo"), "{}", err.message);
}

/// The inverses are exact because nothing can have happened since the newest
/// event — so when the store says otherwise, undo has to stop rather than write
/// a "restoration" that restores nothing. This drives the store out of step the
/// only way that is possible (an external SQLite writer) and checks the refusal
/// names the tag that is already back.
#[test]
fn undo_refuses_when_the_effect_it_would_reverse_is_already_gone() {
    let e = engine();
    let (task, _) = undo_fixture(&e);
    e.tag_remove(&json!({ "ref": task["short_id"].clone(), "tags": ["api"] }))
        .expect("tag.remove");
    // An external writer puts the tag back without touching the log — exactly
    // what another process editing the SQLite file does.
    e.tag_add(&json!({ "ref": task["short_id"].clone(), "tags": ["api"] }))
        .expect("tag.add");
    // By append order, not by id (#422), like the sibling above and like `undo`
    // itself: the row to drop is the one written LAST, and the highest id is
    // only the same row while no import has ever put a foreign one in the log.
    e.conn()
        .execute(
            "DELETE FROM events WHERE op = 'tag.add' AND rowid = (SELECT MAX(rowid) FROM events)",
            [],
        )
        .expect("drop the event so `tag.remove` is newest again");
    let events_before = count(&e, "SELECT COUNT(*) FROM events");

    let err = e
        .event_revert_with(&json!({}))
        .expect_err("undo must not report restoring a tag that is already attached");
    assert_eq!(err.code, ErrorCode::Conflict, "{}", err.message);
    assert!(
        err.message.contains("`api`"),
        "the refusal must name the tag that is already back: {}",
        err.message
    );
    assert_eq!(
        count(&e, "SELECT COUNT(*) FROM events"),
        events_before,
        "a refused undo wrote an event"
    );
}

/// The one inverse that writes a graph edge must run the acyclicity check every
/// other writer of that table runs, instead of inheriting "nothing can have
/// happened since" — because the three siblings beside it each decline to
/// inherit exactly that, and this is the one where being wrong is unrepairable.
///
/// An external writer inserts the REVERSE edge while the forward one is gone.
/// `dependency.add` refuses to mint that pair with `conflict`; undo restoring the
/// forward edge would mint it at exit 0, and two tasks that block each other are
/// `blocked: true` forever — no verb unblocks a cycle. This is D16's shipped
/// corruption (`store.import` skipping the same guard) arriving by a second door.
#[test]
fn undo_refuses_to_restore_a_dependency_edge_that_would_close_a_cycle() {
    let e = engine();
    let (task, blocker) = undo_fixture(&e);
    let edge = json!({
        "ref": task["short_id"].clone(),
        "depends_on": blocker["short_id"].clone(),
    });
    e.dependency_add(&edge).expect("dependency.add");
    e.dependency_remove(&edge).expect("dependency.remove");

    // The external SQLite writer this whole family of refusals exists for: the
    // reverse edge goes in without an event, so `dependency.remove` is still the
    // newest thing in the log and undo will aim at it.
    e.conn()
        .execute(
            "INSERT INTO dependencies (task_id, depends_on_id) \
             VALUES ((SELECT id FROM tasks WHERE short_id = ?1), \
                     (SELECT id FROM tasks WHERE short_id = ?2))",
            params![
                blocker["short_id"].as_i64().unwrap(),
                task["short_id"].as_i64().unwrap()
            ],
        )
        .expect("seed the reverse edge behind the log's back");
    // The API's own verdict on the pair, stated here rather than assumed: this
    // is the edge undo is about to be asked to write.
    let refused = e
        .dependency_add(&edge)
        .expect_err("precondition: dependency.add refuses this edge as a cycle");
    assert_eq!(refused.code, ErrorCode::Conflict, "{}", refused.message);
    let events_before = count(&e, "SELECT COUNT(*) FROM events");

    let err = e
        .event_revert_with(&json!({}))
        .expect_err("undo must not insert an edge the API refuses as a cycle");

    assert_eq!(err.code, ErrorCode::Conflict, "{}", err.message);
    assert!(
        err.message.contains(&format!("#{}", blocker["short_id"]))
            && err.message.contains(&format!("#{}", task["short_id"])),
        "the refusal must name both tasks in the cycle it will not close: {}",
        err.message
    );
    assert_eq!(
        count(&e, "SELECT COUNT(*) FROM dependencies"),
        1,
        "the refused undo inserted the edge anyway — both tasks now block each other \
         and no verb unblocks a cycle"
    );
    assert_eq!(
        count(&e, "SELECT COUNT(*) FROM events"),
        events_before,
        "a refused undo wrote an event"
    );
    assert_eq!(
        e.task_get(&json!({ "ref": task["short_id"].clone() }))
            .unwrap()["depends_on"],
        json!([]),
        "the store must be exactly as the refusal found it"
    );
}
