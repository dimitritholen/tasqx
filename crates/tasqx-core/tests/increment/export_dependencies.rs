//! Dependency edges through `store.export` and `store.import`: none that dangle,
//! none to itself and no cycle.

use crate::common::engine;
use serde_json::json;
use tasqx_core::{Engine, ErrorCode};

// ---- store.export / store.import dependency integrity ------------------------
//
// Two halves of one confirmed data-integrity bug:
//   1. a filtered export emitted edges whose target was filtered out, so the
//      payload referenced a task that was not in it;
//   2. import inserted those dangling edges silently — invisible to `show`,
//      `next` and `undep` (all inner-join `tasks`) yet still exported, and it
//      detonated later when the target finally arrived.
// Neither path had coverage: the round-trip test never applied a filter.

/// A store with `#1 Blocker task +infra` blocking `#2 Dependent task +api`.
fn blocker_and_dependent() -> (Engine, serde_json::Value, serde_json::Value) {
    let e = engine();
    let blocker = e
        .task_add(&json!({ "title": "Blocker task", "tags": ["infra"] }))
        .unwrap();
    let dependent = e
        .task_add(&json!({ "title": "Dependent task", "tags": ["api"] }))
        .unwrap();
    e.dependency_add(&json!({
        "ref": dependent["short_id"].clone(),
        "depends_on": blocker["short_id"].clone()
    }))
    .unwrap();
    (e, blocker, dependent)
}

/// Half 1: a filtered export must be self-consistent — never reference a task
/// it did not emit — and must report the trim rather than doing it silently.
#[test]
fn filtered_export_drops_edges_to_tasks_outside_the_filter() {
    let (e, blocker, _dependent) = blocker_and_dependent();

    let ex = e.store_export(&json!({ "filter": "+api" })).unwrap();
    let tasks = ex["tasks"].as_array().unwrap();
    assert_eq!(tasks.len(), 1, "+api selects only the dependent");
    assert_eq!(
        tasks[0]["depends_on"],
        json!([]),
        "an edge whose target is outside the export must not be emitted"
    );
    assert_eq!(
        ex["dropped_dependencies"],
        json!(1),
        "the trim must be visible"
    );

    // Self-consistency, stated generally: every referenced id is present.
    let ids: Vec<&str> = tasks.iter().map(|t| t["id"].as_str().unwrap()).collect();
    for t in tasks {
        for d in t["depends_on"].as_array().unwrap() {
            assert!(ids.contains(&d.as_str().unwrap()), "dangling id in export");
        }
    }

    // The unfiltered export is unaffected: the edge survives, nothing dropped.
    let full = e.store_export(&json!({})).unwrap();
    assert_eq!(full["dropped_dependencies"], json!(0));
    assert_eq!(
        full["tasks"][1]["depends_on"],
        json!([blocker["id"].clone()])
    );
}

/// Half 2a: import must reject a payload carrying an edge to a task that is
/// neither in the payload nor already in the store, naming the missing id.
#[test]
fn import_rejects_a_dangling_dependency_edge() {
    let (a, blocker, _dependent) = blocker_and_dependent();
    let blocker_id = blocker["id"].as_str().unwrap().to_string();

    // A payload as produced by the *old* buggy export (or hand-edited): the
    // dependent alone, still pointing at the absent blocker.
    let mut tv = a.store_export(&json!({ "filter": "+api" })).unwrap()["tasks"][0].clone();
    tv["depends_on"] = json!([blocker_id]);

    let b = engine();
    let err = b.store_import(&json!({ "tasks": [tv] })).unwrap_err();
    assert_eq!(err.code, ErrorCode::BadRequest);
    assert!(
        err.message.contains(&blocker_id),
        "the error must name the missing target, got: {}",
        err.message
    );
    // The whole import is one transaction: nothing was written.
    let after = b.store_export(&json!({})).unwrap();
    assert_eq!(after["tasks"].as_array().unwrap().len(), 0);
}

/// Half 2b: the fixed filtered export imports cleanly, and the dependent is
/// genuinely edge-free — importing the blocker later must NOT resurrect a
/// hidden edge and flip it to blocked.
#[test]
fn importing_a_filtered_export_leaves_no_hidden_edge() {
    let (a, _blocker, dependent) = blocker_and_dependent();
    let api = a.store_export(&json!({ "filter": "+api" })).unwrap();
    let infra = a.store_export(&json!({ "filter": "+infra" })).unwrap();

    let b = engine();
    b.store_import(&json!({ "tasks": api["tasks"].clone() }))
        .unwrap();
    let got = b
        .task_get(&json!({ "ref": dependent["short_id"].clone() }))
        .unwrap();
    assert_eq!(got["blocked"], json!(false));
    assert_eq!(got["depends_on"], json!([]));

    // The blocker arrives later. The dependent must stay unblocked: the edge
    // was dropped at export, so it is really gone, not merely invisible.
    b.store_import(&json!({ "tasks": infra["tasks"].clone() }))
        .unwrap();
    let got = b
        .task_get(&json!({ "ref": dependent["short_id"].clone() }))
        .unwrap();
    assert_eq!(
        got["blocked"],
        json!(false),
        "a dropped edge must not resurrect"
    );
    assert_eq!(got["depends_on"], json!([]));
    assert_eq!(
        b.store_export(&json!({})).unwrap()["dropped_dependencies"],
        json!(0)
    );
}

