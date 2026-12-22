//! Adding, updating and removing memory docs: the scope each needs, and what a
//! removal or a cleared project leaves.

use crate::common::{engine, is_error, mcp_call as call};
use crate::tool_text;
use serde_json::json;
use tasqx_core::{Engine, McpServer, Scope};

#[test]
fn memory_add_is_write_scoped_but_search_works_read_only() {
    let engine = engine();

    // Seed one doc through a write session.
    let writer = McpServer::new(&engine, Scope::Write);
    let added = call(
        &writer,
        1,
        "tasqx_add_memory",
        json!({ "title": "Deploy runbook", "body": "deploys go through the blue-green pipeline" }),
    );
    assert!(!is_error(&added), "add_memory failed: {added}");
    assert!(tool_text(&added)["id"].is_string());

    // A read-only session can consult knowledge but not write it.
    let reader = McpServer::new(&engine, Scope::Read);
    let found = call(
        &reader,
        2,
        "tasqx_search_memory",
        json!({ "query": "blue-green" }),
    );
    assert!(!is_error(&found), "search under read scope failed: {found}");
    assert_eq!(tool_text(&found)["count"], 1);

    let refused = call(
        &reader,
        3,
        "tasqx_add_memory",
        json!({ "title": "nope", "body": "nope" }),
    );
    assert!(is_error(&refused), "add_memory must be refused read-only");
}

// ---- memory removal reaches the agent that wrote the memory ------------------

/// An agent that writes a wrong memory must be able to take it back.
///
/// The field report: a memory asserting three skills had been archived turned
/// out to be wrong for one of them twenty minutes later, and with no remove tool
/// the only available repair was to write a SECOND memory contradicting the
/// first. Both then sit in the store, `memory.search` returns both bm25-ranked
/// with no recency weighting and no supersession relation, and the next reader
/// gets a true document and a false one with no signal which is which. Writing
/// is not a correctness feature on its own; writing plus retracting is.
#[test]
fn remove_memory_retracts_a_doc_the_agent_wrote() {
    let engine = engine();
    let server = McpServer::new(&engine, Scope::Write);

    let added = tool_text(&call(
        &server,
        1,
        "tasqx_add_memory",
        json!({ "title": "wrong claim", "body": "three skills were archived" }),
    ));
    let id = added["id"].as_str().expect("the new doc's id").to_string();

    let found = tool_text(&call(
        &server,
        2,
        "tasqx_search_memory",
        json!({ "query": "three skills were archived" }),
    ));
    assert_eq!(found["count"], json!(1), "the doc must be findable first");

    let removed = call(&server, 3, "tasqx_remove_memory", json!({ "id": id }));
    assert!(!is_error(&removed));
    assert_eq!(tool_text(&removed)["removed"], json!(true));

    let gone = tool_text(&call(
        &server,
        4,
        "tasqx_search_memory",
        json!({ "query": "three skills were archived" }),
    ));
    assert_eq!(
        gone["count"],
        json!(0),
        "a retracted memory that search still returns is the failure this closes"
    );
}

/// Removing an id that is not there is `not_found`, not a silent success: an
/// agent told "removed" about a doc still in the store would stop trying.
#[test]
fn removing_an_unknown_memory_id_is_not_found() {
    let engine = engine();
    let server = McpServer::new(&engine, Scope::Write);
    let out = call(
        &server,
        1,
        "tasqx_remove_memory",
        json!({ "id": "019f6a1f-0000-0000-0000-000000000000" }),
    );
    assert!(is_error(&out));
}

/// The removal is a write, and a read-only server refuses it before the engine
/// is touched — the same fence `tasqx_add_memory` sits behind.
#[test]
fn remove_memory_is_write_scoped() {
    let engine = engine();
    let added = engine
        .memory_add(&json!({ "title": "kept", "body": "not going anywhere" }))
        .expect("doc");
    let server = McpServer::new(&engine, Scope::Read);

    let out = call(
        &server,
        1,
        "tasqx_remove_memory",
        json!({ "id": added["id"] }),
    );
    assert!(is_error(&out));
    let still_there = engine
        .memory_search(&json!({ "query": "not going anywhere" }))
        .expect("search");
    assert_eq!(still_there["count"], json!(1));
}

