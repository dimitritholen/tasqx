//! The consolidated MCP roster (D291, D292): sixteen tools grouped by object
//! and by effect, the 43 earlier tools kept callable as aliases, plain
//! schemas and one pagination contract.
//!
//! The load-bearing test is the parity walk: every action of every new tool
//! is run beside the old tool it replaces, on twin stores with the clock
//! pinned, and the two must leave the same events and answer the same bytes
//! (ids aside). That is what "the audit and events are identical" means.

mod common;

#[path = "mcp_roster/actions.rs"]
mod actions;
#[path = "mcp_roster/legacy.rs"]
mod legacy;
#[path = "mcp_roster/listing.rs"]
mod listing;
#[path = "mcp_roster/nulls.rs"]
mod nulls;
#[path = "mcp_roster/outcome_tools.rs"]
mod outcome_tools;
#[path = "mcp_roster/pages.rs"]
mod pages;
#[path = "mcp_roster/parity.rs"]
mod parity;

use serde_json::{json, Value};
use tasqx_core::McpServer;

const PIN: &str = "2026-12-20T09:00:00Z";

fn listed(server: &McpServer) -> Vec<Value> {
    server
        .handle_message(&json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }))
        .expect("tools/list answers")["result"]["tools"]
        .as_array()
        .expect("a tools array")
        .clone()
}

fn names(tools: &[Value]) -> Vec<String> {
    tools
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_string())
        .collect()
}

fn text_of(result: &Value) -> String {
    result["result"]["content"]
        .as_array()
        .map(|blocks| {
            blocks
                .iter()
                .filter_map(|b| b["text"].as_str())
                .collect::<Vec<_>>()
                .join("\n---\n")
        })
        .unwrap_or_default()
}

fn json_of(result: &Value) -> Value {
    let text = result["result"]["content"]
        .as_array()
        .and_then(|c| c.last())
        .and_then(|b| b["text"].as_str())
        .expect("a text block");
    serde_json::from_str(text).unwrap_or(Value::String(text.to_string()))
}
