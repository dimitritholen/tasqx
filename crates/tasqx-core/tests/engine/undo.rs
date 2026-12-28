//! `event.revert`: which write it takes back, and what is there again after it.

use crate::common::{count, engine};
use crate::support::undo_fixture;
use rusqlite::params;
use serde_json::{json, Value};
use tasqx_core::{dispatch, Engine, ErrorCode};

/// The whole shape of an undo, on the op whose inverse is exact by construction
/// (D52's all-or-nothing pre-check): the tag comes back, the answer NAMES what
/// it undid, and — rule 1 — the original event is still in the log with a fresh
/// `undo` event behind it rather than in place of it.
#[test]
fn undo_puts_a_removed_tag_back_and_says_what_it_undid() {
    let e = engine();
    let (task, _) = undo_fixture(&e);
    let by_ref = json!({ "ref": task["short_id"].clone() });
    e.tag_remove(&json!({ "ref": task["short_id"].clone(), "tags": ["api"] }))
        .expect("tag.remove");
    let rev_before = e.task_get(&by_ref).unwrap()["_rev"].as_i64().unwrap();
    let events_before = count(&e, "SELECT COUNT(*) FROM events");

    let out = e.event_revert_with(&json!({})).expect("undo");

    assert_eq!(
        e.task_get(&by_ref).unwrap()["tags"],
        json!(["api", "release"]),
        "the tag must be back in the store, not only in the answer"
    );
    // Rule 4: it says what it undid, naming the task and the operation.
    assert_eq!(out["reverted"]["op"], "tag.remove");
    assert_eq!(out["short_id"], task["short_id"]);
    assert_eq!(
        out["title"], "Ship v1",
        "a short_id alone is not something anyone recognizes at a glance"
    );
    assert_eq!(out["restored"]["tags"], json!(["api"]));
    assert_eq!(
        e.task_get(&by_ref).unwrap()["_rev"],
        json!(rev_before + 1),
        "undo really changed the task, so a client's expected_rev must move with it"
    );

    // Rule 1: APPEND, never rewrite. The `tag.remove` row is untouched and a new
    // `undo` row sits behind it naming the event it reversed.
    assert_eq!(
        count(&e, "SELECT COUNT(*) FROM events"),
        events_before + 1,
        "undo must add one event, not remove the one it reversed"
    );
    assert_eq!(
        count(&e, "SELECT COUNT(*) FROM events WHERE op='tag.remove'"),
        1,
        "the reversed event was deleted — every consumer of the log (D3 sync, \
         `event.list`, the daemon feed) has just been lied to about what happened"
    );
    let logged = e
        .event_list(&json!({ "ref": task["short_id"].clone(), "limit": 1 }))
        .unwrap();
    assert_eq!(logged["events"][0]["op"], "undo");
    assert_eq!(
        logged["events"][0]["payload"]["reverted"], out["reverted"]["event"],
        "the compensating event must name the event it reversed, or the log cannot \
         be read as `X happened, then it was undone`"
    );
    assert_eq!(logged["events"][0]["payload"]["reverted_op"], "tag.remove");
}

/// A pending task with a closed, backdated interval, and the `stop` answer.
fn undo_stopped_fixture(e: &Engine) -> Value {
    let (task, _) = undo_fixture(e);
    let by_ref = json!({ "ref": task["short_id"].clone() });
    e.task_start(&by_ref).expect("start");
    e.conn()
        .execute(
            "UPDATE tasks SET active_since = '2020-01-01T00:00:00Z' WHERE short_id = ?1",
            params![task["short_id"].as_i64().unwrap()],
        )
        .expect("backdate the interval so it has measurable length");
    e.task_stop(&by_ref).expect("stop")
}

/// stop: the interval reopens, the seconds it folded in come back off, and the
/// interval starts where it did before.
#[test]
fn undo_reopens_the_interval_a_stop_closed() {
    let e = engine();
    let stopped = undo_stopped_fixture(&e);
    assert!(
        count(
            &e,
            "SELECT tracked_seconds FROM tasks WHERE title = 'Ship v1'"
        ) > 0,
        "precondition: the stop tracked time"
    );

    let out = e.event_revert_with(&json!({})).expect("undo the stop");
    assert_eq!(out["reverted"]["op"], "stop");
    assert_eq!(out["restored"]["tracked"], stopped["tracked"]);
    // The instant the interval was backdated to.
    assert_eq!(out["restored"]["interval_started"], "2020-01-01T00:00:00Z");
    assert_eq!(
        e.task_get(&json!({ "ref": out["short_id"].clone() }))
            .unwrap()["status"],
        "active",
        "the interval must be open again"
    );
    // Read straight out of the column rather than off the rendered `tracked`
    // string: an ISO duration would round the claim.
    assert_eq!(
        count(
            &e,
            "SELECT tracked_seconds FROM tasks WHERE title = 'Ship v1'"
        ),
        0,
        "the seconds `stop` folded into the total must come back off, exactly — \
         that is the number every report reads"
    );
}

