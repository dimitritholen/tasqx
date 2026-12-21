//! What the agent is started with: the start context and the argv, hooks
//! included, that each CLI takes it by.

use serde_json::{json, Value};
use tasqx_core::markdown::DetailOpts;

/// The start context: who launched the agent and on what, the task's brief
/// (the markdown of `tasqx_get_task` with `brief: true`), what "done" means or that it must be
/// asked, and the standing rulings `task.brief` ranked for the task (D246).
pub(super) fn start_context(brief: &Value, actor: &str, opts: &DetailOpts) -> String {
    let task = &brief["task"];
    let sid = task["short_id"].as_i64().unwrap_or(0);
    let mut out = format!(
        "# tasqx work: task #{sid}\n\n\
         You were launched by `tasqx work` to work on task #{sid}. It is claimed for this \
         session as `{actor}`: pass `actor: \"{actor}\"` on every tasqx tool call about it, \
         or the claim refuses the call. Its timer is running; tasqx stops it and releases \
         the claim when you exit.\n\n"
    );
    out.push_str(&tasqx_core::markdown::task_brief(brief, opts));
    if task["checks"].as_array().is_none_or(Vec::is_empty) {
        out.push_str(
            "\n## Defining done\n\nThis task has no acceptance checks. Before working on it, \
             ask the user what \"done\" means, and record each criterion with \
             tasqx_modify_task with action: \"add_check\".\n",
        );
    }
    if let Some(rulings) = brief["rulings_section"].as_str() {
        out.push_str("\n## Project memory\n\n");
        out.push_str(rulings.trim_end());
        out.push('\n');
    }
    out
}

/// The one hook command, for every event and every session (D248): Codex
/// trusts a hook by the hash of its definition, so it never varies, and the
/// event comes from the hook's stdin.
const HOOK_COMMAND: &str = "tasqx hook claude";

/// Codex's one hook command (D256), constant for the same reason: it is
/// trusted once through `/hooks` and then on every run.
pub(super) const CODEX_HOOK_COMMAND: &str = "tasqx hook codex";

/// The `-c` overrides that register [`CODEX_HOOK_COMMAND`] on the Codex
/// hook events `tasqx hook codex` handles, for this run only.
fn codex_hooks() -> Vec<std::ffi::OsString> {
    ["SessionStart", "SessionEnd"]
        .iter()
        .flat_map(|event| {
            [
                "-c".into(),
                format!(
                    "hooks.{event}=[{{hooks=[{{type=\"command\",command=\"{CODEX_HOOK_COMMAND}\"}}]}}]"
                )
                .into(),
            ]
        })
        .collect()
}

/// The `--settings` JSON that registers [`HOOK_COMMAND`] on the Claude hook
/// events `tasqx hook claude` handles. Layered on the user's own settings by
/// Claude for this session only.
fn claude_settings() -> String {
    let group = json!([{ "hooks": [{ "type": "command", "command": HOOK_COMMAND }] }]);
    json!({ "hooks": { "SessionStart": group, "SessionEnd": group } }).to_string()
}

/// How each agent CLI takes the context (D245, verified against claude 2.x
/// and codex-cli 0.164): Claude reads a file, Codex a TOML string.
pub(super) fn agent_args(
    agent: &str,
    session: &str,
    path: &std::path::Path,
    context: &str,
) -> Vec<std::ffi::OsString> {
    match agent {
        "claude" => vec![
            "--session-id".into(),
            session.into(),
            "--append-system-prompt-file".into(),
            path.into(),
            "--settings".into(),
            claude_settings().into(),
        ],
        _ => [
            "-c".into(),
            format!(
                "developer_instructions={}",
                toml_edit::Value::from(context).to_string().trim()
            )
            .into(),
        ]
        .into_iter()
        .chain(codex_hooks())
        .collect(),
    }
}

#[cfg(test)]
mod tests {
    use tasqx_core::markdown::TimeFormat;

    use super::*;

    #[test]
    fn codex_gets_the_context_as_one_toml_string_that_survives_quotes_and_newlines() {
        let ctx = "line \"one\"\nback\\slash 'q' \u{7}";
        let args = agent_args("codex", "s", std::path::Path::new("/x"), ctx);
        assert_eq!(args[0], "-c");
        let arg = args[1].to_str().unwrap();
        let value = arg.strip_prefix("developer_instructions=").unwrap();
        let doc: toml_edit::DocumentMut = format!("v = {value}").parse().unwrap();
        assert_eq!(doc["v"].as_str(), Some(ctx));
    }

    #[test]
    fn a_context_without_checks_asks_for_done_and_carries_the_briefs_rulings_section() {
        let opts = DetailOpts {
            time: TimeFormat::Iso,
            now: crate::clock::now(),
        };
        let brief = json!({
            "task": { "short_id": 7, "title": "T", "project": "a", "checks": [] },
            "rulings_section": "Standing rulings for project a.\n- mine: its gist\n",
        });
        let ctx = start_context(&brief, "work:claude:1", &opts);
        assert!(
            ctx.contains("tasqx_modify_task with action: \"add_check\""),
            "{ctx}"
        );
        assert!(ctx.contains("actor: \"work:claude:1\""), "{ctx}");
        assert!(ctx.contains("## Project memory"), "{ctx}");
        assert!(ctx.contains("- mine: its gist"), "{ctx}");

        // No rulings (`null`): no heading.
        let checked = json!({
            "task": { "short_id": 7, "title": "T", "checks": [{ "body": "it works", "state": "open" }] },
            "rulings_section": null,
        });
        let ctx = start_context(&checked, "a", &opts);
        assert!(!ctx.contains("add_check"), "{ctx}");
        assert!(ctx.contains("it works"), "{ctx}");
        assert!(!ctx.contains("Standing rulings"), "{ctx}");
    }
}
