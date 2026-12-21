//! Tests for the bundled MCP server (DESIGN.md §7, §12-D7).
//!
//! These drive the pure `McpServer::handle_message` function directly against a
//! real in-memory Engine — no stdio piping — exercising the initialize
//! handshake, tools/list, tools/call, scope enforcement, and ApiError
//! passthrough as `isError` results. Each module in `mcp/` holds one subject;
//! what more than one of them needs stands here.

mod common;

#[path = "mcp/add_and_next.rs"]
mod add_and_next;
#[path = "mcp/annotations.rs"]
mod annotations;
#[path = "mcp/complete_task.rs"]
mod complete_task;
#[path = "mcp/corrections.rs"]
mod corrections;
#[path = "mcp/errors.rs"]
mod errors;
#[path = "mcp/handshake_size.rs"]
mod handshake_size;
#[path = "mcp/history.rs"]
mod history;
#[path = "mcp/instructions.rs"]
mod instructions;
#[path = "mcp/long_bodies.rs"]
mod long_bodies;
#[path = "mcp/memory_reads.rs"]
mod memory_reads;
#[path = "mcp/memory_writes.rs"]
mod memory_writes;
#[path = "mcp/protocol.rs"]
mod protocol;
#[path = "mcp/refresh_sweep.rs"]
mod refresh_sweep;
#[path = "mcp/rulings.rs"]
mod rulings;
#[path = "mcp/scope.rs"]
mod scope;
#[path = "mcp/session_project.rs"]
mod session_project;
#[path = "mcp/start_task.rs"]
mod start_task;
#[path = "mcp/task_rows.rs"]
mod task_rows;
#[path = "mcp/tool_list.rs"]
mod tool_list;
#[path = "mcp/view_and_json.rs"]
mod view_and_json;

use serde_json::Value;

/// Extract and parse the first text-content block of a tools/call result.
fn tool_text(result: &Value) -> Value {
    let text = result["result"]["content"][0]["text"]
        .as_str()
        .expect("tools/call result carries text content");
    serde_json::from_str(text).unwrap_or(Value::String(text.to_string()))
}

/// Parse the machine-readable JSON block of a tools/call result.
///
/// `tasqx_get_task` leads with the rendered markdown view and carries its JSON
/// behind it, so for that one tool the JSON is the LAST block, not the first.
/// Every other tool returns a single block, where first and last coincide —
/// which is why this is a separate helper and `tool_text` still pins "block
/// zero is the JSON" for all of them.
fn tool_json(result: &Value) -> Value {
    let text = result["result"]["content"]
        .as_array()
        .and_then(|c| c.last())
        .and_then(|b| b["text"].as_str())
        .expect("tools/call result carries text content");
    serde_json::from_str(text).unwrap_or(Value::String(text.to_string()))
}
