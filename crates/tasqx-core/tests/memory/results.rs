//! What a search answers with: docs and annotations, the fields a hit carries, the
//! `scope` that picks between the two, and the page's limit and totals.

use crate::common::{call, engine};
use serde_json::{json, Value};
use tasqx_core::ErrorCode;

#[test]
fn annotations_are_searchable_and_hits_name_their_task() {
    let e = engine();
    let t = call(&e, "task.add", json!({ "title": "Ship the checkout" })).unwrap();
    let short_id = t["short_id"].as_i64().unwrap();
    call(
        &e,
        "annotation.add",
        json!({ "ref": short_id, "body": "Blocked on the idempotency-key review" }),
    )
    .unwrap();

    let found = call(
        &e,
        "memory.search",
        json!({ "query": "idempotency-key", "scope": "annotations" }),
    )
    .unwrap();
    assert_eq!(found["count"], 1);
    let hit = &found["hits"][0];
    assert_eq!(hit["kind"], "annotation");
    assert_eq!(
        hit["title"], "Ship the checkout",
        "hit carries the task title"
    );
    assert_eq!(
        hit["source"],
        format!("task:#{short_id}"),
        "an annotation hit names its task"
    );
}

#[test]
fn scope_filters_and_an_unknown_scope_is_refused() {
    let e = engine();
    call(
        &e,
        "memory.add",
        json!({ "title": "Doc", "body": "shared needle" }),
    )
    .unwrap();
    let t = call(&e, "task.add", json!({ "title": "Carrier" })).unwrap();
    call(
        &e,
        "annotation.add",
        json!({ "ref": t["short_id"], "body": "shared needle" }),
    )
    .unwrap();

    let all = call(&e, "memory.search", json!({ "query": "needle" })).unwrap();
    assert_eq!(all["count"], 2, "default scope covers docs and annotations");
    let docs = call(
        &e,
        "memory.search",
        json!({ "query": "needle", "scope": "docs" }),
    )
    .unwrap();
    assert_eq!(docs["count"], 1);
    assert_eq!(docs["hits"][0]["kind"], "doc");
    let ann = call(
        &e,
        "memory.search",
        json!({ "query": "needle", "scope": "annotations" }),
    )
    .unwrap();
    assert_eq!(ann["count"], 1);
    assert_eq!(ann["hits"][0]["kind"], "annotation");

    let err = call(
        &e,
        "memory.search",
        json!({ "query": "needle", "scope": "everything" }),
    )
    .expect_err("a scope outside the closed set is a caller error, not an empty answer");
    assert_eq!(err.code, ErrorCode::BadRequest);
    assert!(
        format!("{err:?}").contains("docs"),
        "the refusal should list the accepted scopes"
    );
}

#[test]
fn limit_caps_the_hits_and_best_rank_comes_first() {
    let e = engine();
    for n in 0..5 {
        call(
            &e,
            "memory.add",
            json!({ "title": format!("doc {n}"), "body": "needle ".repeat(n + 1) }),
        )
        .unwrap();
    }
    let found = call(
        &e,
        "memory.search",
        json!({ "query": "needle", "limit": 3 }),
    )
    .unwrap();
    assert_eq!(found["count"], 3);
    let ranks: Vec<f64> = found["hits"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| h["rank"].as_f64().unwrap())
        .collect();
    let mut sorted = ranks.clone();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
    assert_eq!(ranks, sorted, "hits are ordered best (lowest bm25) first");
}

/// `total` counts every match before `limit` truncates, and `has_more` is
/// that comparison already done — a query matching more docs than `limit`
/// must say so instead of coming back looking complete.
#[test]
fn search_total_and_has_more_survive_a_limit_narrower_than_the_match_set() {
    let e = engine();
    for i in 0..5 {
        call(
            &e,
            "memory.add",
            json!({ "title": format!("doc {i}"), "body": "shared keyword everywhere" }),
        )
        .expect("add");
    }

    let narrow = call(
        &e,
        "memory.search",
        json!({ "query": "keyword", "limit": 2 }),
    )
    .expect("search");
    assert_eq!(narrow["count"], 2, "{narrow}");
    assert_eq!(narrow["total"], 5, "{narrow}");
    assert_eq!(narrow["has_more"], true, "{narrow}");

    let wide = call(
        &e,
        "memory.search",
        json!({ "query": "keyword", "limit": 10 }),
    )
    .expect("search");
    assert_eq!(wide["count"], 5, "{wide}");
    assert_eq!(wide["total"], 5, "{wide}");
    assert_eq!(wide["has_more"], false, "{wide}");
}