/// The `active_since` of the running task, as the row holds it.
fn undo_active_since(e: &Engine) -> String {
    let read = "SELECT active_since FROM tasks WHERE status = 'active'";
    e.conn().query_row(read, [], |r| r.get(0)).expect("a clock")
}

/// #294: the clock an undo reopens has the start it had before the stop, to the
/// last digit, so it is still the clock its `start` event opened.
#[test]
fn undo_of_a_stop_restores_the_exact_start_of_the_clock() {
    let e = engine();
    let (task, _) = undo_fixture(&e);
    let by_ref = json!({ "ref": task["short_id"].clone() });
    e.task_start(&by_ref).expect("start");
    let exact = "2020-01-01T00:00:00.1234567Z";
    e.conn()
        .execute(
            "UPDATE tasks SET active_since = ?1 WHERE status = 'active'",
            params![exact],
        )
        .expect("a start with a fraction of a second");
    e.task_stop(&by_ref).expect("stop");

    let out = e.event_revert_with(&json!({})).expect("undo the stop");
    assert_eq!(undo_active_since(&e), exact);
    assert_eq!(out["restored"]["interval_started"], exact);
}

/// #294: a `stop` from before the payload named the interval's start (D189)
/// still reopens, at the event's second minus what it tracked.
#[test]
fn undo_of_an_older_stop_computes_the_start_of_the_clock() {
    let e = engine();
    undo_stopped_fixture(&e);
    e.conn()
        .execute(
            r#"UPDATE events SET ts = '2020-01-01T02:00:00.5Z',
               payload = '{"tracked":"PT1H"}' WHERE op = 'stop'"#,
            [],
        )
        .expect("the event as an older build wrote it");

    e.event_revert_with(&json!({})).expect("undo the stop");
    assert_eq!(undo_active_since(&e), "2020-01-01T01:00:00Z");
}

/// `undo` of a stop only makes sense on the pending task stop left behind.
#[test]
fn undo_of_a_stop_refuses_when_the_task_is_no_longer_pending() {
    let e = engine();
    undo_stopped_fixture(&e);
    e.conn()
        .execute(
            "UPDATE tasks SET status = 'active' WHERE title = 'Ship v1'",
            [],
        )
        .expect("reopen outside the log");
    let events_before = count(&e, "SELECT COUNT(*) FROM events");

    let err = e
        .event_revert_with(&json!({}))
        .expect_err("undo must refuse a non-pending task");
    assert_eq!(err.code, ErrorCode::Conflict, "{}", err.message);
    assert!(
        err.message.contains("is active"),
        "the refusal must name the status it found: {}",
        err.message
    );
    assert_eq!(count(&e, "SELECT COUNT(*) FROM events"), events_before);
}

/// Taking the interval back must not leave a negative total.
#[test]
fn undo_of_a_stop_refuses_when_it_would_leave_a_negative_total() {
    let e = engine();
    undo_stopped_fixture(&e);
    e.conn()
        .execute(
            "UPDATE tasks SET tracked_seconds = 0 WHERE title = 'Ship v1'",
            [],
        )
        .expect("edit the total outside the log");
    let events_before = count(&e, "SELECT COUNT(*) FROM events");

    let err = e
        .event_revert_with(&json!({}))
        .expect_err("undo must refuse a negative total");
    assert_eq!(err.code, ErrorCode::Conflict, "{}", err.message);
    assert!(
        err.message.contains("negative total"),
        "the refusal must say why: {}",
        err.message
    );
    assert_eq!(count(&e, "SELECT COUNT(*) FROM events"), events_before);
}

/// dependency.remove: the edge goes back, named by the blocker's short_id.
#[test]
fn undo_puts_a_removed_dependency_edge_back() {
    let e = engine();
    let (task, blocker) = undo_fixture(&e);
    let by_ref = json!({ "ref": task["short_id"].clone() });
    let edge = json!({
        "ref": task["short_id"].clone(),
        "depends_on": blocker["short_id"].clone(),
    });
    e.dependency_add(&edge).expect("dependency.add");
    e.dependency_remove(&edge).expect("dependency.remove");
    assert_eq!(e.task_get(&by_ref).unwrap()["depends_on"], json!([]));

    let out = e
        .event_revert_with(&json!({}))
        .expect("undo the dependency removal");
    assert_eq!(out["reverted"]["op"], "dependency.remove");
    assert_eq!(out["restored"]["depends_on"], blocker["short_id"]);
    let got = e.task_get(&by_ref).unwrap();
    assert_eq!(got["depends_on"], json!([blocker["short_id"].clone()]));
    assert_eq!(got["blocked"], true, "the edge is load-bearing again");
}

