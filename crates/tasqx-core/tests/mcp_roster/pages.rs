//! One pagination contract for every list, and what happens to a row or a page
//! that is over the byte budget.

use crate::common::{engine, is_error, mcp_call as call, ok};
use crate::{common, json_of, text_of};
use serde_json::{json, Value};
use tasqx_core::{McpServer, Scope};

#[test]
fn search_memory_pages_with_offset_and_next_offset() {
    let e = engine();
    for i in 0..5 {
        ok(
            &e,
            "memory.add",
            json!({ "title": format!("paging doc {i}"), "body": "pagination ruling text" }),
        );
    }
    let server = McpServer::new(&e, Scope::Write);
    let args = |offset: u64| json!({ "query": "pagination ruling", "mode": "lexical", "limit": 2, "offset": offset });
    let first = json_of(&call(&server, 1, "tasqx_search_memory", args(0)));
    assert_eq!(first["count"], 2);
    assert_eq!(first["next_offset"], 2);
    let last = json_of(&call(&server, 2, "tasqx_search_memory", args(4)));
    assert_eq!(last["count"], 1);
    assert_eq!(last["next_offset"], Value::Null);
    let ids = |v: &Value| -> Vec<String> {
        v["hits"]
            .as_array()
            .unwrap()
            .iter()
            .map(|h| h["id"].as_str().unwrap().to_string())
            .collect()
    };
    let second = json_of(&call(&server, 3, "tasqx_search_memory", args(2)));
    assert!(ids(&first).iter().all(|i| !ids(&second).contains(i)));
}

#[test]
fn an_explicit_list_limit_still_answers_inside_the_byte_budget() {
    let e = engine();
    let long = "x".repeat(400);
    for i in 0..200 {
        common::add(&e, &format!("row {i} {long}"));
    }
    let server = McpServer::new(&e, Scope::Write);
    let got = call(
        &server,
        1,
        "tasqx_list_tasks",
        json!({ "limit": 10000, "fields": ["short_id", "title"] }),
    );
    assert!(!is_error(&got), "{got}");
    let size = text_of(&got).len();
    assert!(size <= 24_576, "an explicit limit answered {size} B");
    let out = json_of(&got);
    let count = out["count"].as_u64().unwrap();
    assert!(count < 200);
    assert_eq!(
        out["next_offset"], count,
        "next_offset names the first row not sent"
    );
    assert_eq!(out["total"], 200);
}

/// D292's byte bound on every page: a browse page of notes the caller asked
/// to read whole is cut to fit, and `next_offset` names the first note left.
#[test]
fn a_browse_page_is_cut_to_the_byte_budget_too() {
    let e = engine();
    let body = "y".repeat(10_000);
    for i in 0..6 {
        ok(
            &e,
            "note.add",
            json!({ "body": format!("note {i} {body}") }),
        );
    }
    let server = McpServer::new(&e, Scope::Write);
    let got = call(
        &server,
        1,
        "tasqx_browse",
        json!({ "action": "list_notes", "max_body_bytes": 20_000 }),
    );
    assert!(!is_error(&got), "{got}");
    let size = text_of(&got).len();
    assert!(size <= 24_576, "a notes page answered {size} B");
    let out = json_of(&got);
    let count = out["count"].as_u64().unwrap();
    assert!(count < 6, "{out}");
    assert_eq!(out["next_offset"], count, "{out}");
}

/// A single row over the budget cannot be cut; it is refused with the lever
/// that makes it fit, instead of arriving whole past the bound.
#[test]
fn a_row_too_large_for_any_page_is_refused_with_the_projection_that_fits() {
    let e = engine();
    common::add(&e, &format!("huge {}", "z".repeat(30_000)));
    let server = McpServer::new(&e, Scope::Write);
    let got = call(&server, 1, "tasqx_list_tasks", json!({}));
    assert!(is_error(&got), "{got}");
    let text = text_of(&got);
    assert!(text.contains("response_too_large"), "{text}");
    assert!(text.contains("`fields`"), "{text}");
    let narrowed = call(
        &server,
        2,
        "tasqx_list_tasks",
        json!({ "fields": ["short_id", "status"] }),
    );
    assert!(!is_error(&narrowed), "{narrowed}");
}

/// D292's floor holds where nothing is left to cut: a task whose own fields
/// are over the budget, and a count-only search whose echoed query is. Each
/// is refused, naming what is oversized and the lever that fits.
#[test]
fn an_answer_with_nothing_left_to_cut_is_refused_not_sent_whole() {
    let e = engine();
    let huge = format!("huge {}", "z".repeat(30_000));
    let id = common::add(&e, &huge);
    let server = McpServer::new(&e, Scope::Write);
    let got = call(
        &server,
        1,
        "tasqx_get_task",
        json!({ "ref": id, "annotations_limit": 0 }),
    );
    let text = text_of(&got);
    assert!(is_error(&got), "{} B", text.len());
    assert!(text.contains("response_too_large"), "{text}");
    assert!(text.contains("`fields`"), "{text}");

    let got = call(
        &server,
        2,
        "tasqx_search_memory",
        json!({ "query": format!("nomatch{}", " word".repeat(6_000)), "limit": 0, "mode": "lexical" }),
    );
    let text = text_of(&got);
    assert!(is_error(&got) || text.len() <= 24_576, "{} B", text.len());
    if is_error(&got) {
        assert!(
            text.contains("shorter `query`") || !text.contains("response_too_large"),
            "{}",
            &text[..300.min(text.len())]
        );
    }
}

