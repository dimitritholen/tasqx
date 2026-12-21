//! What each scope lists and what it may call: a read scope hides the write
//! tools, refuses them without a write, and says how to get them.

use crate::common::{engine, is_error, mcp_call as call};
use crate::tool_text;
use serde_json::json;
use tasqx_core::{McpServer, Scope};

#[test]
fn read_scope_rejects_writes_and_does_not_mutate() {
    let engine = engine();
    let server = McpServer::new(&engine, Scope::Read);

    // A write tool under read scope => isError, no mutation.
    let attempt = call(
        &server,
        1,
        "tasqx_add_task",
        json!({ "title": "should not exist" }),
    );
    assert!(is_error(&attempt), "write under read scope must be isError");
    let msg = attempt["result"]["content"][0]["text"].as_str().unwrap();
    assert!(msg.contains("read-only") || msg.contains("write scope"));

    // A read tool is still allowed, and shows nothing was created.
    let listed = call(
        &server,
        2,
        "tasqx_list_tasks",
        json!({ "filter": "status:pending" }),
    );
    assert!(!is_error(&listed));
    let body = tool_text(&listed);
    assert_eq!(
        body["count"].as_i64().unwrap(),
        0,
        "no task should have been created"
    );
}

// ---- tools/list is scope-filtered --------------------------------------------

#[test]
fn read_scope_tools_list_hides_write_tools() {
    let engine = engine();
    let server = McpServer::new(&engine, Scope::Read);
    let listed = server
        .handle_message(&json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }))
        .expect("tools/list is a request");
    let tools = listed["result"]["tools"].as_array().expect("tools array");
    // A read-only session advertises only the nine read tools — including all
    // three memory readers: a read-only agent may consult knowledge (D41), D71
    // made "consult" mean the document rather than an excerpt of it, and #133
    // added browsing to that same read-only set. D137's `tasqx_outcomes` joined
    // them for the same reason: an agent that cannot write should still be able
    // to see its own record, and D136's `tasqx_brief_task` for the reason
    // beside it — orienting is a read. D241's `tasqx_list_notes` and
    // `tasqx_get_note` are reads. D291 folds them into six read tools.
    assert_eq!(tools.len(), 6, "read scope should list only the read tools");
    for t in tools {
        assert_eq!(
            t["annotations"]["readOnlyHint"], true,
            "read scope must not advertise a write tool: {}",
            t["name"]
        );
    }
    let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert!(
        !names.contains(&"tasqx_add_task"),
        "write tool leaked into read-scope list"
    );
}

#[test]
fn new_relationship_tools_are_write_scoped() {
    let engine = engine();
    let server = McpServer::new(&engine, Scope::Read);
    for (id, name, args) in [
        (1, "tasqx_annotate_task", json!({ "ref": 1, "body": "x" })),
        (
            2,
            "tasqx_add_dependency",
            json!({ "ref": 1, "depends_on": 2 }),
        ),
    ] {
        let resp = call(&server, id, name, args);
        assert!(is_error(&resp), "{name} must be refused under read scope");
        let msg = resp["result"]["content"][0]["text"].as_str().unwrap();
        assert!(
            msg.contains("read-only") || msg.contains("write scope"),
            "{name} refusal should say why: {msg}"
        );
    }
}

// ---- operator-selected scope -------------------------------------------------

#[test]
fn scope_is_a_capability_choice_not_a_credential() {
    assert_eq!(Scope::Read.as_str(), "read");
    assert_eq!(Scope::Write.as_str(), "write");
    assert!(!Scope::Read.allows_write());
    assert!(Scope::Write.allows_write());
}

/// All four are writes, and a read-only server refuses them before the engine
/// is touched.
#[test]
fn the_corrective_tools_are_write_scoped() {
    let engine = engine();
    engine.task_add(&json!({ "title": "t" })).expect("add");
    let server = McpServer::new(&engine, Scope::Read);
    for (tool, args) in [
        ("tasqx_untag_task", json!({ "ref": 1, "tags": ["x"] })),
        (
            "tasqx_remove_dependency",
            json!({ "ref": 1, "depends_on": 1 }),
        ),
        ("tasqx_reopen_task", json!({ "ref": 1 })),
        ("tasqx_cancel_task", json!({ "ref": 1 })),
    ] {
        assert!(
            is_error(&call(&server, 1, tool, args)),
            "`{tool}` must not be reachable from a read-only server"
        );
    }
}

// ---- the read-only refusal names the fix (audit #225.11) ---------------------

#[test]
fn the_read_only_refusal_names_the_flag_that_fixes_it() {
    let engine = engine();
    let server = McpServer::new(&engine, Scope::Read);
    let resp = call(&server, 1, "tasqx_add_task", json!({ "title": "nope" }));
    assert!(is_error(&resp));
    let text = resp["result"]["content"][0]["text"].as_str().unwrap();
    assert!(
        text.contains("tasqx mcp serve --scope write"),
        "the refusal should name the exact fix, since a retry or a workaround \
         cannot succeed on this surface: {text}"
    );
}
