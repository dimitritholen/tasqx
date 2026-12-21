//! Dependency edges: the events they log, and the unmet blockers every reader
//! derives from them.

use crate::common::{count, engine};
use serde_json::{json, Value};
use tasqx_core::Engine;

// ---- dependency edges leave the same audit trail as every other edit --------

/// The `dependency.*` events recorded against one task, newest first (the
/// `task.add` noise every fixture generates is filtered out here so the counts
/// below read as "how many dependency edits were logged").
fn dependency_events(e: &Engine, short_id: &Value) -> Vec<Value> {
    let listed = e
        .event_list(&json!({ "ref": short_id.clone() }))
        .expect("event.list");
    listed["events"]
        .as_array()
        .expect("event.list returns an events array")
        .iter()
        .filter(|ev| {
            ev["op"]
                .as_str()
                .is_some_and(|op| op.starts_with("dependency."))
        })
        .cloned()
        .collect()
}

/// A task plus the blocker it will depend on, and the `{ref, depends_on}` params
/// naming that edge — the three values every test below starts from.
fn dependent_blocker_edge(e: &Engine) -> (Value, Value, Value) {
    let blocker = e.task_add(&json!({ "title": "blocker" })).expect("add");
    let dependent = e.task_add(&json!({ "title": "dependent" })).expect("add");
    let edge = json!({
        "ref": dependent["short_id"].clone(),
        "depends_on": blocker["short_id"].clone(),
    });
    (dependent, blocker, edge)
}

/// The events table is two things at once: the audit log, and the daemon's
/// change feed — the poller derives every `task.changed` push from new event
/// rows. So deleting `dependency_add`'s `insert_event` call breaks watchers
/// without breaking storage, and the whole workspace stayed green when it was
/// deleted: the edge still lands in `dependencies`, but nothing is announced,
/// so an open TUI or `tasqx watch` keeps reporting `blocked: false` and `why`
/// over a daemon answers from stale state. Nothing crashes, nothing turns red.
///
/// The payload names the blocker by UUID rather than by short_id (the short id
/// is a display handle a later import can re-mint), so the log stays meaningful
/// replayed against another store.
#[test]
fn dependency_add_logs_one_event_naming_the_blocker_by_uuid() {
    let e = engine();
    let (dependent, blocker, edge) = dependent_blocker_edge(&e);

    e.dependency_add(&edge).expect("dependency.add");

    let logged = dependency_events(&e, &dependent["short_id"]);
    assert_eq!(
        logged.len(),
        1,
        "one edge added => one logged edit, got {logged:#?}"
    );
    assert_eq!(logged[0]["op"], "dependency.add");
    assert_eq!(logged[0]["entity"], "task");
    // Recorded against the DEPENDENT: it is the task whose `blocked` flipped,
    // and the task a subscriber is watching.
    assert_eq!(logged[0]["entity_id"], dependent["id"]);
    assert_eq!(
        logged[0]["payload"]["depends_on"], blocker["id"],
        "the payload must carry the blocker's uuid, not its short_id"
    );

    // The blocker itself was not edited, so its own log stays empty.
    assert!(
        dependency_events(&e, &blocker["short_id"]).is_empty(),
        "the edge belongs to the dependent's history only"
    );
}

/// The removal half, and the case the `if removed > 0` guard exists for: taking
/// away an edge that was never there must append nothing and bump nothing.
/// Without the guard a no-op call would push a spurious `task.changed` to every
/// subscriber and invalidate a concurrent client's `expected_rev` for an edit
/// that did not happen — the optimistic-concurrency token has to mean "the task
/// really changed".
#[test]
fn dependency_remove_logs_one_event_and_a_no_op_removal_logs_none() {
    let e = engine();
    let (dependent, blocker, edge) = dependent_blocker_edge(&e);
    let dependent_ref = json!({ "ref": dependent["short_id"].clone() });

    e.dependency_add(&edge).expect("dependency.add");
    e.dependency_remove(&edge).expect("dependency.remove");

    let logged = dependency_events(&e, &dependent["short_id"]);
    assert_eq!(
        logged.len(),
        2,
        "add then remove => two logged edits, got {logged:#?}"
    );
    // event.list is newest-first (UUIDv7 ordering).
    assert_eq!(logged[0]["op"], "dependency.remove");
    assert_eq!(logged[0]["entity_id"], dependent["id"]);
    assert_eq!(
        logged[0]["payload"]["depends_on"], blocker["id"],
        "the removal must name the same uuid the addition did"
    );

    let rev_before = e.task_get(&dependent_ref).unwrap()["_rev"].clone();
    let events_before = count(&e, "SELECT COUNT(*) FROM events");

    // Removing the already-removed edge is not an error — and not an edit.
    e.dependency_remove(&edge)
        .expect("removing an absent edge is a no-op, not a failure");

    assert_eq!(
        count(&e, "SELECT COUNT(*) FROM events"),
        events_before,
        "a no-op removal appended an event the daemon would push as a change"
    );
    assert_eq!(
        e.task_get(&dependent_ref).unwrap()["_rev"],
        rev_before,
        "a no-op removal bumped `rev`, invalidating a client's expected_rev"
    );
}