/// The one claim on this tool that a caller cannot discover by trying: the
/// removal is permanent.
///
/// `tasqx undo` (D54) covers task edits and deliberately not memory docs — the
/// event log records that a doc was removed and does not carry its body, so
/// there is nothing to put back. A human at the CLI re-states a note they wrote;
/// an agent handed a delete with no mention of that reads it as reversible,
/// because every other write it can reach through this server is.
#[test]
fn the_removal_tool_says_the_removal_cannot_be_undone() {
    let roster = tasqx_core::mcp::tool_roster();
    assert!(
        roster
            .iter()
            .any(|(n, write)| *n == "tasqx_remove" && *write),
        "the removal tool must ship as a write tool"
    );
    let listed = McpServer::new(&engine(), Scope::Write)
        .with_legacy_tools(true)
        .handle_message(&json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }))
        .expect("tools/list is a request");
    let tool = listed["result"]["tools"]
        .as_array()
        .expect("tools array")
        .iter()
        .find(|t| t["name"] == "tasqx_remove_memory")
        .expect("the removal tool is listed");
    let description = tool["description"].as_str().expect("a description");
    assert!(
        description.contains("permanent"),
        "the description must say the removal is permanent, got: {description}"
    );
    assert!(
        description.contains("undo"),
        "the description must name `undo` as the thing that does NOT cover it, got: {description}"
    );
    assert_eq!(
        tool["annotations"]["destructiveHint"],
        json!(true),
        "the host's confirmation gate is the safeguard here (DESIGN §7), so the hint that \
         triggers it may not be false"
    );
}

// ---- tasqx_update_memory: `project: null` clears the scope (#4202, D251) ----

#[test]
fn update_memory_passes_a_null_project_through_to_clear_it() {
    let engine = Engine::open_in_memory().expect("engine");
    tasqx_core::dispatch(&engine, "project.create", &json!({ "name": "ledger" })).expect("project");
    let id = tasqx_core::dispatch(
        &engine,
        "memory.add",
        &json!({ "title": "R", "body": "b", "project": "ledger" }),
    )
    .expect("add")["id"]
        .clone();
    let server = McpServer::new(&engine, Scope::Write).with_legacy_tools(true);
    let resp = call(
        &server,
        1,
        "tasqx_update_memory",
        json!({ "id": id, "project": null }),
    );
    assert!(!is_error(&resp), "{resp}");
    let doc = tasqx_core::dispatch(&engine, "memory.get", &json!({ "id": id })).expect("get");
    assert!(doc["project"].is_null(), "{doc}");

    let listed = server
        .handle_message(&json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }))
        .unwrap();
    let tool = listed["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "tasqx_update_memory")
        .unwrap();
    // D292: one type, never a list of two. `""` clears it on the new
    // `tasqx_memory` update; the earlier tool refuses it as it always did.
    assert_eq!(
        tool["inputSchema"]["properties"]["project"]["type"],
        json!("string")
    );
    let resp = call(
        &server,
        3,
        "tasqx_update_memory",
        json!({ "id": id, "project": "ledger" }),
    );
    assert!(!is_error(&resp), "{resp}");
    let resp = call(
        &server,
        4,
        "tasqx_update_memory",
        json!({ "id": id, "project": "" }),
    );
    assert!(is_error(&resp), "{resp}");
    let resp = call(
        &server,
        5,
        "tasqx_memory",
        json!({ "action": "update", "id": id, "project": "" }),
    );
    assert!(!is_error(&resp), "{resp}");
    let doc = tasqx_core::dispatch(&engine, "memory.get", &json!({ "id": id })).expect("get");
    assert!(doc["project"].is_null(), "{doc}");
}

/// D357: `memory.import` reads files on the computer tasqx runs on, which is
/// not always the one the agent is on. No tool reaches it, and a `path` given
/// to the memory tools is refused instead of read.
#[test]
fn an_mcp_caller_cannot_have_a_folder_imported() {
    let engine = engine();
    let server = McpServer::new(&engine, Scope::Write);
    let dir = std::env::temp_dir().join(format!("tasqx-mcp-import-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("a.md"), "# Secret\n\nhunter2").unwrap();
    let path = dir.to_str().unwrap();

    for (tool, args) in [
        ("memory.import", json!({ "path": path })),
        ("tasqx_import_memory", json!({ "path": path })),
        ("tasqx_add_memory", json!({ "path": path })),
        (
            "tasqx_add_memory",
            json!({ "title": "t", "body": "b", "path": path }),
        ),
        ("tasqx_memory", json!({ "action": "import", "path": path })),
        (
            "tasqx_memory",
            json!({ "action": "add", "title": "t", "body": "b", "path": path }),
        ),
    ] {
        let answer = call(&server, 1, tool, args.clone());
        let refused = answer.get("error").is_some() || is_error(&answer);
        assert!(refused, "{tool} {args}: {answer}");
        assert!(!answer.to_string().contains("hunter2"), "{answer}");
    }
    let docs = engine.memory_list(&json!({})).unwrap();
    assert_eq!(docs["count"], 0, "nothing was stored: {docs}");
    let _ = std::fs::remove_dir_all(&dir);
}
