//! D237: `task.add` and `memory.add` name the open tasks and live docs that
//! look like what was just written, in `similar`, and the write succeeds
//! whatever they find.

use serde_json::{json, Value};
use tasqx_core::{dispatch, Engine};

fn engine() -> Engine {
    let e = Engine::open_in_memory().expect("open in-memory store");
    ok(&e, "project.create", json!({ "name": "tasqx" }));
    ok(&e, "project.create", json!({ "name": "other" }));
    e
}

fn ok(e: &Engine, method: &str, params: Value) -> Value {
    dispatch(e, method, &params).unwrap_or_else(|err| panic!("{method} {params}: {err:?}"))
}

/// Have the D196 index store a vector for every doc, as any search does:
/// a doc without one is not a candidate (D237).
fn index(e: &Engine) {
    ok(e, "memory.search", json!({ "query": "anything" }));
}

fn add_task(e: &Engine, title: &str, project: &str) -> Value {
    ok(e, "task.add", json!({ "title": title, "project": project }))
}

fn similar_ids(out: &Value, key: &str) -> Vec<Value> {
    out["similar"]
        .as_array()
        .unwrap_or_else(|| panic!("`similar` is always an array: {out}"))
        .iter()
        .map(|s| s[key].clone())
        .collect()
}

const TITLE: &str = "Flaky daemon test: the watch reconnect test panics when its daemon dies";
const AGAIN: &str = "Flaky test: watch reconnect panics after the daemon dies";

#[test]
fn task_add_names_an_open_near_duplicate_in_the_same_project() {
    let e = engine();
    let first = add_task(&e, TITLE, "tasqx");
    let unrelated = add_task(&e, "Release 0.14.0 with a changelog section", "tasqx");
    assert_eq!(similar_ids(&first, "short_id"), Vec::<Value>::new());
    assert_eq!(similar_ids(&unrelated, "short_id"), Vec::<Value>::new());

    let again = add_task(&e, AGAIN, "tasqx");
    assert!(
        again["short_id"].is_i64(),
        "the write still succeeds: {again}"
    );
    assert_eq!(
        similar_ids(&again, "short_id"),
        vec![first["short_id"].clone()]
    );
    let hit = &again["similar"][0];
    assert_eq!(hit["id"], first["id"]);
    assert_eq!(hit["title"], TITLE);
    let s = hit["similarity"].as_f64().unwrap();
    assert!(s > 0.0 && s <= 1.0, "{hit}");

    // Another project's open task is not this project's duplicate.
    let elsewhere = add_task(&e, AGAIN, "other");
    assert_eq!(similar_ids(&elsewhere, "short_id"), Vec::<Value>::new());
}

#[test]
fn done_and_cancelled_tasks_are_never_offered() {
    let e = engine();
    let done = add_task(&e, TITLE, "tasqx");
    ok(&e, "task.done", json!({ "ref": done["short_id"] }));
    let cancelled = add_task(&e, TITLE, "tasqx");
    ok(&e, "task.cancel", json!({ "ref": cancelled["short_id"] }));
    let again = add_task(&e, AGAIN, "tasqx");
    assert_eq!(similar_ids(&again, "short_id"), Vec::<Value>::new());
}

#[test]
fn at_most_three_tasks_are_offered_best_first() {
    let e = engine();
    for _ in 0..5 {
        add_task(&e, TITLE, "tasqx");
    }
    let again = add_task(&e, TITLE, "tasqx");
    let sims: Vec<f64> = again["similar"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["similarity"].as_f64().unwrap())
        .collect();
    assert_eq!(sims.len(), 3, "{again}");
    assert!(sims.windows(2).all(|w| w[0] >= w[1]), "{sims:?}");
}

const RULING: &str = "Landing a task PR: gh pr merge --rebase without --delete-branch";
const RULING_BODY: &str = "Merge a task branch with gh pr merge --auto --rebase and never pass \
    --delete-branch, because the worktree still has the branch checked out.";
const RULING_AGAIN: &str = "Land a PR with a rebase merge and keep the branch";
const RULING_AGAIN_BODY: &str = "When landing a task branch, run gh pr merge --rebase --auto \
    without --delete-branch: the branch is still checked out in a worktree.";

#[test]
fn memory_add_names_a_live_near_duplicate_doc() {
    let e = engine();
    let first = ok(
        &e,
        "memory.add",
        json!({ "title": RULING, "body": RULING_BODY, "project": "tasqx" }),
    );
    assert_eq!(similar_ids(&first, "id"), Vec::<Value>::new());
    let other = ok(
        &e,
        "memory.add",
        json!({ "title": "Release checklist", "body": "Bump the version, write the changelog \
            section, tag and push.", "project": "tasqx" }),
    );
    assert_eq!(similar_ids(&other, "id"), Vec::<Value>::new());

    index(&e);
    let again = ok(
        &e,
        "memory.add",
        json!({ "title": RULING_AGAIN, "body": RULING_AGAIN_BODY, "project": "tasqx" }),
    );
    assert!(again["id"].is_string(), "the write still succeeds: {again}");
    assert_eq!(similar_ids(&again, "id"), vec![first["id"].clone()]);
    assert_eq!(again["similar"][0]["title"], RULING);

    // A removed doc is gone, and so is the warning.
    ok(&e, "memory.remove", json!({ "id": first["id"] }));
    index(&e);
    let third = ok(
        &e,
        "memory.add",
        json!({ "title": RULING, "body": RULING_BODY, "project": "tasqx" }),
    );
    assert_eq!(similar_ids(&third, "id"), vec![again["id"].clone()]);
}

#[test]
fn memory_add_compares_its_own_project_and_unscoped_docs_only() {
    let e = engine();
    let unscoped = ok(
        &e,
        "memory.add",
        json!({ "title": RULING, "body": RULING_BODY }),
    );
    ok(
        &e,
        "memory.add",
        json!({ "title": RULING, "body": RULING_BODY, "project": "other" }),
    );
    index(&e);
    let again = ok(
        &e,
        "memory.add",
        json!({ "title": RULING_AGAIN, "body": RULING_AGAIN_BODY, "project": "tasqx" }),
    );
    assert_eq!(similar_ids(&again, "id"), vec![unscoped["id"].clone()]);
}