/// An edge put back by something other than the log must be refused, not
/// reported as restored.
#[test]
fn undo_of_a_dependency_removal_refuses_when_the_edge_is_back_already() {
    let e = engine();
    let (task, blocker) = undo_fixture(&e);
    let edge = json!({
        "ref": task["short_id"].clone(),
        "depends_on": blocker["short_id"].clone(),
    });
    e.dependency_add(&edge).expect("dependency.add");
    e.dependency_remove(&edge).expect("dependency.remove");
    e.conn()
        .execute(
            "INSERT INTO dependencies (task_id, depends_on_id) \
             SELECT t.id, b.id FROM tasks t, tasks b WHERE t.title = 'Ship v1' AND b.title = 'blocker'",
            [],
        )
        .expect("re-attach the edge outside the log");
    let events_before = count(&e, "SELECT COUNT(*) FROM events");

    let err = e
        .event_revert_with(&json!({}))
        .expect_err("undo must refuse an edge already present");
    assert_eq!(err.code, ErrorCode::Conflict, "{}", err.message);
    assert!(
        err.message.contains("already depends on"),
        "the refusal must say the edge is back already: {}",
        err.message
    );
    assert_eq!(count(&e, "SELECT COUNT(*) FROM events"), events_before);
}

/// annotation.add: the note is gone, and the answer shows the text that went.
#[test]
fn undo_removes_an_added_annotation_and_shows_its_text() {
    let e = engine();
    let (task, _blocker) = undo_fixture(&e);
    let by_ref = json!({ "ref": task["short_id"].clone() });
    e.annotation_add(&json!({ "ref": task["short_id"].clone(), "body": "wrong task" }))
        .expect("annotation.add");

    let out = e.event_revert_with(&json!({})).expect("undo the note");
    assert_eq!(out["reverted"]["op"], "annotation.add");
    assert_eq!(
        out["restored"]["annotation"], "wrong task",
        "the answer must show the text it removed — it is the only copy left"
    );
    assert_eq!(
        e.task_get(&by_ref).unwrap()["annotations"],
        json!([]),
        "the note must be gone from the store"
    );
    assert_eq!(
        count(
            &e,
            "SELECT COUNT(*) FROM annotations_fts WHERE annotations_fts MATCH 'wrong'"
        ),
        0,
        "the FTS text must go with it, or `memory search` keeps finding a note that is not there"
    );
}

/// A note already gone must be refused: answering with an empty body would claim
/// a removal undo did not make.
#[test]
fn undo_of_an_annotation_add_refuses_when_the_note_is_already_gone() {
    let e = engine();
    let (task, _) = undo_fixture(&e);
    e.annotation_add(&json!({ "ref": task["short_id"].clone(), "body": "wrong task" }))
        .expect("annotation.add");
    e.conn()
        .execute("DELETE FROM annotations", [])
        .expect("delete the note outside the log");
    let events_before = count(&e, "SELECT COUNT(*) FROM events");

    let err = e
        .event_revert_with(&json!({}))
        .expect_err("undo must refuse a missing note");
    assert_eq!(err.code, ErrorCode::Conflict, "{}", err.message);
    assert!(
        err.message.contains("already gone"),
        "the refusal must say the note is gone: {}",
        err.message
    );
    assert_eq!(count(&e, "SELECT COUNT(*) FROM events"), events_before);
}

/// #422: the newest event is the row written last, not the row whose id sorts
/// highest — and on any store that has ever seen a `store.import` those are two
/// different rows.
///
/// An import replays an event under the id the document gave it (#176: that
/// verbatim id is exactly what makes re-importing a shared history a no-op
/// instead of a duplicate), so the log can hold ids no clock on this machine
/// ever minted. `z` is above every hex digit a UUIDv7 can carry, so an
/// id-ordered "newest" puts this foreign `done` above every write the user
/// makes afterwards, for the life of the store — not for a window.
///
/// The shape of the damage is both halves of `undo`: here the foreign row is
/// refused, so the user's annotation cannot be taken back and the refusal names
/// a completion nobody typed; had the foreign row carried one of the four
/// undoable ops instead, `undo` would have reversed *it* and reported success
/// over a task the user was not looking at.
#[test]
fn undo_reverses_the_last_write_not_an_imported_event_whose_id_sorts_above_it() {
    let e = engine();
    let task = e.task_add(&json!({ "title": "Ship v1" })).expect("add");
    let by_ref = json!({ "ref": task["short_id"].clone() });

    e.store_import(&json!({
        "tasks": [],
        "events": [{
            "id": "zzzzzzzz-zzzz-zzzz-zzzz-zzzzzzzzzzzz",
            "entity": "task",
            "entity_id": task["id"].clone(),
            "op": "done",
            "payload": {},
            "ts": "2020-01-01T00:00:00Z",
        }],
    }))
    .expect("replaying an event under its own id is what an import IS");

    // The user's own last write, made after the import — the change `undo`
    // exists to take back.
    e.annotation_add(&json!({ "ref": task["short_id"].clone(), "body": "call the printer" }))
        .expect("annotation.add");

    let out = e
        .event_revert_with(&json!({}))
        .expect("undo must reach the write made last, not a row imported before it");
    assert_eq!(
        out["reverted"]["op"], "annotation.add",
        "the newest event is the one appended last, whatever its id happens to sort like"
    );
    assert_eq!(
        e.task_get(&by_ref).unwrap()["annotations"],
        json!([]),
        "and it really removed the note, rather than reporting a restoration it never made"
    );
}