/// The asymmetry between the two handlers, pinned deliberately rather than left
/// to be discovered: `dependency_add` inserts the edge with `INSERT OR IGNORE`,
/// so re-adding an existing dependency touches no row — yet it bumps `rev` and
/// appends a second `dependency.add` unconditionally, while `dependency_remove`
/// guards exactly that case (the test above).
///
/// Pinned as current behaviour because it is defensible on the log side — the
/// events table is append-only history and "the caller asked again" is a fact
/// that happened — but the `rev` bump is visible to clients, so if this is ever
/// made symmetric with removal, this test is the single place that has to
/// change, and it states what the old contract was.
#[test]
fn a_repeated_dependency_add_logs_a_second_event_and_bumps_rev() {
    let e = engine();
    let (dependent, _blocker, edge) = dependent_blocker_edge(&e);
    let dependent_ref = json!({ "ref": dependent["short_id"].clone() });

    e.dependency_add(&edge).expect("dependency.add");
    let rev_after_first = e.task_get(&dependent_ref).unwrap()["_rev"]
        .as_i64()
        .expect("_rev is an integer");

    let again = e
        .dependency_add(&edge)
        .expect("a duplicate add is accepted");

    // The graph did not change: one edge, still exactly one blocker.
    assert_eq!(count(&e, "SELECT COUNT(*) FROM dependencies"), 1);
    assert_eq!(again["depends_on"].as_array().unwrap().len(), 1);
    assert_eq!(again["blocked"], true);

    // The history and the rev did move, though.
    let logged = dependency_events(&e, &dependent["short_id"]);
    assert_eq!(logged.len(), 2, "got {logged:#?}");
    assert!(logged.iter().all(|ev| ev["op"] == "dependency.add"));
    assert_eq!(
        e.task_get(&dependent_ref).unwrap()["_rev"],
        json!(rev_after_first + 1)
    );
}

/// `is_blocked` gates on BOTH sides — `self.status NOT IN (terminal)` as well
/// as the blocker's — but `unmet_blockers` used to gate on the blocker alone,
/// so the two fields on `task.get` could disagree: a dependent marked `done`
/// while its blocker was still open answered `blocked: false` sitting right
/// next to a non-empty `unmet_blockers` naming that same open blocker (task
/// #69). A closed task cannot be "blocked" by definition — there is nothing
/// left for it to wait on — so a done dependent must report neither flag.
#[test]
fn a_done_dependent_answers_no_unmet_blockers_even_while_its_blocker_is_open() {
    let e = engine();
    let (dependent, _blocker, edge) = dependent_blocker_edge(&e);
    e.dependency_add(&edge).expect("dependency.add");

    // The blocker is left pending; only the dependent is completed — with
    // `force`, because D150 is what refuses that completion now, and the fact
    // under test is what the store says about the dependent once it is closed.
    e.task_done(&json!({ "ref": dependent["short_id"].clone(), "force": true }))
        .expect("task.done");

    let got = e
        .task_get(&json!({ "ref": dependent["short_id"].clone() }))
        .expect("task.get");
    assert_eq!(got["blocked"], false, "got {got:#?}");
    assert_eq!(got["unmet_blockers"], json!([]), "got {got:#?}");
}

/// `unmet_blockers` names exactly the open blockers, by short_id and title,
/// and nothing else — a resolved blocker (`done`) must not leak into the
/// array even when another blocker on the same task is still open.
#[test]
fn unmet_blockers_names_exactly_the_open_blockers_with_short_id_and_title() {
    let e = engine();
    let dependent = e.task_add(&json!({ "title": "dependent" })).expect("add");
    let open_blocker = e
        .task_add(&json!({ "title": "open blocker" }))
        .expect("add");
    let done_blocker = e
        .task_add(&json!({ "title": "done blocker" }))
        .expect("add");

    e.dependency_add(&json!({
        "ref": dependent["short_id"].clone(),
        "depends_on": open_blocker["short_id"].clone(),
    }))
    .expect("dependency.add");
    e.dependency_add(&json!({
        "ref": dependent["short_id"].clone(),
        "depends_on": done_blocker["short_id"].clone(),
    }))
    .expect("dependency.add");

    e.task_done(&json!({ "ref": done_blocker["short_id"].clone() }))
        .expect("task.done");

    let got = e
        .task_get(&json!({ "ref": dependent["short_id"].clone() }))
        .expect("task.get");
    assert_eq!(got["blocked"], true, "got {got:#?}");
    assert_eq!(
        got["unmet_blockers"],
        json!([{
            "short_id": open_blocker["short_id"].clone(),
            "title": "open blocker",
        }]),
        "got {got:#?}"
    );
}

