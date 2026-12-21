//! `graph.query` from a root: how deep it walks and which edges it draws.

use crate::common::{engine, ok};
use crate::support::{chain, labels, provenance};
use serde_json::{json, Value};

// ---- graph.query: depth -----------------------------------------------------

/// Depth 0 is the root and nothing else — the degenerate projection a client
/// asks for when it wants the node's own fields in the graph's vocabulary.
#[test]
fn depth_zero_returns_the_root_and_nothing_else() {
    let e = engine();
    chain(&e);
    let g = ok(&e, "graph.query", json!({ "root": 1, "depth": 0 }));
    assert_eq!(g["depth"], json!(0));
    assert_eq!(g["node_count"], json!(1));
    assert_eq!(g["edge_count"], json!(0));
    assert_eq!(g["nodes"][0]["id"], g["root"]);
    assert_eq!(g["nodes"][0]["type"], json!("task"));
    assert_eq!(g["nodes"][0]["short_id"], json!(1));
    assert_eq!(g["nodes"][0]["label"], json!("the root task"));
    assert_eq!(g["truncated"], json!(false));
    assert_eq!(g["omitted_nodes"], json!(0));
    assert_eq!(g["omitted_edges"], json!(0));
    assert_eq!(g["include_inferred"], json!(false));
}

/// The last level a walk reaches is kept but never expanded — yet an edge
/// between two of its own members belongs to the neighbourhood just as much as
/// one crossing into it does. #1 depends on #2 and #3, and #3 also depends on
/// #2: at `depth: 1` all three are kept, and #3→#2 must still be drawn even
/// though neither end started a new hop.
#[test]
fn leaf_to_leaf_edges_inside_the_neighbourhood_are_drawn() {
    let e = engine();
    ok(&e, "task.add", json!({ "title": "the root task" }));
    let t2 = ok(&e, "task.add", json!({ "title": "the blocker" }))["id"]
        .as_str()
        .expect("task id")
        .to_string();
    let t3 = ok(&e, "task.add", json!({ "title": "the other blocker" }))["id"]
        .as_str()
        .expect("task id")
        .to_string();
    ok(&e, "task.add", json!({ "title": "the far blocker" })); // #4, past depth 1
    ok(&e, "dependency.add", json!({ "ref": 1, "depends_on": 2 }));
    ok(&e, "dependency.add", json!({ "ref": 1, "depends_on": 3 }));
    ok(&e, "dependency.add", json!({ "ref": 3, "depends_on": 2 }));
    ok(&e, "dependency.add", json!({ "ref": 3, "depends_on": 4 }));

    let g = ok(&e, "graph.query", json!({ "root": 1, "depth": 1 }));
    assert_eq!(
        g["node_count"],
        json!(3),
        "the extra pass adds edges, never nodes: {g}"
    );
    assert_eq!(g["edge_count"], json!(3));
    let ids: Vec<&str> = g["edges"]
        .as_array()
        .expect("edges")
        .iter()
        .map(|edge| edge["id"].as_str().expect("id"))
        .collect();
    assert!(
        ids.contains(&format!("dep:task:{t3}:task:{t2}").as_str()),
        "#3's edge to its sibling #2: {ids:?}"
    );

    let zero = ok(&e, "graph.query", json!({ "root": 1, "depth": 0 }));
    assert_eq!(zero["node_count"], json!(1));
    assert_eq!(zero["edge_count"], json!(0));
}

/// The default is two hops, and every structural edge is walked on the way —
/// each one naming the table it was read out of, so a reader can tell a stored
/// fact from a computed one without knowing how the engine is built.
#[test]
fn the_default_depth_is_two_hops_over_every_structural_edge() {
    let e = engine();
    chain(&e);
    let g = ok(&e, "graph.query", json!({ "root": 1 }));
    assert_eq!(g["depth"], json!(2));

    let seen = labels(&g);
    for reached in [
        "the root task",
        "the blocker",      // one hop, `dependencies`
        "the far blocker",  // two hops
        "the opening note", // `annotations`
        "the ruling",       // an explicit link
    ] {
        assert!(seen.contains(&reached.to_string()), "{reached} in {seen:?}");
    }
    assert!(
        !seen.contains(&"the distant one".to_string()),
        "three hops is past the default depth: {seen:?}"
    );

    assert_eq!(
        provenance(&g),
        [
            ("depends_on".to_string(), "dependencies".to_string()),
            ("has_annotation".to_string(), "annotations".to_string()),
            ("references".to_string(), "links".to_string()),
        ]
    );
    for edge in g["edges"].as_array().expect("edges") {
        assert_eq!(edge["kind"], json!("structural"));
        assert_eq!(
            edge["confidence"],
            Value::Null,
            "a stored edge carries no confidence"
        );
    }
}

/// An explicit link is a first-class structural edge: the relation as stored,
/// and `links` as the table it came from, so a curated edge reads the same way
/// as one the engine derives.
#[test]
fn an_explicit_link_is_a_structural_edge_sourced_from_links() {
    let e = engine();
    let doc = chain(&e);
    let g = ok(
        &e,
        "graph.query",
        json!({ "root": 1, "depth": 1, "relation_types": ["references"] }),
    );
    let edges = g["edges"].as_array().expect("edges");
    assert_eq!(edges.len(), 1);
    assert_eq!(edges[0]["relation"], json!("references"));
    assert_eq!(edges[0]["source"], json!("links"));
    assert_eq!(edges[0]["kind"], json!("structural"));
    assert_eq!(edges[0]["to"], json!(format!("memory:{doc}")));
    assert!(
        edges[0]["id"]
            .as_str()
            .expect("edge id")
            .starts_with("link:"),
        "a link edge is named by the link it is: {}",
        edges[0]["id"]
    );
}

/// Project membership is walked in both directions: a task reaches the project
/// it is filed under, and a project root reaches everything filed under it —
/// which is the whole of what a project node is for.
#[test]
fn belongs_to_project_is_walked_from_both_ends() {
    let e = engine();
    ok(&e, "project.create", json!({ "name": "work" }));
    ok(
        &e,
        "task.add",
        json!({ "title": "the filed task", "project": "work" }),
    );
    ok(
        &e,
        "memory.add",
        json!({ "title": "the filed doc", "body": "notes", "project": "work" }),
    );

    let from_task = ok(&e, "graph.query", json!({ "root": 1, "depth": 1 }));
    assert!(labels(&from_task).contains(&"work".to_string()));
    assert_eq!(
        provenance(&from_task),
        [(
            "belongs_to_project".to_string(),
            "tasks.project".to_string()
        )]
    );

    let from_project = ok(
        &e,
        "graph.query",
        json!({ "root": "project:work", "depth": 1 }),
    );
    let seen = labels(&from_project);
    assert!(seen.contains(&"the filed task".to_string()), "{seen:?}");
    assert!(seen.contains(&"the filed doc".to_string()), "{seen:?}");
    assert_eq!(
        provenance(&from_project),
        [
            ("belongs_to_project".to_string(), "docs.project".to_string()),
            (
                "belongs_to_project".to_string(),
                "tasks.project".to_string()
            ),
        ]
    );
}