/// The cost D54 now states out loud: `undo` reverses the newest *recorded*
/// event, and a command that changed nothing records nothing — so a verb that
/// answered ok while doing nothing is invisible to undo, which reaches past it.
///
/// Pinned in both directions on purpose. If `dependency.remove` on an absent
/// edge ever starts writing an event (or refusing), this test goes red and the
/// paragraph in D54, `tasqx help undo` and the module header stop being true
/// together — which is the only way a documented cost stays honest.
#[test]
fn undo_reaches_past_a_command_that_answered_ok_without_recording_anything() {
    let e = engine();
    let (task, blocker) = undo_fixture(&e);
    let by_ref = json!({ "ref": task["short_id"].clone() });
    e.annotation_add(&json!({ "ref": task["short_id"].clone(), "body": "called the plumber" }))
        .expect("annotation.add");
    let events_before = count(&e, "SELECT COUNT(*) FROM events");

    // No such edge was ever added: a documented no-op that answers ok.
    e.dependency_remove(&json!({
        "ref": task["short_id"].clone(),
        "depends_on": blocker["short_id"].clone(),
    }))
    .expect("removing an absent edge is a no-op that answers ok, not an error");
    assert_eq!(
        count(&e, "SELECT COUNT(*) FROM events"),
        events_before,
        "precondition: the no-op recorded nothing — without that there is no cost to pin"
    );

    let out = e.event_revert_with(&json!({})).expect("undo");

    assert_eq!(
        out["reverted"]["op"], "annotation.add",
        "undo reverses the newest RECORDED event, so it reached past the no-op"
    );
    assert_eq!(
        e.task_get(&by_ref).unwrap()["annotations"],
        json!([]),
        "and it really removed the older change, not merely reported it"
    );
    // The mitigation, asserted rather than assumed: this is the entire reason
    // the answer names the op and returns the text it took away instead of "ok".
    assert_eq!(
        out["restored"]["annotation"], "called the plumber",
        "a user who was aiming at the `undep` has to be able to SEE what undo hit \
         instead, and read back the note it removed"
    );
}

/// Reachability through the one seam every surface shares. The engine method
/// existing is not the same as the method being callable: `event.revert` needs a
/// `PARAMS` row (or the D33 gate refuses it) *and* a match arm (or it is
/// `unknown method`), and each half fails differently.
///
/// The empty accepted set is asserted too, because it is the scoping decision in
/// machine-readable form: a `ref` here would silently reach past whatever
/// happened elsewhere, so the published contract has to say there is none.
#[test]
fn event_revert_is_reachable_through_dispatch_and_takes_only_its_guard() {
    let e = engine();
    let (task, _) = undo_fixture(&e);
    e.tag_remove(&json!({ "ref": task["short_id"].clone(), "tags": ["api"] }))
        .expect("tag.remove");

    let out = dispatch(&e, "event.revert", &json!({}))
        .expect("event.revert must be dispatchable, not just implemented");
    assert_eq!(out["reverted"]["op"], "tag.remove");

    let caps = tasqx_core::capabilities();
    assert!(
        caps["methods"]
            .as_array()
            .unwrap()
            .contains(&json!("event.revert")),
        "a method a client cannot feature-detect is a method it will not call: {}",
        caps["methods"]
    );
    // #638: the optional guard, and nothing else.
    assert_eq!(
        caps["params"]["event.revert"],
        json!(["ref", "expected_rev"])
    );

    let err = dispatch(&e, "event.revert", &json!({ "limit": 1 })).unwrap_err();
    assert_eq!(err.code, ErrorCode::BadRequest);
    assert!(err.message.contains("limit"), "{}", err.message);
}