/// `memory.search` unions docs with annotations, and only one of the two has
/// the flag — an annotation's "standing" would be a claim about a note on a
/// task. The column is on both arms because the UNION needs it; the value is
/// `null` on the half that cannot have one.
#[test]
fn a_search_hit_echoes_standing_on_docs_and_null_on_annotations() {
    let e = engine();
    call(
        &e,
        "memory.add",
        json!({ "title": "the ruling", "body": "the shibboleth is here", "standing": true }),
    )
    .unwrap();
    let t = call(&e, "task.add", json!({ "title": "Ship" })).unwrap();
    call(
        &e,
        "annotation.add",
        json!({ "ref": t["short_id"], "body": "the shibboleth again" }),
    )
    .unwrap();

    let found = call(&e, "memory.search", json!({ "query": "shibboleth" })).expect("search");
    assert_eq!(found["count"], 2, "{found}");
    let hits = found["hits"].as_array().expect("hits");
    let doc_hit = hits.iter().find(|h| h["kind"] == "doc").expect("a doc hit");
    let ann_hit = hits
        .iter()
        .find(|h| h["kind"] == "annotation")
        .expect("an annotation hit");
    assert_eq!(doc_hit["standing"], json!(true), "{doc_hit}");
    assert_eq!(
        ann_hit["standing"],
        Value::Null,
        "an annotation has no flag to report, and says so: {ann_hit}"
    );
}

/// #807: the Memory Explorer's date filter needs a date on every hit. A doc
/// hit carries the doc's `modified`; an annotation, which has no
/// modified time, its `created` — the way `graph.query` dates a node.
#[test]
fn a_search_hit_carries_modified_on_docs_and_annotations() {
    let e = engine();
    let d = call(
        &e,
        "memory.add",
        json!({ "title": "the ruling", "body": "the shibboleth is here" }),
    )
    .unwrap();
    let t = call(&e, "task.add", json!({ "title": "Ship" })).unwrap();
    let a = call(
        &e,
        "annotation.add",
        json!({ "ref": t["short_id"], "body": "the shibboleth again" }),
    )
    .unwrap();
    let doc = call(&e, "memory.get", json!({ "id": d["id"] })).unwrap();

    let found = call(&e, "memory.search", json!({ "query": "shibboleth" })).expect("search");
    let hits = found["hits"].as_array().expect("hits");
    let doc_hit = hits.iter().find(|h| h["kind"] == "doc").expect("a doc hit");
    let ann_hit = hits
        .iter()
        .find(|h| h["kind"] == "annotation")
        .expect("an annotation hit");
    assert_eq!(doc_hit["modified"], doc["modified"], "{doc_hit}");
    assert!(
        ann_hit["modified"].as_str().is_some_and(|m| !m.is_empty()),
        "{ann_hit} ({a})"
    );

    // A hit only meaning finds is read by id and dated the same way.
    let by_meaning = call(
        &e,
        "memory.search",
        json!({ "query": "shibboleth", "mode": "semantic" }),
    );
    if let Ok(r) = by_meaning {
        for h in r["hits"].as_array().into_iter().flatten() {
            assert!(h["modified"].is_string(), "{h}");
        }
    }
}

/// D292: a count-only search page ends the walk too; `next_offset: 0` would
/// hand a client walking it the same empty page forever.
#[test]
fn memory_search_with_limit_zero_ends_the_walk() {
    let e = engine();
    call(
        &e,
        "memory.add",
        json!({ "title": "A", "body": "zebra crossing" }),
    )
    .unwrap();
    for mode in ["lexical", "hybrid"] {
        let out = call(
            &e,
            "memory.search",
            json!({ "query": "zebra", "limit": 0, "mode": mode }),
        )
        .unwrap();
        assert_eq!(out["count"], 0, "{mode}: {out}");
        assert_eq!(out["total"], 1, "{mode}: {out}");
        assert!(out["next_offset"].is_null(), "{mode}: {out}");
    }
}
