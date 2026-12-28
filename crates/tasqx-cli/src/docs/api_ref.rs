//! The JSON API reference: one page per method.
//!
//! # Nothing here is retyped
//!
//! | What | Where it comes from |
//! |---|---|
//! | the methods and their parameters | `tasqx_core::PARAMS` |
//! | which parameters are required | [`super::methods::METHODS`], itself bound to the engine's own "missing required field" complaint |
//! | a parameter's type and description | the MCP tool's `inputSchema` when a tool maps to the method; [`param_docs`] for the ones no schema describes |
//! | the response shape | `tasqx_core::response_docs::result_shape`, held equal to the conformance freeze |
//! | the command that reaches it | [`super::verbs::VERBS`] and `cmddoc`'s own summary |
//! | the MCP tool that reaches it, or why none does | `tasqx_core::mcp::tool_docs` and `unexposed_methods` |
//!
//! The example is the one hand-written thing, and most of those answers are
//! captured from the real binary. One that cannot be says why on the page, so a
//! reader does not mistake it for one they can reproduce ([`examples`]).

use super::grid;
use super::methods::METHODS;
use super::pages::{Branch, Leaf};
use super::params::{field_head, field_list, param_table};
use super::parts::{code_link, describe, h2, opening, p, slug};
use crate::html::esc;

mod calls;
mod examples;
mod param_docs;
mod params;
#[cfg(test)]
mod tests;

pub(super) use calls::{action_phrase, form_for, tool_call, tool_for, verbs_for};
pub(super) use examples::{example, example_params, response_json};
pub(super) use params::{param_doc, schema_badge};

/// The objects the reference is grouped by, in reading order: `(prefix, heading)`.
///
/// `tokens.recompute` files under `token` with `token.add`/`token.remove` — the
/// two spellings are one subject, and a reader looking for "what tasqx knows
/// about token spend" should not have to know that one of the three is plural.
const GROUPS: [(&str, &str); 19] = [
    ("project", "Project methods"),
    ("task", "Task methods"),
    ("tag", "Tag methods"),
    ("annotation", "Annotation methods"),
    ("check", "Check methods"),
    ("dependency", "Dependency methods"),
    ("link", "Link methods"),
    ("graph", "Graph methods"),
    ("memory", "Memory methods"),
    ("note", "Note methods"),
    ("token", "Token methods"),
    ("report", "Report methods"),
    ("store", "Store methods"),
    ("sync", "Sync methods"),
    ("event", "Event methods"),
    ("git", "Git methods"),
    ("reminder", "Reminder methods"),
    ("core", "Core methods"),
    ("otlp", "OTLP methods"),
];

/// Every method's page, under the object it acts on.
pub(super) fn branches() -> Vec<Branch> {
    GROUPS
        .iter()
        .map(|(object, title)| Branch {
            heading: Some((heading_id(title), *title)),
            pages: methods_of(object).into_iter().map(leaf).collect(),
        })
        .collect()
}

fn heading_id(title: &str) -> String {
    format!("h-{}", slug(title))
}

fn leaf(method: &str) -> Leaf {
    Leaf {
        id: format!("api-{method}"),
        label: method.to_string(),
        title: method.to_string(),
        body: body(method),
    }
}

/// The methods filed under one [`GROUPS`] prefix, in `PARAMS` order.
fn methods_of(object: &str) -> Vec<&'static str> {
    tasqx_core::PARAMS
        .iter()
        .map(|(m, _, _)| *m)
        .filter(|m| group_of(m) == object)
        .collect()
}

/// Which [`GROUPS`] prefix a method belongs to.
pub(super) fn group_of(method: &str) -> &str {
    let head = method.split('.').next().unwrap_or(method);
    if head == "tokens" {
        "token"
    } else {
        head
    }
}

/// Every method under its object, for the page they hang off.
pub(super) fn index() -> String {
    GROUPS
        .iter()
        .map(|(object, title)| {
            let links: Vec<String> = methods_of(object)
                .iter()
                .map(|m| format!("<li>{}</li>", code_link(&format!("api-{m}"), m)))
                .collect();
            format!(
                "<h3 id=\"{}\">{}</h3><ul class=\"names\">{}</ul>",
                heading_id(title),
                esc(title),
                links.concat()
            )
        })
        .collect()
}

fn body(method: &str) -> String {
    let id = format!("api-{method}");
    let part = |name: &str, text: &str| h2(&format!("h-{id}-{name}"), text);
    [
        opening(method_row(method).1),
        objects(method),
        part("parameters", "Parameters"),
        parameters(&id, method),
        part("response", "What it returns"),
        response_tables(method),
        part("example", "Example"),
        calls::over_json(method),
        part("mcp", "With the MCP tool"),
        calls::over_mcp(method),
        part("cli", "On the command line"),
        calls::on_the_command_line(method),
    ]
    .concat()
}

/// The objects this method acts on or answers with: the same function the
/// object pages list their operations from, so the links run both ways.
fn objects(method: &str) -> String {
    let links: Vec<String> = super::obj_ref::objects_of(method)
        .iter()
        .map(|o| format!("<a href=\"#{}\">{}</a>", o.id, esc(o.name)))
        .collect();
    if links.is_empty() {
        return String::new();
    }
    p(&format!("Objects: {}.", links.join(", ")))
}

fn parameters(id: &str, method: &str) -> String {
    let rows = params::params_of(method);
    if rows.is_empty() {
        return p("None. Send <code>params</code> as <code>{}</code>, or leave it out.");
    }
    param_table(id, "Parameter", &rows)
}

/// The [`super::methods::METHODS`] row for a method: `(required params, returns cell)`.
///
/// Panics for a method with no row, which cannot happen past
/// `documented_methods_match_core_capabilities` — that guard holds the table
/// equal to `core.capabilities`, so a miss here is that test being deleted.
fn method_row(method: &str) -> (&'static [&'static str], &'static str) {
    METHODS
        .iter()
        .find(|(m, _, _)| *m == method)
        .map(|(_, required, returns)| (*required, *returns))
        .unwrap_or_else(|| panic!("no METHODS row for `{method}`"))
}

/// One table per object the response carries: `result`, then each nested row
/// under the path that reaches it.
fn response_tables(method: &str) -> String {
    let shape = tasqx_core::response_docs::result_shape(method);
    assert!(
        !shape.is_empty(),
        "`{method}` has no documented response shape; add it to tasqx_core::response_docs::result_shape"
    );
    // Consecutive groups under one path are ONE object, composed the way the
    // freeze composes it, so they render as one table.
    shape
        .chunk_by(|a, b| a.0 == b.0)
        .map(|groups| {
            let rows: Vec<(String, String)> = groups
                .iter()
                .flat_map(|(_, group)| group.iter())
                .map(|f| (field_head(f.key, f), describe(f.desc)))
                .collect();
            let path = esc(groups[0].0);
            format!(
                "<p class=\"path\"><code>{path}</code></p>{}",
                field_list(&rows)
            )
        })
        .collect()
}

/// The table of methods no MCP tool reaches, with the reason for each.
pub(super) fn unexposed() -> String {
    let rows: Vec<Vec<String>> = tasqx_core::mcp::unexposed_methods()
        .iter()
        .map(|(method, why)| vec![code_link(&format!("api-{method}"), method), describe(why)])
        .collect();
    grid::table(&["Method", "Why it has no tool"], &rows)
}
