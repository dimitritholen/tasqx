//! Engine error text that names a CLI verb or an API method, in the words an
//! MCP caller can act on.

use serde_json::Value;

use crate::engine::shell_quote;

/// Engine error phrases naming a CLI verb or JSON-API method that has no MCP
/// tool of the same name, rewritten to the tool an MCP caller can actually
/// call.
///
/// Each entry is author-written prose emitted by exactly one call site (never
/// user input echoed back), so a substring replace cannot misfire on a task
/// title or filter value that happens to contain the same words. The engine
/// message stays exactly as written for `tasqx api` and the CLI, where
/// `task.start/stop/done` and `task.get` ARE the right names to print; only
/// what an MCP session sees is rewritten, here, at the transport boundary the
/// rest of this server already narrows through (`TRANSPORT_ONLY_ARGS`,
/// `UNEXPOSED_METHODS`).
const MCP_REMEDY_REWRITES: &[(&str, &str)] = &[
    (
        "use task.start/stop/done for other transitions",
        "use tasqx_start_task / tasqx_work stop / tasqx_complete_task for other transitions",
    ),
    (
        "read it with task.get on #",
        "read it with tasqx_get_task on #",
    ),
];

/// Apply [`MCP_REMEDY_REWRITES`], then the rewrites that need the error's own
/// `data` rather than a fixed phrase: a stale `expected_rev` (#613), and
/// `require_live_project`'s refusal
/// names `tasqx init NAME`, a CLI verb with no MCP equivalent and no shell to
/// run it in. `data.name` carries the same name the message embeds, so the
/// CLI-specific clause is replaced exactly rather than guessed at from prose.
pub(super) fn mcp_surface_message(message: String, data: Option<&Value>) -> String {
    let mut out = message;
    for (from, to) in MCP_REMEDY_REWRITES {
        if out.contains(from) {
            out = out.replace(from, to);
        }
    }
    // #613: a stale `expected_rev` names the CLI's re-read and flag in the
    // core message. `data` carries the rev and the entity, so both clauses are
    // rebuilt exactly and replaced with the tool and parameter MCP has.
    if let Some(cur) = data.and_then(|d| d.get("current")).and_then(Value::as_i64) {
        let re_read = match data.map(|d| (&d["task"]["short_id"], &d["id"])) {
            Some((Value::Number(sid), _)) => Some((
                format!("re-read with `tasqx show {sid} --json`"),
                "re-read with tasqx_get_task",
            )),
            Some((_, Value::String(id))) => Some((
                format!("re-read it with `tasqx memory show {id} --json`"),
                "re-read it with tasqx_browse get_memory",
            )),
            _ => None,
        };
        let retry = format!("retry with --expected-rev {cur}");
        if let Some((cli, mcp)) = re_read {
            if out.contains(&cli) && out.contains(&retry) {
                out = out
                    .replace(&cli, mcp)
                    .replace(&retry, &format!("retry with expected_rev {cur}"));
            }
        }
    }
    if let Some(name) = data.and_then(|d| d.get("name")).and_then(Value::as_str) {
        let cli_clause = format!("(create it with `tasqx init {}`)", shell_quote(name));
        if out.contains(&cli_clause) {
            out = out.replace(
                &cli_clause,
                "(create it first with the `tasqx_project` tool with `action: \"create\"`)",
            );
        }
    }
    out
}
