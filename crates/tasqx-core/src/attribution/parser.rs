//! Which transcript parser reads a client's files, and what each one can do.

use std::path::{Path, PathBuf};

use crate::error::ApiError;
use crate::tokens::{self, UsageSample};

/// A per-tool transcript parser. Internal enum wrapping the free functions each
/// `crate::tokens::<tool>` module exposes, so the attribution engine has one
/// uniform seam instead of a `match` at every call site.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Parser {
    /// Claude Code's `~/.claude/projects/<munged-cwd>/<session-id>.jsonl`
    /// transcripts. The file is *named* for the session, so a supplied session id
    /// can be proven against it — one of the only two variants that can reach
    /// `CONFIDENCE_HIGH` on the log-parse path.
    ClaudeCode,
    /// Codex CLI `rollout-*.jsonl` session logs under `${CODEX_HOME:-~/.codex}`.
    /// Each carries a `session_meta.id`, which both verifies a supplied session id
    /// and is the single anchor `discover_samples` has when no path was given.
    Codex,
    /// Gemini CLI's `telemetry.outfile` records. Exposes no per-session anchor, so
    /// an explicit path can never be *proven* to belong to the completing session
    /// and stays at `CONFIDENCE_MEDIUM`.
    Gemini,
    /// GitHub Copilot CLI's OTEL export (`~/.copilot/otel/*.jsonl`). No
    /// per-session anchor either, so the same MEDIUM ceiling applies.
    Copilot,
}

/// The client name half of a `client` string, with any trailing version
/// dropped — `"claude-code 2.1.263"` and `"claude-code"` both answer
/// `"claude-code"`. Only the async attribution path (log-parse and OTLP) is
/// affected: `task.done`'s self-report already stores whatever bare `tool`
/// string a caller sends, unversioned. Without this every client PATCH
/// release minted a new value in `token_usage.tool` — `"claude-code"`,
/// `"claude-code 2.1"`, `"claude-code 2.1.263"` all named the same client —
/// which made `GROUP BY tool` useless for the one question it exists to
/// answer ("how much did each client cost"), because the group never
/// stabilised across a version bump. The version is not recorded anywhere
/// else here; the finding that named this also asked for a `group_by: tool`
/// axis on `report.summary`, which is a materially larger, differently
/// shaped change (an aggregation over `token_usage` rows rather than task
/// columns) left for its own ticket.
pub(super) fn normalize_tool_name(client: &str) -> String {
    client.split_whitespace().next().unwrap_or("").to_string()
}

/// Pick the parser for a client/tool string by lowercased substring, so
/// `"claude-code"`, `"Claude Code"` and `"claude"` all resolve. Returns `None`
/// for a tool tasqx has no parser for (e.g. Cursor), which the caller turns into
/// a terminating zero-sample marker rather than an error.
pub(crate) fn parser_for(client: &str) -> Option<Parser> {
    let c = client.to_lowercase();
    if c.contains("claude") {
        Some(Parser::ClaudeCode)
    } else if c.contains("codex") {
        Some(Parser::Codex)
    } else if c.contains("gemini") {
        Some(Parser::Gemini)
    } else if c.contains("copilot") {
        Some(Parser::Copilot)
    } else {
        None
    }
}

impl Parser {
    /// Parse one transcript file into per-request usage samples.
    pub(super) fn samples_from_file(self, path: &Path) -> Result<Vec<UsageSample>, ApiError> {
        match self {
            Parser::ClaudeCode => tokens::claude_code::samples_from_file(path),
            Parser::Codex => tokens::codex::samples_from_file(path),
            Parser::Gemini => tokens::gemini::samples_from_file(path),
            Parser::Copilot => tokens::copilot::samples_from_file(path),
        }
    }

    /// Whether `session_id` provably identifies `path` — the correlation the
    /// HIGH-confidence rule requires. Best-effort per tool: Claude Code and Codex
    /// stamp a session id into the transcript (filename / `session_meta`), so a
    /// supplied id can be confirmed or refuted; Gemini and Copilot expose no
    /// per-session anchor, so an explicit path with a session id can never be
    /// *proven* correlated and stays at MEDIUM rather than claiming HIGH.
    pub(super) fn session_matches(self, path: &Path, session_id: &str) -> bool {
        match self {
            Parser::ClaudeCode => tokens::claude_code::session_matches(path, session_id),
            Parser::Codex => matches!(
                tokens::codex::session_meta(path),
                Ok(Some(meta)) if meta.id.as_deref() == Some(session_id)
            ),
            Parser::Gemini | Parser::Copilot => false,
        }
    }

    /// The directories this tool writes session transcripts into.
    pub(super) fn default_roots(self) -> Vec<PathBuf> {
        match self {
            Parser::ClaudeCode => tokens::claude_code::default_roots(),
            Parser::Codex => tokens::codex::default_roots(),
            Parser::Gemini => tokens::gemini::default_roots(),
            Parser::Copilot => tokens::copilot::default_roots(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parser_for_matches_on_lowercased_substring() {
        assert_eq!(parser_for("claude-code"), Some(Parser::ClaudeCode));
        assert_eq!(parser_for("Claude Code"), Some(Parser::ClaudeCode));
        assert_eq!(parser_for("codex-cli"), Some(Parser::Codex));
        assert_eq!(parser_for("Gemini CLI"), Some(Parser::Gemini));
        assert_eq!(parser_for("github-copilot"), Some(Parser::Copilot));
        assert_eq!(parser_for("cursor"), None);
        assert_eq!(parser_for(""), None);
    }
}
