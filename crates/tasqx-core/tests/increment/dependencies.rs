//! Dependencies: what blocks a task, what completing or cancelling one releases,
//! and the edges that are refused.

use crate::common::engine;
use crate::support::count;
use serde_json::json;
use tasqx_core::ErrorCode;

// ---- C: real dependency / blocked logic -------------------------------------

#[test]
fn blocked_excluded_from_working_then_visible_and_unblocked() {
    let e = engine();
    let a = e.task_add(&json!({ "title": "A depends" })).unwrap(); // short 1
    let b = e.task_add(&json!({ "title": "B blocker" })).unwrap(); // short 2
    let (asid, bsid) = (a["short_id"].clone(), b["short_id"].clone());

    // A depends on B.
    let dep = e
        .dependency_add(&json!({ "ref": asid, "depends_on": bsid }))
        .unwrap();
    assert_eq!(dep["blocked"], true);

    // @working excludes the blocked task A; only B shows.
    let working = e.task_list(&json!({ "filter": "@working" })).unwrap();
    assert_eq!(count(&working), 1);
    assert_eq!(working["tasks"][0]["short_id"], bsid);

    // status:blocked (and +blocked) surface A.
    let blocked = e.task_list(&json!({ "filter": "status:blocked" })).unwrap();
    assert_eq!(count(&blocked), 1);
    assert_eq!(blocked["tasks"][0]["short_id"], asid);
    let blocked2 = e.task_list(&json!({ "filter": "+blocked" })).unwrap();
    assert_eq!(count(&blocked2), 1);

    // task.get reports the flag.
    assert_eq!(
        e.task_get(&json!({ "ref": asid })).unwrap()["blocked"],
        true
    );

    // Completing B unblocks A (reported by task.done).
    let done = e.task_done(&json!({ "ref": bsid })).unwrap();
    let unblocked = done["unblocked"].as_array().unwrap();
    assert!(unblocked.contains(&asid), "A's short_id in unblocked");

    // A is no longer blocked and now appears in @working.
    assert_eq!(
        e.task_get(&json!({ "ref": asid })).unwrap()["blocked"],
        false
    );
    let working2 = e.task_list(&json!({ "filter": "@working" })).unwrap();
    assert_eq!(count(&working2), 1);
    assert_eq!(working2["tasks"][0]["short_id"], asid);
}

/// `compute_unblocked` restricts its dependent scan to *open* tasks, and until
/// this test nothing exercised that restriction — widening the status set there
/// left the whole suite green. It matters because `unblocked` is what the CLI
/// prints as "now actionable" and what an MCP agent reads to decide what to pick
/// up next: naming a task that is already finished or abandoned sends a human or
/// an agent back to work that no longer exists. `done` and `cancelled` are
/// checked separately because they reach terminal state by different code paths.
#[test]
fn a_terminal_dependent_is_never_announced_as_unblocked() {
    use tasqx_core::types::Status;
    // Derived from `Status::ALL`, not a hand-written ["done", "cancelled"]: the
    // clause under test is itself derived from `is_terminal`, so a hardcoded
    // loop would keep checking two cases while production silently followed a
    // third variant — the parallel-list-one-layer-up mistake that let an earlier
    // guard in this repo ship a false promise.
    for finish in Status::ALL.into_iter().filter(|s| s.is_terminal()) {
        let e = engine();
        let dependent = e.task_add(&json!({ "title": "dependent" })).unwrap()["short_id"].clone();
        let blocker = e.task_add(&json!({ "title": "blocker" })).unwrap()["short_id"].clone();
        e.dependency_add(&json!({ "ref": dependent, "depends_on": blocker }))
            .unwrap();

        // Take the dependent itself out of play *before* its blocker resolves.
        // Exhaustive on purpose: a new terminal status fails to compile here
        // until someone wires up the transition that reaches it.
        match finish {
            // `force`: taking the dependent out of play before its blocker
            // resolves is precisely the completion D150 refuses, and it is the
            // state this test needs to build.
            Status::Done => e
                .task_done(&json!({ "ref": dependent, "force": true }))
                .unwrap(),
            Status::Cancelled => e.task_cancel(&json!({ "ref": dependent })).unwrap(),
            Status::Triage | Status::Backlog | Status::Pending | Status::Active => {
                unreachable!("filtered to terminal statuses")
            }
        };

        let res = e.task_done(&json!({ "ref": blocker })).unwrap();
        assert!(
            !res["unblocked"].as_array().unwrap().contains(&dependent),
            "a {} dependent must not be reported as newly actionable",
            finish.as_str()
        );
    }
}

