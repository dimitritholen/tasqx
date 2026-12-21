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
pub(crate) enum SyncAction {
    /// Choose the remote: ask the connector what it needs, hand it your
    /// answers, and record it beside this store once it accepts them.
    ///
    /// Also sets the sync passphrase every snapshot is encrypted with before
    /// the connector sees it (D202): asked twice at a prompt that does not
    /// echo, or read from `TASQX_SYNC_PASSPHRASE`, never from `--set`. Every
    /// machine syncing with the remote needs the same one; it is kept in
    /// `<store>.sync.key` beside the store, readable by you alone.
    Setup {
        /// The connector's name: `dir` runs `tasqx-remote-dir` from PATH.
        connector: String,
        /// Answer one of the connector's questions without being asked
        /// (`--set path=/mnt/share/tasqx`); repeat for more. Required for
        /// every question when stdin is not a terminal. A secret is refused
        /// here, since argv lands in shell history and `ps`: answer it at the
        /// prompt, which does not echo, or in `TASQX_SYNC_<KEY>` (the key
        /// upper-cased, e.g. `TASQX_SYNC_SECRET_ACCESS_KEY`).
        #[arg(long = "set", value_name = "KEY=VALUE")]
        set: Vec<String>,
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

#[derive(Subcommand)]
pub(crate) enum McpAction {
    /// Run the MCP stdio server: newline-delimited JSON-RPC 2.0 on stdin/stdout.
    #[command(
        after_help = "NOTE  --socket and --theme are listed above because they are \
        global flags, but neither is honoured here: `mcp serve` hosts MCP over stdio against \
        an in-process engine, so --socket is refused (DESIGN.md D73) and --theme is never \
        read (this server never renders).\n"
    )]
    Serve {
        /// Operator-selected capability scope for this stdio process.
        #[arg(long, default_value = "read", value_parser = ["read", "write"])]
        scope: String,
        /// Also list the one-verb tools of earlier releases (D291). They answer
        /// either way; listed, each description names its replacement.
        #[arg(long)]
        legacy_tools: bool,
        /// Which tools `tools/list` names: `full`, or `core`, the ten a work
        /// session uses. Every tool stays callable under either (D291).
        #[arg(long, default_value = "full", value_parser = ["full", "core"])]
        tools: String,
    },
    /// Print the `instructions` string `mcp serve` would send on `initialize` from
    /// this directory, then one counts line (D253). Refreshes no docs and changes no data:
    /// under --scope write the freshness sweep is a dry run (opening the store
    /// migrates it, like any tasqx command), so docs are shown as stored, before
    /// that pending refresh.
    Instructions {
        /// The scope to render for, as `mcp serve` takes it.
        #[arg(long, default_value = "read", value_parser = ["read", "write"])]
        scope: String,
    },
    /// Smoke-test, offline, this server against what is known of each AI client
    /// (D331): the schema keywords it rejects or changes, the size of the tool list,
    /// whether `instructions` are expected to reach the model, and one task taken
    /// from add to complete over stdio. The values of schema keywords are not
    /// validated. Works on a temporary store: yours, your config and your daemon are
    /// not read. Exits 1 when a client fails; `unknown` means no source says, and is
    /// not a failure.
    Selftest {
        /// Only this client; repeat for more. Every client when left out.
        #[arg(long, value_parser = crate::selftest::IDS)]
        client: Vec<String>,
    },
}
