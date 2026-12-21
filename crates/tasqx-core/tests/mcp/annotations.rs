//! `tasqx_annotate_task` and `tasqx_move_annotation`: a note goes in verbatim,
//! and its echo can be left out.

use crate::common::{engine, is_error, mcp_call as call};
use crate::{tool_json, tool_text};
use serde_json::json;
use tasqx_core::{McpServer, Scope};

#[test]
fn annotate_tool_round_trips_multiline_markdown() {
    let engine = engine();
    let server = McpServer::new(&engine, Scope::Write);

    let added = call(&server, 1, "tasqx_add_task", json!({ "title": "carrier" }));
    let short_id = tool_text(&added)["short_id"].as_i64().expect("short_id");

    // The body is exactly the feature-context shape the tool exists for:
    // multi-line markdown with headers, checkboxes, and a fenced code block.
    let body = "## Context\n\n- [ ] server-side recompute\n\n```rust\nfn f() {}\n```";
    let annotated = call(
        &server,
        2,
        "tasqx_annotate_task",
        json!({ "ref": short_id, "body": body }),
    );
    assert!(!is_error(&annotated), "annotate failed: {annotated}");
    let ann = &tool_text(&annotated)["annotation"];
    assert_eq!(ann["body"], body, "body must survive byte-for-byte");
    assert!(
        ann["created"].is_string(),
        "annotation carries its timestamp"
    );

    // The annotation is readable back through tasqx_get_task, unmangled. Read
    // from the machine block, which D151 made opt-in.
    let got = call(
        &server,
        3,
        "tasqx_get_task",
        json!({ "ref": short_id, "include_json": true }),
    );
    assert_eq!(tool_json(&got)["annotations"][0]["body"], body);
}

#[test]
fn annotate_tool_without_body_is_bad_request_not_panic() {
    let engine = engine();
    let server = McpServer::new(&engine, Scope::Write);
    let added = call(&server, 1, "tasqx_add_task", json!({ "title": "carrier" }));
    let short_id = tool_text(&added)["short_id"].as_i64().expect("short_id");

    let resp = call(
        &server,
        2,
        "tasqx_annotate_task",
        json!({ "ref": short_id }),
    );
    assert!(is_error(&resp), "missing body must be an isError result");
    let msg = resp["result"]["content"][0]["text"].as_str().unwrap();
    assert!(
        msg.contains("body"),
        "error should name the missing field: {msg}"
    );
}

// ---- annotation.add's echo is opt-out, not gone (audit #172; challenges D72) -

/// The default is unchanged: a caller that says nothing still gets the body
/// echoed back, verbatim-storage proof intact (D72/D75).
#[test]
fn annotate_still_echoes_the_body_by_default() {
    let engine = engine();
    engine.task_add(&json!({ "title": "t" })).expect("add");
    let server = McpServer::new(&engine, Scope::Write);
    let resp = call(
        &server,
        1,
        "tasqx_annotate_task",
        json!({ "ref": 1, "body": "hello world" }),
    );
    assert!(!is_error(&resp));
    let json = tool_text(&resp);
    assert_eq!(json["annotation"]["body"], "hello world");
    assert!(json["annotation"].get("body_bytes").is_none());
}

/// `include_body: false` drops the echoed body and reports its length
/// instead, so a long note does not cost its own bytes twice with no way to
/// decline. The stored annotation is untouched — a follow-up read gets the
/// body back whole.
#[test]
fn annotate_include_body_false_reports_a_length_instead_of_the_bytes() {
    let engine = engine();
    engine.task_add(&json!({ "title": "t" })).expect("add");
    let server = McpServer::new(&engine, Scope::Write);
    let long_body = "y".repeat(5000);
    let resp = call(
        &server,
        1,
        "tasqx_annotate_task",
        json!({ "ref": 1, "body": long_body.clone(), "include_body": false }),
    );
    assert!(!is_error(&resp));
    let json = tool_text(&resp);
    assert!(
        json["annotation"].get("body").is_none(),
        "body must not be echoed when declined: {json}"
    );
    assert_eq!(json["annotation"]["body_bytes"], long_body.len());

    // The response is genuinely smaller — this is the point.
    let with_body = call(
        &server,
        2,
        "tasqx_annotate_task",
        json!({ "ref": 1, "body": long_body.clone() }),
    );
    let small = serde_json::to_string(&resp).expect("json").len();
    let big = serde_json::to_string(&with_body).expect("json").len();
    assert!(
        small < big,
        "declining the echo must actually shrink the response: {small} vs {big}"
    );

    // Nothing was lost in the store: the body is still there, whole.
    let got = engine
        .task_get(&json!({ "ref": 1, "annotations_limit": 2 }))
        .expect("get");
    let bodies: Vec<&str> = got["annotations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["body"].as_str().unwrap())
        .collect();
    assert!(bodies.contains(&long_body.as_str()));
}

/// `include_body` must never reach the params gate: `annotation.add` does not
/// accept it as a method param, so a forwarded copy would be an instant
/// `bad_request` on every call that names it.
#[test]
fn include_body_is_stripped_before_the_params_gate() {
    let engine = engine();
    engine.task_add(&json!({ "title": "t" })).expect("add");
    let server = McpServer::new(&engine, Scope::Write);
    for args in [
        json!({ "ref": 1, "body": "a", "include_body": false }),
        json!({ "ref": 1, "body": "b", "include_body": true }),
    ] {
        let resp = call(&server, 1, "tasqx_annotate_task", args.clone());
        assert!(!is_error(&resp), "`{args}` was refused: {resp}");
    }
}

/// D211: `tasqx_move_annotation` moves a note by position, keeps its id, and is
/// refused to a read-only session.
#[test]
fn tasqx_move_annotation_moves_a_note_by_position_and_needs_write_scope() {
    let engine = engine();
    engine.task_add(&json!({ "title": "wrong" })).expect("add");
    engine.task_add(&json!({ "title": "right" })).expect("add");
    let note = engine
        .annotation_add(&json!({ "ref": 1, "body": "misfiled" }))
        .expect("note")["annotation"]["id"]
        .clone();
    let server = McpServer::new(&engine, Scope::Write);
    let r = call(
        &server,
        1,
        "tasqx_move_annotation",
        json!({ "ref": 1, "annotation_id": "1", "to": 2 }),
    );
    assert!(!is_error(&r), "{r}");
    assert_eq!(tool_text(&r)["annotation"]["id"], note, "{r}");
    let got = engine.task_get(&json!({ "ref": 2 })).expect("get");
    assert_eq!(got["annotations"][0]["body"], "misfiled");

    let read = McpServer::new(&engine, Scope::Read);
    let denied = call(
        &read,
        2,
        "tasqx_move_annotation",
        json!({ "ref": 2, "annotation_id": "1", "to": 1 }),
    );
    assert!(is_error(&denied), "{denied}");
}