/// The inclusion side of the same clause, and the reason it needed its own test:
/// every guard around `compute_unblocked` was exclusion-only — they proved
/// `done`/`cancelled` dependents stay OUT, and only ever used pending dependents
/// (the default status). Nothing asserted a `backlog` dependent is let IN, so
/// dropping `'backlog'` from the generated `IN (…)` list left all 292 tests
/// green while a waiting task whose blocker finished would silently never be
/// announced as actionable.
#[test]
fn a_backlog_dependent_is_still_announced_as_unblocked() {
    let e = engine();
    // `wait` in the future is what parks a task in `backlog`.
    let dependent = e
        .task_add(&json!({ "title": "waiting", "wait": "2999-01-01T00:00:00Z" }))
        .unwrap();
    assert_eq!(
        dependent["status"], "backlog",
        "fixture must actually be backlog"
    );
    let dependent = dependent["short_id"].clone();
    let blocker = e.task_add(&json!({ "title": "blocker" })).unwrap()["short_id"].clone();
    e.dependency_add(&json!({ "ref": dependent, "depends_on": blocker }))
        .unwrap();

    let res = e.task_done(&json!({ "ref": blocker })).unwrap();
    assert!(
        res["unblocked"].as_array().unwrap().contains(&dependent),
        "a backlog dependent must still be announced when its blocker resolves"
    );
}

#[test]
fn dependency_self_and_cycle_are_conflicts() {
    let e = engine();
    let a = e.task_add(&json!({ "title": "A" })).unwrap();
    let b = e.task_add(&json!({ "title": "B" })).unwrap();
    let (asid, bsid) = (a["short_id"].clone(), b["short_id"].clone());

    // Self-dependency.
    let self_err = e
        .dependency_add(&json!({ "ref": asid, "depends_on": asid }))
        .unwrap_err();
    assert_eq!(self_err.code, ErrorCode::Conflict);

    // A depends on B is fine; B depends on A would cycle.
    e.dependency_add(&json!({ "ref": asid, "depends_on": bsid }))
        .unwrap();
    let cycle_err = e
        .dependency_add(&json!({ "ref": bsid, "depends_on": asid }))
        .unwrap_err();
    assert_eq!(cycle_err.code, ErrorCode::Conflict);
}

/// The two-node case above never walks: B's only edge IS the goal. A cycle
/// three long needs `reaches` to follow A->B->C, not just compare direct edges.
#[test]
fn a_transitive_dependency_cycle_is_a_conflict() {
    let e = engine();
    let a = e.task_add(&json!({ "title": "A" })).unwrap()["short_id"].clone();
    let b = e.task_add(&json!({ "title": "B" })).unwrap()["short_id"].clone();
    let c = e.task_add(&json!({ "title": "C" })).unwrap()["short_id"].clone();
    e.dependency_add(&json!({ "ref": a, "depends_on": b }))
        .unwrap();
    e.dependency_add(&json!({ "ref": b, "depends_on": c }))
        .unwrap();
    let err = e
        .dependency_add(&json!({ "ref": c, "depends_on": a }))
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::Conflict);
}

#[test]
fn cancelled_dependency_releases_dependent() {
    // DESIGN §3 + D11: a dependency is *resolved* when done OR cancelled. A
    // cancelled blocker will never complete, so it must release its dependents
    // rather than block them forever.
    let e = engine();
    let a = e.task_add(&json!({ "title": "A depends" })).unwrap()["short_id"].clone();
    let b = e.task_add(&json!({ "title": "B blocker" })).unwrap()["short_id"].clone();
    e.dependency_add(&json!({ "ref": a, "depends_on": b }))
        .unwrap();
    assert_eq!(e.task_get(&json!({ "ref": a })).unwrap()["blocked"], true);

    // Cancel the blocker: A becomes actionable, and cancel reports the cascade.
    let res = e.task_cancel(&json!({ "ref": b })).unwrap();
    assert_eq!(
        e.task_get(&json!({ "ref": a })).unwrap()["blocked"],
        false,
        "a cancelled blocker releases its dependent (D11)"
    );
    assert!(
        res["unblocked"].as_array().unwrap().contains(&a),
        "task.cancel surfaces the unblock cascade"
    );
    // And A now appears in @working.
    let working = e.task_list(&json!({ "filter": "@working" })).unwrap();
    assert!(working["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .any(|t| t["short_id"] == a));

    // Completing the blocker instead also clears it.
    let e2 = engine();
    let a2 = e2.task_add(&json!({ "title": "A2" })).unwrap()["short_id"].clone();
    let b2 = e2.task_add(&json!({ "title": "B2" })).unwrap()["short_id"].clone();
    e2.dependency_add(&json!({ "ref": a2, "depends_on": b2 }))
        .unwrap();
    e2.task_done(&json!({ "ref": b2 })).unwrap();
    assert_eq!(
        e2.task_get(&json!({ "ref": a2 })).unwrap()["blocked"],
        false
    );
}

#[test]
fn dependency_remove_clears_blocked() {
    let e = engine();
    let a = e.task_add(&json!({ "title": "A" })).unwrap()["short_id"].clone();
    let b = e.task_add(&json!({ "title": "B" })).unwrap()["short_id"].clone();
    e.dependency_add(&json!({ "ref": a, "depends_on": b }))
        .unwrap();
    assert_eq!(e.task_get(&json!({ "ref": a })).unwrap()["blocked"], true);

    let res = e
        .dependency_remove(&json!({ "ref": a, "depends_on": b }))
        .unwrap();
    assert_eq!(res["blocked"], false);
    assert_eq!(res["depends_on"].as_array().unwrap().len(), 0);
}
