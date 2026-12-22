//! The commands that open no store through [`crate::backend`]: the servers, the
//! guide, and the screens of static text.

use crate::backend::open_backend;
use crate::command::{
    About, Board, Cli, Command, Completions, Daemon, Docs, Hook, Manual, Mcp, McpAction, Setup,
    Theme, Watch,
};
use crate::config_cmd::run_theme;
use crate::docs::open::{run_docs, run_manual};
use crate::exit::Exit;
use crate::output::emit;
use crate::serve::{mcp_instructions, run_api, run_board, run_daemon, run_mcp, run_watch};
use crate::theme::Ctx;
use crate::{about, complete, selftest, setup, work};

/// The commands that run before the theme is read, so that a broken one cannot
/// stop them. `None` when `cli` is not one of them.
pub(super) fn unthemed(cli: &Cli) -> Option<Exit> {
    // `api`, `mcp`, and `daemon` are special: they frame their own I/O (response
    // envelopes / JSON-RPC / the socket server) and do not go through the normal
    // render path. `daemon` opens its own Engine and blocks.
    match cli.command.as_ref()? {
        Command::Api(_) => {
            let exit = Exit::self_framed("api", cli.json);
            run_api();
            Some(exit)
        }
        Command::Mcp(Mcp { action }) => Some(mcp(cli, action)),
        Command::Daemon(Daemon { db, sync_faster }) => {
            let exit = Exit::self_framed("daemon", cli.json);
            run_daemon(cli.socket.as_deref(), db.as_deref(), *sync_faster);
            Some(exit)
        }
        // D248: no store, no theme; exit 0 whatever happens.
        Command::Hook(Hook { agent }) => {
            let exit = Exit::self_framed("hook", cli.json);
            work::run_hook(agent);
            Some(exit)
        }
        // `docs` is pure static content — no store, no theme, no network. Handle it
        // before anything that could fail for reasons the reader is trying to look up.
        Command::Docs(Docs {
            out,
            no_open,
            stdout,
            screen,
        }) => Some(Exit::Out(run_docs(
            out.as_deref(),
            *no_open,
            *stdout,
            screen.as_deref(),
        ))),
        // `completions` needs no store, no theme and no network — it prints one
        // line, or edits a file the user names. Dispatched beside `docs` and ahead
        // of `build_ctx` for the same reason: a user who cannot get completion
        // working must not be stopped by a theme that fails to load.
        //
        // It reports failures LOUDLY, on stderr, with a non-zero exit — the
        // ordinary `CmdOutcome` contract, and the deliberate opposite of the
        // silence `complete::intercept` keeps on the Tab path. `complete.rs`'s
        // module doc names this verb as the exemption.
        Command::Completions(Completions { shell }) => {
            Some(Exit::Out(complete::activation::run(shell.as_deref())))
        }
        _ => None,
    }
}

fn mcp(cli: &Cli, action: &McpAction) -> Exit {
    // `instructions` is a read like any verb: it prints a result, and
    // routes through a running daemon (D332). Only `serve` is framed.
    if let McpAction::Instructions { scope } = action {
        return Exit::Out(
            open_backend(cli.socket.as_deref(), cli.no_daemon)
                .and_then(|mut be| mcp_instructions(&mut be, scope)),
        );
    }
    // Its own child serves; this process opens no store and reads no config.
    if let McpAction::Selftest { client } = action {
        return Exit::Out(selftest::run(cli.theme.as_deref(), client));
    }
    let exit = Exit::self_framed("mcp", cli.json);
    run_mcp(action);
    exit
}

/// The commands that draw with the theme and still need no store of their own.
/// `None` when `cli` is not one of them.
pub(super) fn themed(cli: &Cli, ctx: &Ctx) -> Option<Exit> {
    match cli.command.as_ref()? {
        // `theme` needs no store; handle it before opening the engine.
        Command::Theme(Theme { action }) => Some(Exit::Out(run_theme(ctx, action))),
        Command::About(About { notices }) => Some(about(cli.json, ctx, *notices)),
        // `manual` needs the themed Ctx but no store and no network; dispatch it
        // here beside `theme`, before the engine is ever opened.
        Command::Manual(Manual { topic }) => {
            let exit = Exit::self_framed("manual", cli.json);
            run_manual(ctx, topic.as_deref());
            Some(exit)
        }
        command @ Command::Setup { .. } => Some(setup(cli.json, ctx, command)),
        // `watch` is socket-only: it subscribes to a daemon and re-renders on push.
        Command::Watch(Watch { filter }) => {
            let exit = Exit::self_framed("watch", cli.json);
            run_watch(cli.socket.as_deref(), cli.no_daemon, filter, ctx);
            Some(exit)
        }
        // `board` is socket-only like `watch`: it serves a page until interrupted.
        Command::Board(Board {
            port,
            no_open,
            scope,
        }) => {
            let exit = Exit::self_framed("board", cli.json);
            let (socket, write) = (cli.socket.as_deref(), scope == "write");
            run_board(socket, cli.no_daemon, *port, *no_open, write, ctx);
            Some(exit)
        }
        _ => None,
    }
}

/// `about` needs the themed Ctx and the store PATH, but opens neither a
/// store nor a network; dispatch it beside `manual`.
fn about(json: bool, ctx: &Ctx, notices: bool) -> Exit {
    let exit = Exit::self_framed("about", json);
    if notices {
        emit(tasqx_core::embed::NOTICE);
        return exit;
    }
    let facts = about::Facts::gather();
    emit(&about::render(ctx, &facts));
    exit
}

/// `setup` installs the Claude Code integration (D159). It needs the themed
/// Ctx and no store, and it is dispatched ahead of `open_backend` for
/// `pick`'s reason in [`super::screens`]: asking what setup would install must
/// not create a database on a machine where tasqx has never run.
fn setup(json: bool, ctx: &Ctx, command: &Command) -> Exit {
    let Command::Setup(Setup {
        list,
        yes,
        force,
        only,
        home,
    }) = command
    else {
        unreachable!("routed by `themed`")
    };
    Exit::Out(setup::run(
        ctx,
        setup::Args {
            list: *list,
            yes: *yes,
            force: *force,
            only,
            home: home.as_deref(),
            json,
        },
    ))
}
