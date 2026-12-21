//! The MCP reference: one page per tool, built from the server.
//!
//! Every page comes from `tasqx_core::mcp::tool_docs()`, the table `tools/list`
//! serves, so a tool's name, scope, hints, description and arguments reach the
//! guide from the only place they exist. A tool can neither ship undocumented
//! nor stay on a page after it is removed.
//!
//! **The result is not repeated.** A tool maps onto a JSON API method and hands
//! back that method's own result, so its shape is documented once, in the
//! [JSON API reference](super::api_ref), and each tool links to it.

use std::sync::LazyLock;

use tasqx_core::mcp::{ActionDoc, ToolDoc};

use super::api_ref::{example_params, tool_call};
use super::grid;
use super::pages::{Branch, Leaf};
use super::params::param_table;
use super::parts::{code_link, describe, h2, opening, p, split_sentence};
use super::term::snippet;

mod arguments;
#[cfg(test)]
mod tests;

use arguments::arguments;

/// Built once per process: `tool_docs()` allocates, and every page, every count
/// and every guard would otherwise rebuild the roster.
static TOOLS: LazyLock<Vec<ToolDoc>> = LazyLock::new(tasqx_core::mcp::tool_docs);

/// Every tool's page.
pub(super) fn branches() -> Vec<Branch> {
    vec![Branch {
        heading: None,
        pages: TOOLS.iter().map(leaf).collect(),
    }]
}

fn leaf(tool: &'static ToolDoc) -> Leaf {
    Leaf {
        id: format!("mcp-{}", tool.name),
        label: tool.name.to_string(),
        title: tool.name.to_string(),
        body: body(tool),
    }
}

/// How many tools a read-only server leaves out, and which they are.
pub(super) fn scope() -> String {
    let (write, read): (Vec<&ToolDoc>, Vec<&ToolDoc>) = TOOLS.iter().partition(|t| t.write);
    p(&format!(
        "A read-only server lists {} tools. The {} that write are not in its \
         <code>tools/list</code> at all, so an agent is never pointed at a call it will be \
         refused.",
        read.len(),
        write.len(),
    ))
}

/// The `initialize` exchange. The version comes from the crate: a typed one
/// stops being true at the next release with nothing to notice.
pub(super) fn initialize() -> String {
    snippet(
        "echo '{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{\"protocolVersion\":\"2024-11-05\",\"capabilities\":{},\"clientInfo\":{\"name\":\"demo\",\"version\":\"1\"}}}' | tasqx mcp serve 2>/dev/null | sed 's/\"instructions\":\"[^\"]*\"/\"instructions\":\"…\"/'",
        &format!(
            "{{\"id\":1,\"jsonrpc\":\"2.0\",\"result\":{{\"capabilities\":{{\"prompts\":{{}},\"tools\":{{}}}},\
             \"instructions\":\"…\",\"protocolVersion\":\"2024-11-05\",\
             \"serverInfo\":{{\"name\":\"tasqx\",\"version\":\"{}\"}}}}}}",
            env!("CARGO_PKG_VERSION")
        ),
    )
}

/// Every tool with its scope and what it does, for the page they hang off.
pub(super) fn index() -> String {
    let rows: Vec<Vec<String>> = TOOLS
        .iter()
        .map(|t| {
            vec![
                code_link(&format!("mcp-{}", t.name), t.name),
                scope_word(t.write).to_string(),
                describe(split_sentence(t.description).0),
            ]
        })
        .collect();
    grid::table(&["Tool", "Scope", "What it does"], &rows)
}

fn scope_word(write: bool) -> &'static str {
    if write {
        "write"
    } else {
        "read"
    }
}

fn body(tool: &'static ToolDoc) -> String {
    let id = format!("mcp-{}", tool.name);
    let part = |name: &str, text: &str| h2(&format!("h-{id}-{name}"), text);
    let mut out = opening(&describe(tool.description));
    out.push_str(&p(&hints(tool)));
    out.push_str(&part("calls", "What it calls"));
    out.push_str(&calls(tool));
    out.push_str(&part("arguments", "Arguments"));
    let rows = arguments(tool);
    if rows.is_empty() {
        out.push_str(&p("None."));
    } else {
        out.push_str(&param_table(&id, "Argument", &rows));
    }
    out.push_str(&part("example", "Example"));
    out.push_str(&example(tool));
    out
}

/// The facts a client's confirmation policy keys off, as sentences.
fn hints(tool: &ToolDoc) -> String {
    let mut out = format!("It needs {} scope.", scope_word(tool.write));
    if tool.destructive {
        out.push_str(" It is marked destructive.");
    }
    if tool.idempotent {
        out.push_str(" Calling it twice does the same as calling it once.");
    }
    out
}

/// The method behind the tool, or the method each action picks.
fn calls(tool: &ToolDoc) -> String {
    let method = |a: &ActionDoc| code_link(&format!("api-{}", a.method), a.method);
    if let [only] = tool.actions.as_slice() {
        return p(&format!(
            "{}, whose page has the shape of the result.",
            method(only)
        ));
    }
    let key = tool.selector.unwrap_or("action");
    let rows: Vec<Vec<String>> = tool
        .actions
        .iter()
        .map(|a| {
            let action = match a.action {
                "" => "(left out)".to_string(),
                action => format!("<code>{action}</code>"),
            };
            let scope = scope_word(a.write).to_string();
            let earlier = format!("<code>{}</code>", a.legacy);
            vec![action, method(a), scope, earlier]
        })
        .collect();
    let above = p(&format!(
        "<code>{key}</code> picks the method. Each method's page has the shape of its result."
    ));
    let headers = [key, "Method", "Scope", "Earlier tool"];
    format!("{above}{}", grid::table(&headers, &rows))
}

/// A `tools/call` for this tool's first action, with the arguments the JSON
/// API's example for the same method sends, so the two pages show one call.
fn example(tool: &ToolDoc) -> String {
    let first = &tool.actions[0];
    let args = tool.call_args(first.action, &example_params(first.method));
    format!(
        "{}{}",
        tool_call(tool.name, args),
        p(
            "The answer is a text block with the method's result as JSON. Some tools send less by \
           default, such as a drawn view or a compact row; their description says so, and an \
           argument marked <em>MCP only</em>, or <code>fields</code>, asks for the rest. A refusal \
           comes back as a value with <code>isError</code> set to <code>true</code>."
        ),
    )
}