/// Import is two-pass: an edge may point forward to a task later in the array,
/// and to a task that is already in the target store.
#[test]
fn import_wires_edges_regardless_of_payload_order() {
    let (a, _blocker, dependent) = blocker_and_dependent();
    let full = a.store_export(&json!({})).unwrap();
    let mut tasks = full["tasks"].as_array().unwrap().clone();
    tasks.reverse(); // dependent first, its target second

    let b = engine();
    let imp = b.store_import(&json!({ "tasks": tasks })).unwrap();
    assert_eq!(imp["imported"], 2);
    let got = b
        .task_get(&json!({ "ref": dependent["short_id"].clone() }))
        .unwrap();
    assert_eq!(
        got["blocked"],
        json!(true),
        "forward reference must still wire up"
    );

    // Target already in the store, payload carries only the dependent.
    let c = engine();
    c.store_import(&json!({ "tasks": full["tasks"].clone() }))
        .unwrap();
    let only_dep = json!([full["tasks"][1].clone()]);
    c.store_import(&json!({ "tasks": only_dep })).unwrap();
    let got = c
        .task_get(&json!({ "ref": dependent["short_id"].clone() }))
        .unwrap();
    assert_eq!(got["blocked"], json!(true));
}

// ---- review follow-ups: import must enforce the guards the API enforces ----

/// `dependency.add` refuses a self-edge; `store.import` must refuse it too.
/// It did not, so an import could mint a task blocked by itself forever — a
/// state the API itself calls a conflict and cannot otherwise reach. Worse, it
/// re-exported verbatim, so the corruption survived every future hop.
#[test]
fn import_rejects_a_self_dependency() {
    let e = engine();
    let id = "0193aaaa-0000-7000-8000-00000000000a";
    let err = e
        .store_import(&json!({ "tasks": [{
            "id": id, "short_id": 1, "title": "self", "status": "pending",
            "depends_on": [id],
        }] }))
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::Conflict);
    assert!(
        err.message.contains("cannot depend on itself"),
        "got: {}",
        err.message
    );
    // One transaction: a rejected payload writes nothing at all.
    assert_eq!(
        e.store_export(&json!({})).unwrap()["tasks"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
}

/// The mutual case: A->B and B->A in one payload. Both tasks end up blocked,
/// which silently empties the working set (`tasqx list` printed "No tasks."
/// with no indication why). `dependency.add` rejects this as a cycle; import
/// must apply the same reachability check.
#[test]
fn import_rejects_a_dependency_cycle() {
    let e = engine();
    let (a, b) = (
        "0193aaaa-0000-7000-8000-00000000000a",
        "0193aaaa-0000-7000-8000-00000000000b",
    );
    let err = e
        .store_import(&json!({ "tasks": [
            { "id": a, "short_id": 1, "title": "A", "status": "pending", "depends_on": [b] },
            { "id": b, "short_id": 2, "title": "B", "status": "pending", "depends_on": [a] },
        ] }))
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::Conflict);
    assert!(err.message.contains("cycle"), "got: {}", err.message);
    assert_eq!(
        e.store_export(&json!({})).unwrap()["tasks"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
}

/// The guard must not reject legitimate diamonds: A->B, A->C, B->D, C->D is a
/// DAG, not a cycle. Import has to stay usable for real dependency graphs.
#[test]
fn import_accepts_a_diamond_dependency_graph() {
    let e = engine();
    let id = |n: &str| format!("0193aaaa-0000-7000-8000-00000000000{n}");
    e.store_import(&json!({ "tasks": [
        { "id": id("a"), "short_id": 1, "title": "A", "status": "pending",
          "depends_on": [id("b"), id("c")] },
        { "id": id("b"), "short_id": 2, "title": "B", "status": "pending",
          "depends_on": [id("d")] },
        { "id": id("c"), "short_id": 3, "title": "C", "status": "pending",
          "depends_on": [id("d")] },
        { "id": id("d"), "short_id": 4, "title": "D", "status": "pending" },
    ] }))
    .expect("a diamond is a DAG and must import");
    let got = e.task_get(&json!({ "ref": 1 })).unwrap();
    assert_eq!(got["depends_on"].as_array().unwrap().len(), 2);
}
