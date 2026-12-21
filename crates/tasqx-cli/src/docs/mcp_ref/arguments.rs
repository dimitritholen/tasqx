//! A tool's arguments, from its own `inputSchema`.

use serde_json::Value;
use tasqx_core::mcp::ToolDoc;

use crate::docs::api_ref::{param_doc, schema_badge};
use crate::docs::params::Param;
use crate::docs::parts::describe;

/// One row per argument.
///
/// An argument no action forwards is one the server reads and consumes
/// (`include_json`, `view`, the action selector, `claim`), and it is labelled
/// so: it exists here and nowhere else, which is what a reader moving between
/// MCP and the JSON API needs to know. A group (`set`, `tokens`) is the
/// method's params under one key, and says so.
pub(super) fn arguments(tool: &'static ToolDoc) -> Vec<Param<'static>> {
    let required: Vec<&str> = tool.schema["required"]
        .as_array()
        .map(|r| r.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let Some(props) = tool.schema["properties"].as_object() else {
        return Vec::new();
    };
    props
        .iter()
        .map(|(name, prop)| {
            let (ty, desc) = describe_argument(tool, name, prop);
            Param {
                name: name.clone().into(),
                ty: ty.into(),
                required: required.contains(&name.as_str()),
                html_desc: desc.into(),
                ..Param::default()
            }
        })
        .collect()
}

fn describe_argument(tool: &'static ToolDoc, name: &str, prop: &Value) -> (&'static str, String) {
    // A forwarded argument IS a method param, so the JSON API's own lookup
    // describes it.
    if let Some((method, param)) = forwarded(tool, name) {
        let (ty, _, desc) = param_doc(method, param);
        let renamed = if param == name {
            String::new()
        } else {
            format!(" Sent to <code>{method}</code> as <code>{param}</code>.")
        };
        return (ty, format!("{desc}{renamed}"));
    }
    let own = describe(prop["description"].as_str().unwrap_or_default());
    let desc = if tool.is_group(name) {
        format!("{own} Its keys are the method's own parameters.")
    } else {
        format!("<em>MCP only.</em> {own}")
    };
    (schema_badge(prop), desc)
}

/// The method param `name` feeds on some action of `tool`, with that action's
/// method: the first action that forwards it.
pub(super) fn forwarded(
    tool: &'static ToolDoc,
    name: &str,
) -> Option<(&'static str, &'static str)> {
    tool.actions
        .iter()
        .find_map(|a| tool.feeds(a.action, name).map(|param| (a.method, param)))
}
