//! The verbs that serve the store, or need a server: `api`, `daemon`, `watch`,
//! `board` and `mcp`.

use clap::{Args, Subcommand, ValueHint};

/// stdio one-shot: read ONE JSON request envelope on stdin, write ONE response.
#[derive(Args)]
#[command(after_help = crate::docs::cmddoc::after_help("api"))]
pub(crate) struct Api;

/// Run the long-lived daemon: bind a local socket / named pipe and serve the
/// JSON API to many concurrent clients, pushing live change notifications.
/// Ctrl-C stops it cleanly.
#[derive(Args)]
#[command(after_help = crate::docs::cmddoc::after_help("daemon"))]
pub(crate) struct Daemon {
    /// Store path for the daemon's single Engine (default: $TASQX_DB or the
    /// platform data dir). The socket address comes from the global
    /// `--socket` / $TASQX_SOCK / the platform default.
    #[arg(long, value_name = "PATH", value_hint = ValueHint::FilePath)]
    pub(crate) db: Option<String>,
    /// Make every wait of automatic sync this many times shorter, for tests.
    #[arg(long, hide = true, value_name = "TIMES", default_value_t = 1)]
    pub(crate) sync_faster: u32,
}

/// Live view: connect to a daemon, subscribe, and re-render the working set
/// on every `task.changed` push. Needs a running daemon.
#[derive(Args)]
#[command(after_help = crate::docs::cmddoc::after_help("watch"))]
pub(crate) struct Watch {
    /// Filter DSL (default: the working set).
    // Hyphen-tolerant via the `argv` pre-pass so `-tag` is typable; see
    // `List::filter`.
    #[arg(add = crate::complete::candidates::filter_words())]
    pub(crate) filter: Vec<String>,
}

/// Open a live kanban of your tasks in the browser; drag a card to change it.
///
/// Serves one self-contained page on 127.0.0.1 behind a secret token, and
/// updates it from the daemon's pushes. Needs a running daemon. A drag
/// starts, stops, completes, reopens or cancels a task, or sets its
/// priority; `--scope read` serves the same board with every write refused.
#[derive(Args)]
#[command(after_help = crate::docs::cmddoc::after_help("board"))]
pub(crate) struct Board {
    /// Port to bind on 127.0.0.1 (default: `board.port`, else a free one).
    #[arg(long, value_name = "PORT", value_parser = clap::value_parser!(u16).range(1..))]
    pub(crate) port: Option<u16>,
    /// Print the URL but do not launch a browser.
    #[arg(long)]
    pub(crate) no_open: bool,
    /// `write` lets a drag change tasks; `read` refuses every write
    /// server-side (a wall screen or a standup display).
    #[arg(long, default_value = "write", value_parser = ["read", "write"])]
    pub(crate) scope: String,
}

/// Bundled MCP server.
#[derive(Args)]
#[command(after_help = crate::docs::cmddoc::after_help("mcp"))]
pub(crate) struct Mcp {
    #[command(subcommand)]
    pub(crate) action: McpAction,
}

#[derive(Subcommand)]
pub(crate) enum McpAction {
    /// Run the MCP stdio server: newline-delimited JSON-RPC 2.0 on stdin/stdout.
    #[command(
        after_help = "NOTE  --socket and --theme are listed above because they are \
        global flags, but neither is honoured here: `mcp serve` hosts MCP over stdio against \
        an in-process engine, so --socket is refused and --theme is never \
        read (this server never renders).\n"
    )]
    Serve {
        /// Operator-selected capability scope for this stdio process.
        #[arg(long, default_value = "read", value_parser = ["read", "write"])]
        scope: String,
        /// Also list the one-verb tools of earlier releases. They answer
        /// either way; listed, each description names its replacement.
        #[arg(long)]
        legacy_tools: bool,
        /// Which tools `tools/list` names: `full`, or `core`, the ten a work
        /// session uses. Every tool stays callable under either.
        #[arg(long, default_value = "full", value_parser = ["full", "core"])]
        tools: String,
    },
    /// Print the `instructions` string `mcp serve` would send on `initialize` from
    /// this directory, then one counts line. Refreshes no docs and changes no data:
    /// under --scope write the freshness sweep is a dry run (opening the store
    /// migrates it, like any tasqx command), so docs are shown as stored, before
    /// that pending refresh.
    Instructions {
        /// The scope to render for, as `mcp serve` takes it.
        #[arg(long, default_value = "read", value_parser = ["read", "write"])]
        scope: String,
    },
    /// Smoke-test, offline, this server against what is known of each AI client:
    /// the schema keywords it rejects or changes, the size of the tool list,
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
