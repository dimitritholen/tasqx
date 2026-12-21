//! The subcommands on this machine's own set-up: `theme`, `config`, `sync` and
//! `mcp`.

use clap::Subcommand;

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