/// A dependency added onto a task that was ALREADY done before the edge
/// existed must never show up as blocking it — `dependency.add` cannot
/// resurrect a `blocked` state on a task that finished before the edge did.
///
/// Covers both answers to that question: the one `dependency.add` computes for
/// itself inside its write transaction (`relationships/dependencies.rs`, which asks
/// `is_blocked` before the commit) and the one `task.get` reads afterwards off
/// `unmet_blockers`. They are two readers of one predicate (D145) and a fix
/// that reached only the read path would leave the write path's response
/// telling the caller the closed task had just become blocked.
#[test]
fn a_dependency_added_onto_an_already_done_task_never_shows_as_unmet() {
    let e = engine();
    let (dependent, _blocker, edge) = dependent_blocker_edge(&e);

    e.task_done(&json!({ "ref": dependent["short_id"].clone() }))
        .expect("task.done");
    let added = e.dependency_add(&edge).expect("dependency.add");
    assert_eq!(
        added["blocked"], false,
        "the write path's own answer must agree with task.get, got {added:#?}"
    );

    let got = e
        .task_get(&json!({ "ref": dependent["short_id"].clone() }))
        .expect("task.get");
    assert_eq!(got["blocked"], false, "got {got:#?}");
    assert_eq!(got["unmet_blockers"], json!([]), "got {got:#?}");
}

/// Every surface that answers "is this blocked?" reads ONE predicate
/// (`unmet_blocker_source`, D145): `task.get`'s `blocked`/`unmet_blockers`
/// pair, the bulk set behind every `task.list` row, and the `blocked` that
/// `dependency.add` computes inside its own write transaction. They were three
/// hand-copied WHERE clauses, and the copy that forgot the dependent's own
/// status is the defect D145 records — a per-surface test cannot catch a rule
/// that drifts on one surface only, so this pins all three against the same
/// three shapes at once: #2 open behind an open blocker (blocked), #3 done
/// behind that same still-open blocker (a closed task is never blocked), and
/// #4 open behind a CANCELLED blocker (resolved means `done` *or* `cancelled`,
/// D11).
#[test]
fn every_blocked_reader_answers_from_the_same_predicate() {
    let e = engine();
    let add = |title: &str| e.task_add(&json!({ "title": title })).expect("add");
    let blocker = add("open blocker"); // #1, left pending throughout
    let open_dependent = add("open dependent"); // #2
    let done_dependent = add("done dependent"); // #3
    let dependent_of_cancelled = add("dependent of cancelled"); // #4
    let cancelled_blocker = add("cancelled blocker"); // #5

    let edge = |dependent: &Value, on: &Value| {
        json!({
            "ref": dependent["short_id"].clone(),
            "depends_on": on["short_id"].clone(),
        })
    };
    let edges = [
        edge(&open_dependent, &blocker),
        edge(&done_dependent, &blocker),
        edge(&dependent_of_cancelled, &cancelled_blocker),
    ];
    for e_json in &edges {
        e.dependency_add(e_json).expect("dependency.add");
    }
    // Closed AFTER the edge exists: the dependent's own status is what has to
    // clear the flag, not the absence of an edge.
    // `force`: D150 refuses a completion behind an open blocker, and this
    // fixture needs exactly that shape — #3 done while #1 is still pending.
    e.task_done(&json!({ "ref": done_dependent["short_id"].clone(), "force": true }))
        .expect("task.done");
    e.task_cancel(&json!({ "ref": cancelled_blocker["short_id"].clone() }))
        .expect("task.cancel");

    let listed = e
        .task_list(&json!({ "sort": ["short_id"] }))
        .expect("task.list");
    let row = |short_id: &Value| {
        listed["tasks"]
            .as_array()
            .expect("tasks array")
            .iter()
            .find(|t| t["short_id"] == *short_id)
            .unwrap_or_else(|| panic!("no task.list row for #{short_id}, got {listed:#?}"))
            .clone()
    };

    let expected = [
        (
            &open_dependent,
            true,
            json!([{ "short_id": blocker["short_id"].clone(), "title": "open blocker" }]),
        ),
        (&done_dependent, false, json!([])),
        (&dependent_of_cancelled, false, json!([])),
    ];
    for ((task, blocked, unmet), edge) in expected.iter().zip(edges.iter()) {
        let short_id = &task["short_id"];
        let got = e
            .task_get(&json!({ "ref": short_id.clone() }))
            .expect("task.get");
        assert_eq!(
            got["blocked"],
            json!(blocked),
            "task.get #{short_id} blocked, got {got:#?}"
        );
        assert_eq!(
            got["unmet_blockers"], *unmet,
            "task.get #{short_id} unmet_blockers, got {got:#?}"
        );
        assert_eq!(
            row(short_id)["blocked"],
            json!(blocked),
            "task.list #{short_id} blocked, got {listed:#?}"
        );
        // Re-adding an edge that is already there is accepted (see
        // `a_repeated_dependency_add_logs_a_second_event_and_bumps_rev`) and
        // re-answers `blocked` from inside the write transaction — the write
        // path's own reading of the predicate, taken before the commit.
        let again = e.dependency_add(edge).expect("dependency.add");
        assert_eq!(
            again["blocked"],
            json!(blocked),
            "dependency.add #{short_id} blocked, got {again:#?}"
        );
    }
}
