//! The agent tools setup can wire tasqx into, and the argv each one takes.

use crate::agent_cli::on_path;

/// The server every tool is told to run, after its own `tasqx` command.
pub(super) const SERVE: [&str; 4] = ["mcp", "serve", "--scope", "write"];

/// Where a tool keeps its user-level MCP servers.
#[derive(Clone, Copy)]
pub enum Config {
    /// `mcpServers` in a JSON file.
    Json(&'static str),
    /// The same in a file whose comments the tool strips (Gemini 0.63.0,
    /// `packages/cli/src/config/settings.ts`).
    JsonWithComments(&'static str),
    /// `mcp_servers` in a TOML file.
    Toml(&'static str),
}

/// One agent tool setup can wire tasqx into.
///
/// Argv and paths below were checked against the real CLIs on 2026-10-08, not
/// from memory (see DESIGN.md, the D158 amendment):
/// - claude: `claude mcp add --help`; config `~/.claude.json`, skills `~/.claude/skills`.
/// - codex 0.154.0: `codex mcp add --help` reads `add [OPTIONS] <NAME> (--url <URL> | -- <COMMAND>...)`
///   and has no scope flag (user-level only); `HOME=<tmp> codex mcp add tasqx -- tasqx mcp
///   serve --scope write` wrote `[mcp_servers.tasqx]` with `command`/`args` to
///   `$HOME/.codex/config.toml`; skills in `$CODEX_HOME/skills` (`~/.codex/skills`), per
///   the skill-creator text inside the binary.
/// - gemini 0.63.0 (`npx -y @google/gemini-cli@latest mcp add --help`): `-s, --scope user|project`
///   with default `project`; `HOME=<tmp> gemini mcp add --scope user tasqx tasqx -- mcp serve
///   --scope write` wrote `mcpServers.tasqx` to `$HOME/.gemini/settings.json`. Without the
///   `--` its parser swallows `--scope write` as its own flag and adds nothing. Skills:
///   `~/.gemini/skills/<name>/SKILL.md` (its `docs/cli/skills.md`).
pub struct Tool {
    /// The prefix on `--only` names (`codex:mcp`); Claude's are bare.
    pub id: &'static str,
    pub label: &'static str,
    /// The command looked up on `PATH` and run to register.
    pub bin: &'static str,
    /// The tool's directory under the home; its skills go in `<dir>/skills`.
    pub dir: &'static str,
    pub config: Config,
    /// The variable that moves the tool's home past `HOME`, and the directory
    /// under setup's home it names when `--home` is given (D316).
    pub home_var: (&'static str, &'static str),
    pub mcp_add: &'static [&'static str],
    pub mcp_remove: &'static [&'static str],
}

pub(super) const CLAUDE: Tool = Tool {
    id: "claude",
    label: "Claude Code",
    bin: "claude",
    dir: ".claude",
    config: Config::Json(".claude.json"),
    home_var: ("CLAUDE_CONFIG_DIR", ""),
    mcp_add: &[
        "mcp", "add", "--scope", "user", "tasqx", "--", "tasqx", "mcp", "serve", "--scope", "write",
    ],
    mcp_remove: &["mcp", "remove", "--scope", "user", "tasqx"],
};

pub(super) const CODEX: Tool = Tool {
    id: "codex",
    label: "Codex",
    bin: "codex",
    dir: ".codex",
    config: Config::Toml(".codex/config.toml"),
    home_var: ("CODEX_HOME", ".codex"),
    mcp_add: &[
        "mcp", "add", "tasqx", "--", "tasqx", "mcp", "serve", "--scope", "write",
    ],
    mcp_remove: &["mcp", "remove", "tasqx"],
};

pub(super) const GEMINI: Tool = Tool {
    id: "gemini",
    label: "Gemini",
    bin: "gemini",
    dir: ".gemini",
    config: Config::JsonWithComments(".gemini/settings.json"),
    home_var: ("GEMINI_CLI_HOME", ""),
    mcp_add: &[
        "mcp", "add", "--scope", "user", "tasqx", "tasqx", "--", "mcp", "serve", "--scope", "write",
    ],
    mcp_remove: &["mcp", "remove", "--scope", "user", "tasqx"],
};

impl Tool {
    /// A tool is offered only when its binary is found on PATH (D224).
    pub(super) fn offered(&self) -> bool {
        on_path(self.bin)
    }
}
