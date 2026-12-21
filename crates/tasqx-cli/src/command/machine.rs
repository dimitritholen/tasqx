//! The verbs on this machine's own set-up: `theme`, `config`, `completions`
//! and `setup`.

use clap::{Args, Subcommand, ValueHint};

/// Theme tools: list built-ins or preview a theme's roles (DESIGN.md §8).
#[derive(Args)]
#[command(after_help = crate::docs::cmddoc::after_help("theme"))]
pub(crate) struct Theme {
    #[command(subcommand)]
    pub(crate) action: ThemeAction,
}

#[derive(Subcommand)]
pub(crate) enum ThemeAction {
    /// List available themes (built-ins + user files).
    List,
    /// Preview a theme's roles (default: the active theme).
    Show {
        /// Theme name to preview.
        name: Option<String>,
    },
    /// Persist a theme choice to `config.toml`.
    Set {
        /// Theme name: a built-in or a user file in the themes directory.
        name: String,
    },
}

/// Read and change tasqx settings (DESIGN.md §12-D25).
#[derive(Args)]
#[command(after_help = crate::docs::cmddoc::after_help("config"))]
pub(crate) struct Config {
    #[command(subcommand)]
    pub(crate) action: ConfigAction,
}

#[derive(Subcommand)]
pub(crate) enum ConfigAction {
    /// Show every setting with its value, source and default.
    List,
    /// Print one setting's resolved value.
    Get {
        /// Setting key, e.g. `theme.name`.
        key: String,
    },
    /// Print one setting's description, units and default (#236.2).
    ///
    /// `config get`'s stdout is deliberately the bare value alone — scripts
    /// run `$(tasqx config get daemon.idle_timeout)` — so the units a value
    /// like that one is measured in have nowhere to surface on that path.
    /// This is the other path: a question answered on demand, not a column
    /// squeezed onto every row of `config list`.
    Describe {
        /// Setting key, e.g. `daemon.idle_timeout`.
        key: String,
    },
    /// Set a setting in `config.toml`.
    Set {
        /// Setting key, e.g. `theme.name`.
        key: String,
        /// New value.
        value: String,
    },
    /// Remove a setting so it falls back to its default.
    Unset {
        /// Setting key.
        key: String,
    },
    /// Print the path of `config.toml` (it may not exist yet).
    Path,
    /// Print which store this command would actually write to.
    Store,
    /// Edit settings on an interactive screen, previewing themes live.
    Edit,
}

/// Print the line that turns on Tab completion for tasqx.
///
/// It writes one line to stdout, so `tasqx completions bash >> ~/.bashrc`
/// works.
#[derive(Args)]
#[command(after_help = crate::docs::cmddoc::after_help("completions"))]
pub(crate) struct Completions {
    /// Which shell (bash, elvish, fish, powershell, zsh). Detected from
    /// $SHELL when omitted; on Windows nothing sets $SHELL, so name it.
    // Not a `value_parser` over the five names: `pwsh` and `/usr/bin/zsh`
    // must resolve through clap's own alias set, the way `$TASQX_COMPLETE`
    // does (`complete::activation::resolve_shell`).
    #[arg(add = crate::complete::activation::shells())]
    pub(crate) shell: Option<String>,
}

/// Install the Claude Code, Codex and Gemini integrations: the MCP server and the bundled skills.
///
/// On a terminal it opens a checklist of what is installed: tick what you
/// want and press enter. Piped, or with `--list`, it prints that list. The
/// skills are compiled into this binary, and the MCP server is registered
/// through each tool's own `mcp add`. Needs no store.
#[derive(Args)]
#[command(after_help = crate::docs::cmddoc::after_help("setup"))]
pub(crate) struct Setup {
    /// Print each item and its status, then exit.
    #[arg(long)]
    pub(crate) list: bool,
    /// Install every item that is not installed, without the screen.
    #[arg(long, conflicts_with = "list")]
    pub(crate) yes: bool,
    /// With --yes, also replace a skill file that differs from the bundled one.
    #[arg(long, requires = "yes")]
    pub(crate) force: bool,
    /// Only this item (mcp, tasqx-workflow, retro, codex:mcp, gemini:tasqx-workflow, ...); repeat for more.
    #[arg(long, value_name = "NAME")]
    pub(crate) only: Vec<String>,
    /// Treat DIR as the home directory, the one holding `.claude`, `.codex` and `.gemini`.
    #[arg(long, value_name = "DIR", value_hint = ValueHint::DirPath)]
    pub(crate) home: Option<std::path::PathBuf>,
}
