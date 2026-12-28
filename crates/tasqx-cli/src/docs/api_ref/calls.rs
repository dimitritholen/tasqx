//! The same call over each way in: the envelope, the MCP tool, the command.

use serde_json::Value;

use super::examples::{example, example_params, response_json};
use crate::docs::json;
use crate::docs::parts::{code_link, describe, note, p};
use crate::docs::term::block;
use crate::docs::verbs::{verb_summary, VERBS};

/// The request envelope and the response it really produced.
pub(super) fn over_json(method: &str) -> String {
    let ex = example(method);
    let command = format!("echo '{}' | tasqx api", ex.request);
    let mut out = block(&command, &json::out(&response_json(ex)));
    if !ex.why.is_empty() {
        out.push_str(&note(&format!(
            "This answer is written by hand: {}",
            describe(ex.why)
        )));
    }
    out
}

/// The tool that reaches this method, or the reason none does.
pub(super) fn over_mcp(method: &str) -> String {
    let Some((tool, action)) = tool_for(method) else {
        return no_tool(method);
    };
    let args = tool.call_args(action.action, &example_params(method));
    let how = action_phrase(tool, action);
    let scope = if tool.write { "write" } else { "read" };
    let tool_link = code_link(&format!("mcp-{}", tool.name), tool.name);
    format!(
        "{}{}{}",
        p(&format!("{tool_link}{how}, with {scope} scope.")),
        tool_call(tool.name, args),
        p(
            "The tool hands back this result in a text block. Where its page says so it sends \
           less by default, and says how to ask for the rest."
        ),
    )
}

/// The `tools/call` request a client sends.
pub(in crate::docs) fn tool_call(tool: &str, args: Value) -> String {
    let request = serde_json::json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": { "name": tool, "arguments": args },
    });
    format!("<div class=\"term\">{}</div>", json::out(&request))
}

fn no_tool(method: &str) -> String {
    let why = tasqx_core::mcp::unexposed_methods()
        .iter()
        .find(|(m, _)| *m == method)
        .map(|(_, why)| *why)
        .unwrap_or_else(|| {
            panic!(
                "`{method}` has no MCP tool and no reason in mcp::unexposed_methods — one of the \
                 two tables is wrong"
            )
        });
    format!(
        "{}{}",
        p("There is no MCP tool for this method. A person can run it with <code>tasqx api</code>."),
        note(&describe(why)),
    )
}

/// The commands that reach this method, each with the summary `-h` prints.
pub(super) fn on_the_command_line(method: &str) -> String {
    let verbs = verbs_for(method);
    if verbs.is_empty() {
        return p("No command of its own: send the request above to <code>tasqx api</code>.");
    }
    let rows: String = verbs
        .iter()
        .map(|verb| {
            let (form, summary) = form_for(verb, method);
            let link = code_link(&format!("cli-{verb}"), &format!("tasqx {form}"));
            format!("<li>{link}: {}</li>", describe(summary))
        })
        .collect();
    format!("<ul>{rows}</ul>")
}

/// The tool and action that route to `method`, or `None` for a method that
/// has none (D291: one tool can carry several methods, one per action).
pub(in crate::docs) fn tool_for(
    method: &str,
) -> Option<(
    &'static tasqx_core::mcp::ToolDoc,
    &'static tasqx_core::mcp::ActionDoc,
)> {
    TOOLS
        .iter()
        .find_map(|t| t.action_for(method).map(|a| (t, a)))
}

/// Built once: `tool_docs()` allocates a `Vec`, and every parameter row of
/// every section would otherwise rebuild it.
static TOOLS: std::sync::LazyLock<Vec<tasqx_core::mcp::ToolDoc>> =
    std::sync::LazyLock::new(tasqx_core::mcp::tool_docs);

/// How a call picks `action` on `tool`: ` with action "x"`, or nothing.
pub(in crate::docs) fn action_phrase(
    tool: &tasqx_core::mcp::ToolDoc,
    action: &tasqx_core::mcp::ActionDoc,
) -> String {
    match tool.selector {
        Some(key) if !action.action.is_empty() && key == action.action => {
            format!(" with <code>{key}: true</code>")
        }
        Some(key) if !action.action.is_empty() => {
            format!(" with <code>{key}: \"{}\"</code>", action.action)
        }
        _ => String::new(),
    }
}

/// Every verb whose [`VERBS`] row names this method.
///
/// The Method column is prose-ish by design — a verb that calls three methods
/// says so — so it is read the way it is written: split on ` + `, and a part
/// spelled as a suffix list (`memory.search + get/add/remove/list/update`)
/// expands against the object of the part before it. A cell that frames its own
/// transport (`—`, `(any)`) names no method and is skipped, exactly as
/// `verb_table_only_names_real_methods` skips it.
pub(in crate::docs) fn verbs_for(method: &str) -> Vec<&'static str> {
    VERBS
        .iter()
        .filter(|(_, _, cell)| names_method(cell, method))
        .map(|(verb, ..)| *verb)
        .collect()
}

/// How `verb` is written to reach `method`, and what it does then. A flag can
/// make a verb that writes one that only reads, and a reader who is sent to the
/// bare verb would run the write.
pub(in crate::docs) fn form_for(verb: &'static str, method: &str) -> (&'static str, &'static str) {
    match (verb, method) {
        ("undo", "event.steps") => (
            "undo --list",
            "Show the last changes and which one `undo` takes back. It only reads.",
        ),
        _ => (verb, verb_summary(verb)),
    }
}

fn names_method(cell: &str, method: &str) -> bool {
    if cell.starts_with(['—', '(']) {
        return false;
    }
    let mut object = "";
    cell.split(" + ").any(|part| {
        if let Some((head, _)) = part.split_once('.') {
            object = head;
            return part == method;
        }
        part.contains('/')
            && part
                .split('/')
                .any(|suffix| format!("{object}.{suffix}") == method)
    })
}
