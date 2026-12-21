//! From a parsed command line to its result: the stages a command passes, in
//! the order that keeps a refusal from ever creating a store.

mod capture;
mod lifecycle;
mod local_read;
mod read;
mod records;
mod screens;
mod store;
mod storeless;
mod verb;

use std::process::exit;

use tasqx_core::ApiError;

use crate::backend::open_backend;
use crate::code_str;
use crate::command::{Cli, Command, Mcp, McpAction, Report};
use crate::context::build_ctx;
use crate::exit::Exit;

/// Run the parsed command, yielding whatever the terminal in `run` should do
/// with it. Every `return` in here owes an [`Exit`].
pub(crate) fn execute(cli: Cli) -> Exit {
    if let Some(e) = inert_socket(&cli) {
        return Exit::Out(Err(e));
    }
    if let Some(exit) = storeless::unthemed(&cli) {
        return exit;
    }

    // Build the render context: resolve the active theme (flag > env > config >
    // default) and detect the terminal's real capability (DESIGN.md §8).
    let ctx = build_ctx(cli.theme.as_deref());
    if let Some(exit) = storeless::themed(&cli, &ctx) {
        return exit;
    }

    let window = match screens::gate(&cli, &ctx) {
        Ok(window) => window,
        Err(e) => return Exit::Out(Err(e)),
    };
    if local_read::takes(&cli) {
        return Exit::Out(local_read::run(cli.command, &ctx));
    }

    // Everything else routes through a reachable daemon (single writer), else
    // falls back to the in-process Engine exactly as before.
    let mut backend = match open_backend(cli.socket.as_deref(), cli.no_daemon) {
        Ok(b) => b,
        Err(err) => {
            // #229 item 8: a bare `error:` prefix is otherwise reserved for
            // clap's own usage errors, and exit 1 appeared nowhere in
            // DESIGN.md's documented `0/2/4/5/...` contract — a wrapper
            // branching on the exit code could not tell "the store is
            // unreachable" from a clap parse failure by either the code or
            // the message shape. An unopenable store is `internal` (exit 1);
            // D204's `$TASQX_DB`-versus-socket refusal is `bad_request`.
            eprintln!("error [{}]: {}", code_str(&err), err.message);
            exit(err.exit_code());
        }
    };

    // D74's "$TASQX_DB is not in effect" note is gone with D204: a routed
    // command now only ever reaches a daemon whose store IS `$TASQX_DB`'s
    // file (or `$TASQX_DB` is unset), so there is nothing inert to announce.

    if screens::open(&cli, &mut backend, &ctx, &window) {
        return Exit::SelfFramed;
    }
    verb::run(cli, &mut backend, &ctx)
}

/// `--socket` names a daemon to route through, and these verbs open the
/// store without ever consulting it: `api` and `mcp serve` host their own
/// transport over an in-process engine (D73), and charts and the HTML
/// report render from a direct local read. Accepting the flag while
/// writing — or reading — somewhere else is the wrong-store trap with the
/// operator's own routing request in hand, so it is refused with the
/// reason rather than ignored. `$TASQX_SOCK` is deliberately NOT refused
/// on these verbs: an exported variable is ambient, not a per-command
/// request, and refusing it would break every `mcp serve` an MCP host
/// launches into an environment that happens to export it.
fn inert_socket(cli: &Cli) -> Option<ApiError> {
    cli.socket.as_ref()?;
    let why = match &cli.command {
        Some(Command::Api(_)) => {
            "`api` answers one envelope from stdin against an in-process \
             engine; it is not a socket client"
        }
        Some(Command::Mcp(Mcp {
            action: McpAction::Serve { .. },
        })) => {
            "`mcp serve` hosts MCP over stdio against an in-process \
             engine; it is not a socket client"
        }
        Some(Command::Mcp(Mcp {
            action: McpAction::Selftest { .. },
        })) => {
            "`mcp selftest` starts servers of its own on temporary stores, \
             never through a daemon"
        }
        Some(Command::Chart { .. }) | Some(Command::Report(Report { html: true, .. })) => {
            "charts and the HTML report render from a direct local read \
             of the store, never through a daemon"
        }
        _ => return None,
    };
    Some(ApiError::bad_request(format!(
        "--socket is not honoured here: {why} (DESIGN.md D73). Drop \
         the flag to work on the local store; the plain CLI verbs are \
         the ones that route through a daemon."
    )))
}
