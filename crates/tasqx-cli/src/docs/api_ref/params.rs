//! What a method takes: each parameter's type, default and description.

use std::borrow::Cow;

use serde_json::Value;

use super::calls::tool_for;
use super::method_row;
use super::param_docs::PARAM_DOCS;
use crate::docs::params::Param;
use crate::docs::parts::describe;

/// The parameters a method takes, in `PARAMS` order, each with its type,
/// required-ness, default and description.
pub(super) fn params_of(method: &str) -> Vec<Param<'static>> {
    let accepted = accepted_params(method);
    let required = required_params(method);
    accepted
        .iter()
        .map(|name| {
            let (ty, default, desc) = param_doc(method, name);
            Param {
                name: Cow::Borrowed(name),
                ty: ty.into(),
                required: required.contains(name),
                default: default.map(Cow::Borrowed),
                html_desc: desc,
                inline: &[],
            }
        })
        .collect()
}

/// The accepted key set for a method, from the engine's own table.
pub(super) fn accepted_params(method: &str) -> &'static [&'static str] {
    tasqx_core::PARAMS
        .iter()
        .find(|(m, _, _)| *m == method)
        .map(|(_, accepted, _)| *accepted)
        .unwrap_or_else(|| panic!("`{method}` is not in tasqx_core::PARAMS"))
}

/// The names [`super::methods::METHODS`] lists as required — the spelling the engine's
/// "missing required field" complaint is checked against.
fn required_params(method: &str) -> &'static [&'static str] {
    method_row(method).0
}

/// A parameter's type, default and description.
///
/// [`PARAM_DOCS`] first, because it is the override as well as the fallback,
/// then the MCP tool's own `inputSchema` — the description an agent is already
/// choosing this argument from, so the page and the tool cannot teach two
/// different things about one key. A parameter with neither is a panic at
/// generation time and a red test before that: an undescribed parameter is the
/// hole this page exists to close.
pub(in crate::docs) fn param_doc(
    method: &str,
    name: &str,
) -> (&'static str, Option<&'static str>, Cow<'static, str>) {
    if let Some((_, _, ty, default, desc)) = PARAM_DOCS
        .iter()
        .find(|(m, param, ..)| *m == method && *param == name)
    {
        let default = if default.is_empty() {
            None
        } else {
            Some(*default)
        };
        return (ty, default, Cow::Borrowed(*desc));
    }
    if let Some(prop) = described_property(method, name) {
        return (
            schema_badge(prop),
            None,
            Cow::Owned(describe(prop["description"].as_str().unwrap_or_default())),
        );
    }
    panic!(
        "`{method}.{name}` has no description: it is in tasqx_core::PARAMS, no MCP schema \
         describes it, and PARAM_DOCS in docs/api_ref/param_docs does not either"
    );
}

/// The `inputSchema` property for one param of the tool that maps to `method`,
/// when that property carries a description.
///
/// A property without one is not a source: several exist (`tags`,
/// `include_archived`, a project's `name`), each obvious enough to an agent
/// reading the tool's own prose and to nobody arriving at a reference page.
/// Those fall through to [`PARAM_DOCS`], which is why the fallback table's
/// guard asks whether a schema DESCRIBES a key rather than whether it lists
/// one.
pub(in crate::docs) fn described_property(method: &str, name: &str) -> Option<&'static Value> {
    let (_, action) = tool_for(method)?;
    let prop = action.legacy_schema.get("properties")?.get(name)?;
    let desc = prop.get("description")?.as_str()?;
    (!desc.trim().is_empty()).then_some(prop)
}

/// The JSON-Schema `type` of a property, as a badge: `string`, `integer`,
/// `array of string`, or `any` when the schema states none.
pub(in crate::docs) fn schema_badge(prop: &Value) -> &'static str {
    // `ref` is `["integer", "string"]` — a short id or a uuid — and a schema
    // that states two types is answering the question the badge asks, so it is
    // spelled rather than flattened to "any".
    if let Some(list) = prop["type"].as_array() {
        let names: Vec<&str> = list.iter().filter_map(Value::as_str).collect();
        return match names.as_slice() {
            ["integer", "string"] | ["string", "integer"] => "integer or string",
            ["string", "null"] | ["null", "string"] => "string or null",
            _ => "any",
        };
    }
    let ty = prop["type"].as_str().unwrap_or("any");
    let item = prop["items"]["type"].as_str();
    match (ty, item) {
        ("array", Some("string")) => "array of string",
        ("array", Some("object")) => "array of object",
        ("array", _) => "array",
        ("string", _) => "string",
        ("integer", _) => "integer",
        ("number", _) => "number",
        ("boolean", _) => "boolean",
        ("object", _) => "object",
        _ => "any",
    }
}
