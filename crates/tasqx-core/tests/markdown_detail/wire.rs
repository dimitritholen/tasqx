//! The view as the MCP server sends it: first in `tasqx_get_task`'s answer, with the
//! JSON behind it, and in no other tool's.

use serde_json::{json, Value};
use tasqx_core::{dispatch, Engine, McpServer, Scope};

/// Drive one `tools/call` against a scratch engine and return its result.
///
/// The entrypoint is `handle_message`, which returns `Option<Value>` — `None`
/// for a notification, which a `tools/call` never is. `crates/tasqx-core/tests/mcp.rs`
/// drives the server the same way; this mirrors it rather than inventing a
/// second style.
fn call_tool(server: &McpServer, name: &str, args: Value) -> Value {
    let req = json!({
        "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": { "name": name, "arguments": args }
    });
    server
        .handle_message(&req)
        .expect("tools/call always answers")
        .get("result")
        .cloned()
        .expect("a successful call carries result")
}

/// D49's ordering, on the call that asks for both blocks — which since D151 is
/// the call that names `include_json: true`, the default being the view alone.
#[test]
fn get_task_returns_the_rendered_view_first_and_the_json_second() {
    let engine = Engine::open_in_memory().expect("engine");
    dispatch(&engine, "task.add", &json!({ "title": "measure me" })).expect("add");
    let server = McpServer::new(&engine, Scope::Read);

    let result = call_tool(
        &server,
        "tasqx_get_task",
        json!({ "ref": 1, "include_json": true }),
    );
    let content = result["content"].as_array().expect("content array");

    assert_eq!(content.len(), 2, "got: {content:#?}");
    let view = content[0]["text"].as_str().expect("markdown block");
    assert!(view.starts_with("## #1 · measure me"), "got:\n{view}");
    let raw = content[1]["text"].as_str().expect("json block");
    assert!(raw.trim_start().starts_with('{'), "got:\n{raw}");
}

/// Every tool but the two rendered ones returns one block whatever it is
/// asked — and those two now return one block as well unless
/// `include_json: true` asks for the second (D151).
#[test]
fn every_other_tool_still_returns_exactly_one_block() {
    let engine = Engine::open_in_memory().expect("engine");
    let server = McpServer::new(&engine, Scope::Read);
    let result = call_tool(&server, "tasqx_list_tasks", json!({}));
    assert_eq!(result["content"].as_array().expect("content").len(), 1);
}
