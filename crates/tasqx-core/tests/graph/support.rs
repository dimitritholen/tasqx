//! The stores and the readings more than one module of this binary needs.

use crate::common::ok;
use serde_json::{json, Value};
use tasqx_core::Engine;

/// Two tasks and one memory doc — one endpoint of every kind the link tests
/// reach for, so each test adds only what it is about.
pub(super) fn fixture(e: &Engine) -> (String, String, String) {
    let a = ok(e, "task.add", json!({ "title": "the dependent" }))["id"]
        .as_str()
        .expect("task id")
        .to_string();
    let b = ok(e, "task.add", json!({ "title": "the blocker" }))["id"]
        .as_str()
        .expect("task id")
        .to_string();
    let doc = ok(
        e,
        "memory.add",
        json!({ "title": "the ruling", "body": "links are D160" }),
    )["id"]
        .as_str()
        .expect("doc id")
        .to_string();
    (a, b, doc)
}

// ---- graph.query: the fixtures ----------------------------------------------

/// A chain of four tasks, a note, a doc and one explicit link — one of every
/// structural edge D160 names except `belongs_to_project`, which is left out on
/// purpose: nothing here carries a project, because a project node expands to
/// everything filed under it and that fan-out is noise in a test about hops.
pub(super) fn chain(e: &Engine) -> String {
    for title in [
        "the root task",
        "the blocker",
        "the far blocker",
        "the distant one",
    ] {
        ok(e, "task.add", json!({ "title": title, "tags": ["alpha"] }));
    }
    for (dependent, blocker) in [(1, 2), (2, 3), (3, 4)] {
        ok(
            e,
            "dependency.add",
            json!({ "ref": dependent, "depends_on": blocker }),
        );
    }
    ok(
        e,
        "annotation.add",
        json!({ "ref": 1, "body": "the opening note" }),
    );
    let doc = ok(
        e,
        "memory.add",
        json!({ "title": "the ruling", "body": "links are D160" }),
    )["id"]
        .as_str()
        .expect("doc id")
        .to_string();
    ok(
        e,
        "link.add",
        json!({ "from": 1, "to": format!("memory:{doc}"), "relation": "references" }),
    );
    doc
}

/// Every node's `label`, in the order the projection returned them.
pub(super) fn labels(g: &Value) -> Vec<String> {
    g["nodes"]
        .as_array()
        .expect("nodes")
        .iter()
        .map(|n| n["label"].as_str().expect("label").to_string())
        .collect()
}

/// Every edge as `(relation, source)`, deduplicated and sorted — what a test
/// about provenance asks, without pinning uuids.
pub(super) fn provenance(g: &Value) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = g["edges"]
        .as_array()
        .expect("edges")
        .iter()
        .map(|e| {
            (
                e["relation"].as_str().expect("relation").to_string(),
                e["source"].as_str().expect("source").to_string(),
            )
        })
        .collect();
    out.sort();
    out.dedup();
    out
}
