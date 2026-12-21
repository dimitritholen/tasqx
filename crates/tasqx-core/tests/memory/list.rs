//! `memory.list`: its pages, and the docs that `project`, `include_unscoped` and
//! `unscoped_only` select.

use crate::common::{call, engine};
use serde_json::{json, Value};
use tasqx_core::{Engine, ErrorCode};

/// `memory.list` browses without a query, newest-modified first, and pages
/// the same way `task.list` does: `total`, and a `next_offset` that is null
/// once nothing is left and otherwise walks the rest.
#[test]
fn list_pages_newest_first_and_next_offset_walks_to_the_end() {
    let e = engine();
    let mut ids = Vec::new();
    for i in 0..3 {
        let added = call(
            &e,
            "memory.add",
            json!({ "title": format!("doc {i}"), "body": "body" }),
        )
        .expect("add");
        ids.push(added["id"].as_str().unwrap().to_string());
    }
    // UUIDv7 ids (and `modified`) are monotonic with insertion order, so the
    // newest-first default should hand them back reversed.
    ids.reverse();

    let page1 = call(&e, "memory.list", json!({ "limit": 2 })).expect("list");
    assert_eq!(page1["count"], 2, "{page1}");
    assert_eq!(page1["total"], 3, "{page1}");
    let page1_ids: Vec<&str> = page1["docs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["id"].as_str().unwrap())
        .collect();
    assert_eq!(page1_ids, vec![ids[0].as_str(), ids[1].as_str()]);
    let next = page1["next_offset"].as_u64().expect("more to walk");

    let page2 = call(&e, "memory.list", json!({ "limit": 2, "offset": next })).expect("list");
    assert_eq!(page2["count"], 1, "{page2}");
    assert!(
        page2["next_offset"].is_null(),
        "the walk must end once nothing is left: {page2}"
    );
    let page2_ids: Vec<&str> = page2["docs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["id"].as_str().unwrap())
        .collect();
    assert_eq!(page2_ids, vec![ids[2].as_str()]);
}

/// D250: four docs, one per scope, so every filter below has an answer that
/// tells the combinations apart.
fn scoped_docs(e: &Engine) {
    for (title, project, standing) in [
        ("alpha rule", Some("alpha"), true),
        ("beta rule", Some("beta"), true),
        ("global rule", None, true),
        ("global plain", None, false),
    ] {
        call(
            e,
            "memory.add",
            json!({ "title": title, "body": "b", "project": project, "standing": standing }),
        )
        .expect("memory.add");
    }
}

fn listed_titles(out: &Value) -> Vec<String> {
    let mut t: Vec<String> = out["docs"]
        .as_array()
        .expect("docs")
        .iter()
        .map(|d| d["title"].as_str().expect("title").to_string())
        .collect();
    t.sort();
    t
}

/// D250: omitting `project` keeps the whole-store meaning, whatever the new
/// flags' absence implies.
#[test]
fn memory_list_without_project_or_the_new_flags_lists_the_whole_store() {
    let e = engine();
    scoped_docs(&e);
    let out = call(&e, "memory.list", json!({})).expect("list");
    assert_eq!(out["total"], 4, "{out}");
    let out = call(&e, "memory.list", json!({ "project": "alpha" })).expect("list");
    assert_eq!(
        listed_titles(&out),
        vec!["alpha rule"],
        "strict scope stays: {out}"
    );
}

#[test]
fn memory_list_include_unscoped_adds_unscoped_docs_to_the_project_and_no_other() {
    let e = engine();
    scoped_docs(&e);
    let out = call(
        &e,
        "memory.list",
        json!({ "project": "alpha", "include_unscoped": true }),
    )
    .expect("list");
    assert_eq!(
        listed_titles(&out),
        vec!["alpha rule", "global plain", "global rule"],
        "{out}"
    );
    assert_eq!(out["total"], 3, "{out}");
    let out = call(
        &e,
        "memory.list",
        json!({ "project": "alpha", "include_unscoped": true, "standing": true }),
    )
    .expect("list");
    assert_eq!(
        listed_titles(&out),
        vec!["alpha rule", "global rule"],
        "{out}"
    );
}

#[test]
fn memory_list_include_unscoped_without_a_project_is_refused_like_search() {
    let e = engine();
    let err = call(&e, "memory.list", json!({ "include_unscoped": true }))
        .expect_err("nothing to widen from");
    assert_eq!(err.code, ErrorCode::BadRequest);
    assert!(
        err.message.contains("needs a `project` to widen from"),
        "{}",
        err.message
    );
}

#[test]
fn memory_list_unscoped_only_lists_docs_with_no_project() {
    let e = engine();
    scoped_docs(&e);
    let out = call(&e, "memory.list", json!({ "unscoped_only": true })).expect("list");
    assert_eq!(
        listed_titles(&out),
        vec!["global plain", "global rule"],
        "{out}"
    );
    assert_eq!(out["total"], 2, "{out}");
    let out = call(
        &e,
        "memory.list",
        json!({ "unscoped_only": true, "standing": true }),
    )
    .expect("list");
    assert_eq!(listed_titles(&out), vec!["global rule"], "{out}");
}

#[test]
fn memory_list_unscoped_only_with_a_project_is_refused() {
    let e = engine();
    let err = call(
        &e,
        "memory.list",
        json!({ "unscoped_only": true, "project": "alpha" }),
    )
    .expect_err("contradiction");
    assert_eq!(err.code, ErrorCode::BadRequest);
    assert!(
        err.message.contains("cannot be combined with `project`"),
        "{}",
        err.message
    );
}

#[test]
fn memory_list_unscoped_only_with_include_unscoped_is_refused() {
    let e = engine();
    let err = call(
        &e,
        "memory.list",
        json!({ "unscoped_only": true, "include_unscoped": true }),
    )
    .expect_err("contradiction");
    assert_eq!(err.code, ErrorCode::BadRequest);
    assert!(
        err.message
            .contains("cannot be combined with `include_unscoped`"),
        "{}",
        err.message
    );
}

/// `limit: 0` answers an empty page with a null `next_offset`; a client
/// walking `next_offset` would otherwise be handed 0 forever.
#[test]
fn memory_list_with_limit_zero_ends_the_walk() {
    let e = engine();
    call(&e, "memory.add", json!({ "title": "A", "body": "one" })).unwrap();
    let out = call(&e, "memory.list", json!({ "limit": 0 })).unwrap();
    assert_eq!(out["count"], 0, "{out}");
    assert_eq!(out["total"], 1, "{out}");
    assert!(out["next_offset"].is_null(), "{out}");
}
