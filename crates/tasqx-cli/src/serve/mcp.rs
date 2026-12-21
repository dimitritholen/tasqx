//! `tasqx mcp serve`: the store, the scope and the settings the MCP server
//! runs with.

use std::process::exit;

use tasqx_core::{McpServer, Scope};

use crate::backend::open_engine;
use crate::command::McpAction;
use crate::config_cmd::{config_detail_time_format, config_mcp_add_status};

use super::ambient_socket::note_ambient_socket_if_unused;
use super::mcp_stdio::{mcp_stdio_loop, MCP_MAX_LINE_BYTES};

/// #1122/D208: what `mcp serve` says when `$TASQX_SOCK` is set and the
/// divergent-store note above had nothing to add: the variable is ignored, and
/// why. One line, on stderr — stdout is the JSON-RPC channel.
const MCP_SOCK_IGNORED: &str = "tasqx mcp: note: $TASQX_SOCK is ignored; mcp serve works on the \
     store in-process and does not route through a daemon (DESIGN.md D73, D208)";

/// The `tasqx mcp` subcommand family (DESIGN.md §7, D7). `instructions`
/// returns through `mcp_instructions` instead, so it keeps the standard
/// `--json` result and error envelope.
pub(crate) fn run_mcp(action: &McpAction) {
    if let McpAction::Serve {
        scope,
        legacy_tools,
        tools,
    } = action
    {
        let profile = tasqx_core::mcp::Profile::parse(tools).unwrap_or_default();
        run_mcp_serve(scope_of(scope), *legacy_tools, profile);
    }
}

pub(super) fn scope_of(s: &str) -> Scope {
    if s == "read" {
        Scope::Read
    } else {
        Scope::Write
    }
}

/// Run the MCP stdio server under the operator-selected capability scope.
/// `Scope` configures this local child process; it is not an authentication
/// credential. Diagnostics go to stderr only, while stdout carries nothing but
/// newline-delimited JSON-RPC responses.
fn run_mcp_serve(scope: Scope, legacy_tools: bool, profile: tasqx_core::mcp::Profile) {
    // One line either way: the specific note when a live daemon answers from
    // another store, the generic one otherwise.
    let sock_set = std::env::var("TASQX_SOCK").is_ok_and(|s| !s.is_empty());
    if !note_ambient_socket_if_unused("mcp serve") && sock_set {
        eprintln!("{MCP_SOCK_IGNORED}");
    }
    let engine = match open_engine() {
        Ok(e) => e,
        Err(e) => {
            // #91: the typed code and its exit status, as `run_api` does, so
            // a supervisor tells a retryable busy store from an internal fault.
            eprintln!("tasqx mcp: {e}");
            exit(e.exit_code());
        }
    };
    eprintln!("tasqx mcp: serving over stdio (scope={})", scope.as_str());

    // #96/D157: the launch directory names the project whose standing
    // rulings the handshake carries; outside a checkout the client's first
    // root replaces it once the session is initialized (D314).
    let server = McpServer::new(&engine, scope)
        .with_time_format(config_detail_time_format())
        .with_add_status(&config_mcp_add_status())
        .with_workdir(std::env::current_dir().ok())
        .with_legacy_tools(legacy_tools)
        .with_profile(profile);
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    // Hold both locks for the whole session: this process writes nothing else
    // to either handle while serving, and the guard is what keeps a stray
    // `println!` from ever interleaving with a response frame on stdout.
    mcp_stdio_loop(
        &mut stdin.lock(),
        &mut stdout.lock(),
        &mut std::io::stderr(),
        MCP_MAX_LINE_BYTES,
        |msg| server.handle_message(msg),
        |code, message| server.unaddressed_error(code, message),
        || server.take_outgoing(),
    );
}
