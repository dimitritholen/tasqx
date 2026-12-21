//! Unit tests of the MCP server, one file per topic. What drives it over
//! `handle_message` is in `tests/mcp/`.

use super::listing::tool_specs;
use crate::engine::Engine;

mod calls;
mod exposure;
mod protocol;
mod schema_params;
mod schema_values;

/// Read the JSON-Schema `enum` array at `properties.<prop>[.items]` of a
/// tool's `inputSchema`, as the strings an agent would actually see.
///
/// The tests below deliberately go through the *published schema* rather
/// than through the Rust constants it is built from. Asserting the schema
/// equals the constant it is rendered from would be a tautology; asserting
/// that every value the schema advertises is one the engine really honors
/// is the property that was unguarded.
pub(super) fn schema_enum(tool: &str, prop: &str, in_items: bool) -> Vec<String> {
    let specs = tool_specs();
    let spec = specs.iter().find(|s| s.name == tool).expect("no such tool");
    let mut node = &spec.schema["properties"][prop];
    if in_items {
        node = &node["items"];
    }
    node["enum"]
        .as_array()
        .unwrap_or_else(|| panic!("{tool}.{prop} has no enum in its schema"))
        .iter()
        .map(|v| v.as_str().expect("enum values are strings").to_string())
        .collect()
}

pub(super) fn engine() -> Engine {
    Engine::open_in_memory().expect("in-memory store")
}
