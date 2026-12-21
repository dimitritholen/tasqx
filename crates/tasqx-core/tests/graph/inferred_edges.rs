//! The edges `graph.query` infers from the text of a node.

use crate::common::{engine, ok};
use crate::support::labels;
use serde_json::{json, Value};

// ---- graph.query: inferred edges --------------------------------------------

/// The inferred half is opt-in and labelled: every edge it adds says how
/// confident it is and what computed it, so nothing derived can be mistaken for
/// something the store was told.
#[test]
fn inferred_edges_are_off_by_default_and_carry_a_confidence_when_on() {
    let e = engine();
    ok(&e, "task.add", json!({ "title": "rate limit ceiling" }));
    ok(
        &e,
        "task.add",
        json!({ "title": "the neighbour", "tags": ["api"] }),
    );
    ok(&e, "tag.add", json!({ "ref": 1, "tags": ["api"] }));
    ok(&e, "dependency.add", json!({ "ref": 1, "depends_on": 2 }));
    ok(
        &e,
        "memory.add",
        json!({ "title": "rate limit ceiling", "body": "60 requests a minute per key." }),
    );

    let off = ok(&e, "graph.query", json!({ "root": 1, "depth": 1 }));
    assert_eq!(off["include_inferred"], json!(false));
    for edge in off["edges"].as_array().expect("edges") {
        assert_eq!(edge["kind"], json!("structural"));
    }

    let on = ok(
        &e,
        "graph.query",
        json!({ "root": 1, "depth": 1, "include_inferred": true }),
    );
    assert_eq!(on["include_inferred"], json!(true));
    let inferred: Vec<&Value> = on["edges"]
        .as_array()
        .expect("edges")
        .iter()
        .filter(|e| e["kind"] == json!("inferred"))
        .collect();
    assert!(!inferred.is_empty(), "nothing was inferred: {on}");
    for edge in &inferred {
        let c = edge["confidence"].as_f64().expect("confidence");
        assert!((0.0..=1.0).contains(&c), "confidence {c} is out of range");
        assert!(!edge["source"].as_str().expect("source").is_empty());
    }
    let relations: Vec<&str> = inferred
        .iter()
        .map(|e| e["relation"].as_str().expect("relation"))
        .collect();
    assert!(relations.contains(&"search_match"), "{relations:?}");
    assert!(relations.contains(&"shared_tag"), "{relations:?}");
    assert!(
        labels(&on).contains(&"rate limit ceiling".to_string()),
        "the matching doc joined the projection: {:?}",
        labels(&on)
    );
}

/// D193's any-word fallback is `memory.search`'s, not the graph's: a
/// `search_match` edge says the root's title words are in that entry, and a
/// doc holding one word of a three-word title does not back that claim.
#[test]
fn a_search_match_edge_still_needs_every_title_word() {
    let e = engine();
    ok(&e, "task.add", json!({ "title": "rate limit ceiling" }));
    ok(
        &e,
        "memory.add",
        json!({ "title": "limit notes", "body": "the upload size limit is 10 MB" }),
    );
    let on = ok(
        &e,
        "graph.query",
        json!({ "root": 1, "depth": 1, "include_inferred": true }),
    );
    assert!(
        !labels(&on).contains(&"limit notes".to_string()),
        "a one-word overlap became a search_match edge: {:?}",
        labels(&on)
    );
}

/// D196: a `search_match` edge claims the entry holds the title's words, so
/// the graph searches by words alone — a note close in meaning, with none of
/// them, is not an edge.
#[test]
fn a_search_match_edge_is_never_drawn_by_meaning() {
    let e = engine();
    ok(
        &e,
        "task.add",
        json!({ "title": "authentication problems" }),
    );
    ok(
        &e,
        "memory.add",
        json!({ "title": "incident log", "body": "login errors after the SSO change" }),
    );
    let on = ok(
        &e,
        "graph.query",
        json!({ "root": 1, "depth": 1, "include_inferred": true }),
    );
    assert!(
        !labels(&on).contains(&"incident log".to_string()),
        "a meaning-only neighbour became a search_match edge: {:?}",
        labels(&on)
    );
}