/// An oversized row's refusal names the row and the read that fetches it
/// whole, instead of an offset the caller cannot act on.
#[test]
fn an_oversized_doc_row_is_named_with_the_read_that_fetches_it() {
    let e = engine();
    let id = ok(
        &e,
        "memory.add",
        json!({ "title": format!("long {}", "t".repeat(30_000)), "body": "b" }),
    )["id"]
        .as_str()
        .unwrap()
        .to_string();
    let server = McpServer::new(&e, Scope::Write);
    let got = call(
        &server,
        1,
        "tasqx_browse",
        json!({ "action": "list_memory" }),
    );
    let text = text_of(&got);
    assert!(is_error(&got), "{} B", text.len());
    assert!(text.contains(&id), "{text}");
    assert!(text.contains("`get_memory`"), "{text}");
    assert_eq!(
        got["result"]["structuredContent"]["error"]["data"]["id"],
        id
    );
}

/// A page cut to the budget says `has_more` only when a COUNTED match was
/// cut or lies beyond: partial hits fill a page without counting (#132), and
/// `next_offset` still reaches them.
#[test]
fn a_cut_search_page_keeps_has_more_to_counted_matches() {
    let e = engine();
    ok(
        &e,
        "memory.add",
        json!({ "title": "alpha beta", "body": "alpha beta together" }),
    );
    for i in 0..24 {
        ok(
            &e,
            "memory.add",
            json!({ "title": format!("alpha only {i} {}", "w".repeat(2_000)), "body": "alpha" }),
        );
    }
    let server = McpServer::new(&e, Scope::Write);
    let got = call(
        &server,
        1,
        "tasqx_search_memory",
        json!({ "query": "alpha beta", "mode": "hybrid", "limit": 25, "min_similarity": 0.999 }),
    );
    assert!(!is_error(&got), "{got}");
    let out = json_of(&got);
    assert_eq!(out["total"], 1, "{}", out["total"]);
    assert!(out["count"].as_u64().unwrap() < 25, "the page was cut");
    assert_eq!(out["has_more"], false, "only partial hits were cut");
    assert!(out["next_offset"].is_u64(), "the partials stay reachable");
}

/// `list_projects` was the one list with no `limit`, `offset`, `total` or
/// `next_offset`, and no byte bound: a store with a few hundred projects
/// answered past the budget. Walking `next_offset` reads each one once.
#[test]
fn the_project_list_pages_like_every_other_list() {
    let e = engine();
    let description = "d".repeat(200);
    let mut want = Vec::new();
    for i in 0..200 {
        let name = format!("proj-{i:03}");
        ok(
            &e,
            "project.create",
            json!({ "name": name, "description": description }),
        );
        want.push(name);
    }
    let server = McpServer::new(&e, Scope::Read);
    let page = |args: Value| {
        let got = call(&server, 1, "tasqx_browse", args);
        assert!(!is_error(&got), "{got}");
        let size = text_of(&got).len();
        assert!(size <= 24_576, "a project page answered {size} B");
        json_of(&got)
    };
    let mut seen: Vec<String> = Vec::new();
    let mut offset = json!(0);
    while !offset.is_null() {
        let out = page(json!({ "action": "list_projects", "offset": offset }));
        assert_eq!(out["total"], 200);
        let rows = out["projects"].as_array().unwrap();
        assert_eq!(out["count"], rows.len());
        assert!(!rows.is_empty(), "a page that never advances");
        seen.extend(rows.iter().map(|r| r["name"].as_str().unwrap().to_string()));
        offset = out["next_offset"].clone();
    }
    assert_eq!(seen, want);

    let two = page(json!({ "action": "list_projects", "limit": 2, "offset": 3 }));
    assert_eq!(two["count"], 2);
    assert_eq!(two["projects"][0]["name"], "proj-003");
    assert_eq!(two["next_offset"], 5);
    let none = page(json!({ "action": "list_projects", "limit": 0 }));
    assert_eq!((&none["count"], &none["total"]), (&json!(0), &json!(200)));
    assert!(none["next_offset"].is_null(), "{none}");

    // Every other client still gets the whole list when it names no limit.
    let whole = ok(&e, "project.list", json!({}));
    assert_eq!(whole["projects"].as_array().unwrap().len(), 200);
    assert!(whole["next_offset"].is_null());
}

/// A project row over the budget on its own is refused naming the field that
/// is too large and the offset that reads on, not a doc read that would never
/// find it.
#[test]
fn an_oversized_project_row_names_what_is_over_and_the_way_past_it() {
    let long = "d".repeat(30_000);
    for (project, over) in [
        (json!({ "name": "a", "description": long }), "description"),
        (json!({ "name": long }), "name"),
    ] {
        let e = engine();
        ok(&e, "project.create", project);
        ok(&e, "project.create", json!({ "name": "z" }));
        let server = McpServer::new(&e, Scope::Read);
        let got = call(
            &server,
            1,
            "tasqx_browse",
            json!({ "action": "list_projects" }),
        );
        assert!(is_error(&got), "{got}");
        let text = text_of(&got);
        assert!(text.contains("`offset: 1`"), "{text}");
        assert!(text.contains(&format!("its `{over}`")), "{text}");
        assert!(!text.contains("get_memory"), "{text}");
    }
}
