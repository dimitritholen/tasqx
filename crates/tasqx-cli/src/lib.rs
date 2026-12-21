//! tasqx — the reference CLI client (DESIGN.md §5).
//!
//! Every subcommand is a thin translation to exactly one core API `method`:
//! it builds a params object, calls `tasqx_core::dispatch` in-process, then
//! renders either a human table (default) or the raw envelope `result`
//! (`--json`). Exit codes mirror the §4 error model (0 ok, 2 bad_request,
//! 4 not_found, 5 conflict). The `api` subcommand is the stdio one-shot
//! transport: one JSON envelope in on stdin, one out on stdout.
//!
//! Store location: `$TASQX_DB` if set, else the per-platform data dir via
//! `directories` (e.g. `%APPDATA%\tasqx\tasqx\data\tasks.db` on Windows — the
//! segment repeats because `ProjectDirs::from("dev", "tasqx", "tasqx")` passes
//! `tasqx` as both organization and application).

mod about;
mod argv;
mod backend;
mod chart;
mod clock;
mod columns;
mod command;
mod complete;
pub mod config;
#[cfg(test)]
mod config_child;
mod config_cmd;
mod context;
mod docs;
mod entry;
mod exit;
mod html;
mod introspect;
mod output;
mod render;
mod selftest;
mod serve;
mod setup;
mod sugar;
mod sync;
#[cfg(test)]
#[path = "../tests/common/mod.rs"]
mod test_common;
mod theme;
mod tokens;
mod tui;
mod verbs;
mod work;

/// The built-in theme names, re-exported for the README drift guard
/// (`tests/readme/readme_claims.rs`): the README claims a built-in theme count, and a count
/// nothing binds is the "Twenty-six verbs" bug waiting to happen again.
pub use theme::BUILTINS as THEME_BUILTINS;

/// The docs tooling's public modules, kept at the crate root where the
/// integration tests (`tests/help.rs`) reach them.
pub use docs::{ansi_html, cmddoc, fixtures};

use std::process::exit;

use serde_json::{json, Value};
use tasqx_core::ApiError;

use crate::backend::{open_backend, open_engine};
use crate::command::{Cli, Command, McpAction, MemoryAction, SyncAction};
use crate::config_cmd::{run_config, run_theme};
use crate::context::build_ctx;
use crate::docs::open::{run_docs, run_manual};
use crate::exit::Exit;
use crate::serve::{mcp_instructions, run_api, run_board, run_daemon, run_mcp, run_watch};
use crate::tui::dashboard_screen::{
    dashboard_active, dashboard_enabled, dashboard_refusal, run_dashboard, run_dashboard_json,
    terminal_size,
};
use crate::tui::memory_screen::{memory_screen_active, run_memory_screen};
use crate::tui::notes_screen::run_notes_screen;
use crate::tui::pick_screen::{run_pick, PICK_NEEDS_A_TERMINAL};
use crate::verbs::{
    run_add, run_adjust, run_agenda, run_annotate, run_brief, run_call, run_chart, run_check,
    run_claim, run_claimed_ref, run_dep, run_done, run_export, run_git, run_history,
    run_html_report, run_import, run_init, run_list, run_memory, run_modify, run_next, run_note,
    run_notes, run_report, run_show, run_simple_ref, run_start, run_tag, run_tokens,
    run_unannotate, run_undo, run_why, ListArgs, ModifyArgs, ReportArgs,
};

#[cfg(test)]
use config_child::{config_child_passed, in_config_child, CONFIG_CHILD, CONFIG_CHILD_ROOT};
pub use entry::run;
pub use exit::JSON_CARVE_OUTS;
pub use introspect::{
    clearable_fields, dashboard_json_panel_names, dashboard_panel_names, memory_subcommand_names,
    parse_argv, retired_dashboard_panel_names, subcommand_names,
};
use output::{emit, emit_open, exit_after_output, note_after_output};

/// The reference instant handed to the natural-language date parser — the
/// clock as [`clock::now`] answers it, so `$TASQX_NOW` pins `due:tomorrow` the
/// same way it pins what a rendered row says about it.
fn now_ts() -> jiff::Timestamp {
    clock::now()
}

/// Fields `modify --clear` may unset (DESIGN.md §12-D13).
///
/// `title` is absent on purpose and clap therefore rejects `--clear title` with
/// the list of what *is* clearable: a task with no title is not a task, and the
/// core would reject the null anyway — better to say so at parse time than to
/// round-trip a `bad_request`. `status` is absent for the same reason it is not
/// a general modify field: lifecycle moves through start/stop/done/cancel so
/// their invariants hold (D6).
const CLEARABLE: [&str; 10] = [
    "project",
    "priority",
    "due",
    "scheduled",
    "wait",
    "remind",
    "recurrence",
    "estimate",
    "tracked",
    "budget_tokens",
];

/// How far ahead `tasqx agenda` looks when `--days` is not given.
///
/// A fortnight, not a week and not a month. A week ends on a boundary a reader
/// is standing on top of — on a Friday it shows two working days — so the one
/// question the view exists to answer ("is next week already full?") is exactly
/// the one it cannot answer. A month puts thirty headings on the screen for a
/// store that plans a fortnight out, and the rows worth acting on scroll off the
/// top. Fourteen days always contains a whole next week from any day of the
/// current one.
///
/// It is a default and not a rule: `--days` moves it, and anything the horizon
/// cut is COUNTED and reported with the exact `--days` that would reach it, so
/// the number here can be wrong for a given store without anything being hidden.
const AGENDA_DEFAULT_DAYS: usize = 14;

/// The widest window `--days` accepts, and therefore the furthest `agenda` can
/// reach at all.
///
/// It lives at the crate root because it has two readers in two layers that
/// `command_declarations_do_not_execute_or_render` forbids from importing each
/// other: `command::window_parser` refuses a larger value at parse time, and
/// `render::Agenda::omissions` has to know when the `--days` it is about to
/// RECOMMEND is one the parser would refuse. When those were separate literals
/// they were free to disagree, and the footer duly recommended
/// ``tasqx agenda --days 12204`` for a task due in 2060 — a command that exits 2
/// with `12204 is not in 1..=3650`, leaving that row unreachable in the view and
/// D53 rule 2's "widening the window is a paste rather than a guess" false. One
/// copy, read by both, is the fix; `command::tests` pins the parser boundary and
/// the `--days` help prose to it, and `render::tests` pins the footer to it.
///
/// A decade is already past every horizon anyone plans against, and the value is
/// bounded at all because `render::agenda_select` adds the window to today with
/// `jiff`'s `ToSpan::days`, which PANICS outside ±7,304,484 — an unbounded flag
/// is an abort whose message names neither tasqx nor the flag.
const AGENDA_MAX_DAYS: usize = 3650;

/// What `--version` prints: the crate version plus the commit it was built from.
///
/// The commit is the load-bearing half. `CARGO_PKG_VERSION` is identical across
/// every build between releases, so it cannot distinguish a freshly installed
/// binary from a stale one; `TASQX_BUILD_ID` (see `build.rs`) can. `concat!`
/// rather than `format!` because clap wants a `&'static str` and this is fully
/// known at compile time.
const VERSION: &str = concat!(env!("CARGO_PKG_VERSION"), " (", env!("TASQX_BUILD_ID"), ")");

/// Run the parsed command, yielding whatever the terminal in [`run`] should do
/// with it. Every `return` in here owes an [`Exit`].
fn execute(cli: Cli) -> Exit {
    // `--socket` names a daemon to route through, and these verbs open the
    // store without ever consulting it: `api` and `mcp serve` host their own
    // transport over an in-process engine (D73), and charts and the HTML
    // report render from a direct local read. Accepting the flag while
    // writing — or reading — somewhere else is the wrong-store trap with the
    // operator's own routing request in hand, so it is refused with the
    // reason rather than ignored. `$TASQX_SOCK` is deliberately NOT refused
    // on these verbs: an exported variable is ambient, not a per-command
    // request, and refusing it would break every `mcp serve` an MCP host
    // launches into an environment that happens to export it.
    if cli.socket.is_some() {
        let inert = match &cli.command {
            Some(Command::Api) => Some(
                "`api` answers one envelope from stdin against an in-process \
                 engine; it is not a socket client",
            ),
            Some(Command::Mcp {
                action: McpAction::Serve { .. },
            }) => Some(
                "`mcp serve` hosts MCP over stdio against an in-process \
                 engine; it is not a socket client",
            ),
            Some(Command::Mcp {
                action: McpAction::Selftest { .. },
            }) => Some(
                "`mcp selftest` starts servers of its own on temporary stores, \
                 never through a daemon",
            ),
            Some(Command::Chart { .. }) | Some(Command::Report { html: true, .. }) => Some(
                "charts and the HTML report render from a direct local read \
                 of the store, never through a daemon",
            ),
            _ => None,
        };
        if let Some(why) = inert {
            return Exit::Out(Err(ApiError::bad_request(format!(
                "--socket is not honoured here: {why} (DESIGN.md D73). Drop \
                 the flag to work on the local store; the plain CLI verbs are \
                 the ones that route through a daemon."
            ))));
        }
    }

    // `api`, `mcp`, and `daemon` are special: they frame their own I/O (response
    // envelopes / JSON-RPC / the socket server) and do not go through the normal
    // render path. `daemon` opens its own Engine and blocks.
    match &cli.command {
        Some(Command::Api) => {
            let exit = Exit::self_framed("api", cli.json);
            run_api();
            return exit;
        }
        Some(Command::Mcp { action }) => {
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
            return exit;
        }
        Some(Command::Daemon { db }) => {
            let exit = Exit::self_framed("daemon", cli.json);
            run_daemon(cli.socket.as_deref(), db.as_deref());
            return exit;
        }
        // D248: no store, no theme; exit 0 whatever happens.
        Some(Command::Hook { agent }) => {
            let exit = Exit::self_framed("hook", cli.json);
            work::run_hook(agent);
            return exit;
        }
        _ => {}
    }

    // `docs` is pure static content — no store, no theme, no network. Handle it
    // before anything that could fail for reasons the reader is trying to look up.
    if let Some(Command::Docs {
        out,
        no_open,
        stdout,
        screen,
    }) = &cli.command
    {
        return Exit::Out(run_docs(
            out.as_deref(),
            *no_open,
            *stdout,
            screen.as_deref(),
        ));
    }

    // `completions` needs no store, no theme and no network — it prints one
    // line, or edits a file the user names. Dispatched beside `docs` and ahead
    // of `build_ctx` for the same reason: a user who cannot get completion
    // working must not be stopped by a theme that fails to load.
    //
    // It reports failures LOUDLY, on stderr, with a non-zero exit — the
    // ordinary `CmdOutcome` contract, and the deliberate opposite of the
    // silence `complete::intercept` keeps on the Tab path. `complete.rs`'s
    // module doc names this verb as the exemption.
    if let Some(Command::Completions { shell }) = &cli.command {
        return Exit::Out(complete::activation::run(shell.as_deref()));
    }

    // Build the render context: resolve the active theme (flag > env > config >
    // default) and detect the terminal's real capability (DESIGN.md §8).
    let ctx = build_ctx(cli.theme.as_deref());
    // Captured before `cli.command` is matched by value below; `config`
    // needs it to report the flag layer it would otherwise be blind to.
    let theme_flag = cli.theme.clone();

    // `theme` needs no store; handle it before opening the engine.
    if let Some(Command::Theme { action }) = &cli.command {
        return Exit::Out(run_theme(&ctx, action));
    }

    // `about` needs the themed Ctx and the store PATH, but opens neither a
    // store nor a network; dispatch it beside `manual`.
    if let Some(Command::About { notices }) = &cli.command {
        let exit = Exit::self_framed("about", cli.json);
        if *notices {
            emit(tasqx_core::embed::NOTICE);
            return exit;
        }
        let facts = about::Facts::gather();
        emit(&about::render(&ctx, &facts));
        return exit;
    }

    // `manual` needs the themed Ctx but no store and no network; dispatch it
    // here beside `theme`, before the engine is ever opened.
    if let Some(Command::Manual { topic }) = &cli.command {
        let exit = Exit::self_framed("manual", cli.json);
        run_manual(&ctx, topic.as_deref());
        return exit;
    }

    // `setup` installs the Claude Code integration (D159). It needs the themed
    // Ctx and no store, and it is dispatched ahead of `open_backend` for
    // `pick`'s reason below: asking what setup would install must not create a
    // database on a machine where tasqx has never run.
    if let Some(Command::Setup {
        list,
        yes,
        force,
        only,
        home,
    }) = &cli.command
    {
        return Exit::Out(setup::run(
            &ctx,
            setup::Args {
                list: *list,
                yes: *yes,
                force: *force,
                only,
                home: home.as_deref(),
                json: cli.json,
            },
        ));
    }

    // `watch` is socket-only: it subscribes to a daemon and re-renders on push.
    if let Some(Command::Watch { filter }) = &cli.command {
        let exit = Exit::self_framed("watch", cli.json);
        run_watch(cli.socket.as_deref(), cli.no_daemon, filter, &ctx);
        return exit;
    }

    // `board` is socket-only like `watch`: it serves a page until interrupted.
    if let Some(Command::Board {
        port,
        no_open,
        scope,
    }) = &cli.command
    {
        let exit = Exit::self_framed("board", cli.json);
        run_board(
            cli.socket.as_deref(),
            cli.no_daemon,
            *port,
            *no_open,
            scope == "write",
            &ctx,
        );
        return exit;
    }

    // `pick`'s TTY gate, HERE and not inside `run_pick`, because the ordering is
    // the property: `open_backend` a few lines down opens the store — and, if
    // there is none, CREATES and migrates one — for every command that reaches
    // it. A refused `pick` did exactly that: `TASQX_DB=<empty dir>/tasks.db
    // tasqx pick | cat` exited 2 with the refusal AND left a 208 KB SQLite file
    // behind, while three places (D55, this function's own comment, and
    // `help.rs`) asserted the piped path touches no database.
    //
    // The reason to gate before the store rather than to correct the prose: the
    // refusal is STRUCTURAL. `tasqx pick project:typo` in a pipe cannot run
    // whatever the filter says, so failing on the filter — or on a store that
    // cannot be opened at all — reports a problem the caller does not have and
    // hides the one they do. Gating first also keeps the refusal free for a
    // script on a machine where tasqx has never been run.
    if matches!(&cli.command, Some(Command::Pick { .. })) && !tui::is_interactive(&ctx.caps) {
        return Exit::Out(Err(ApiError::bad_request(PICK_NEEDS_A_TERMINAL)));
    }
    // `work` refuses above the store-open for the same reason: a question it
    // cannot ask off a terminal creates no database (D245).
    let mut work_exit = None;
    if let Some(Command::Work { r#ref, agent }) = &cli.command {
        work_exit = Some(Exit::self_framed("work", cli.json));
        let interactive = tui::is_interactive(&ctx.caps);
        if let Some(e) = work::refusal(r#ref.as_deref(), agent.as_deref(), interactive) {
            return Exit::Out(Err(e));
        }
    }

    // The explicit `tasqx dashboard`, gated in the same place and for the same
    // reason — and with a second refusal `pick` has no equivalent of: a real
    // terminal can still be too small to draw on.
    //
    // `--json` is excluded from the gate, not from the verb. That path opens no
    // screen, so neither a pipe nor a 40x10 window is an obstacle, and refusing
    // it would make D58's "carries a real `--json` result document" false in
    // every context a script runs in. It does make `dashboard` the first verb
    // where `--json` decides whether the tty gate applies — `tasqx --json pick`
    // still refuses — which is why it is ruled on in §12 rather than left to be
    // discovered.
    // The terminal facts, read ONCE for both gates that consult them: this
    // explicit refusal (which must stay ABOVE the store-open — see the pick
    // gate's comment) and the bare-invocation screen decision further down.
    // They used to be computed twice, one recomputation per gate.
    let (stdout_tty, stdin_tty) = {
        use std::io::IsTerminal;
        (
            std::io::stdout().is_terminal(),
            std::io::stdin().is_terminal(),
        )
    };
    let term_size = terminal_size(&ctx.caps, stdout_tty, stdin_tty);
    if matches!(&cli.command, Some(Command::Dashboard { .. })) && !cli.json {
        if let Some(msg) = dashboard_refusal(&ctx.caps, stdout_tty, stdin_tty, term_size) {
            return Exit::Out(Err(ApiError::bad_request(msg)));
        }
    }

    // Charts and the HTML report are pure local reads; they render straight from
    // a direct Engine (safe under WAL even if a daemon is also running).
    if matches!(
        &cli.command,
        Some(Command::Chart { .. }) | Some(Command::Report { html: true, .. })
    ) {
        let engine = match open_engine() {
            Ok(e) => e,
            Err(e) => {
                eprintln!("error: {}", e.message);
                exit(e.exit_code());
            }
        };
        return Exit::Out(match cli.command {
            Some(Command::Chart { kind }) => run_chart(&engine, &ctx, kind),
            // `args` carries the optional group_by AND the filter DSL. It used
            // to be dropped here with `..`, which is the whole of F1a: clap
            // parsed the filter, `report_params` knew how to read it, and this
            // one match arm never asked.
            // D212: the window, `--all` and `--with-notes` reach the page;
            // `--outcomes` is a section it always carries and `--metrics` is
            // refused by clap, so neither is read here.
            Some(Command::Report {
                html: true,
                args,
                out,
                all,
                since,
                until,
                with_notes,
                ..
            }) => run_html_report(
                &engine,
                &ctx,
                args,
                (since, until),
                html::Options { with_notes, all },
                out,
            ),
            _ => unreachable!(),
        });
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

    // A bare `tasqx` opens the dashboard when — and only when — a human is
    // watching (D58). Everything else about a bare invocation is unchanged, and
    // that is the whole promise: `tasqx | cat`, `tasqx > file`, `--json`,
    // `TERM=dumb`, `TASQX_DASHBOARD=false` and a window under 56x14 all fall
    // through to the working-set table below, byte for byte.
    //
    // Note what is NOT in that list: CI. Nothing here reads a `CI` variable, so
    // a CI job is safe because it redirects rather than because it was
    // recognised — and a caller that hands its child a pty is interactive by
    // this test however unattended it is.
    //
    // `Exit::SelfFramed` rather than a `CmdOutcome`, and it is not decoration:
    // `run()` prints an ordinary outcome's render on the `Exit::Out(Ok)` arm —
    // AFTER `execute` returns. A dashboard handed back as one would leave the
    // alternate screen and then write a rendered table into the scrollback of a
    // user who had just pressed `q`.
    //
    // Constructed directly rather than through `Exit::self_framed`, whose job is
    // to make a command that accepts `--json` and ignores it impossible. That
    // cannot happen here: `--json` is in the condition above, so the flag never
    // reaches this path. There is also no command name to declare — this is the
    // absence of a command.
    let fits = term_size.is_some_and(|(w, h)| {
        dashboard_refusal(&ctx.caps, stdout_tty, stdin_tty, Some((w, h))).is_none()
    });
    let verb_screen = matches!(&cli.command, Some(Command::Dashboard { .. })) && !cli.json;
    let bare_screen = cli.command.is_none()
        && dashboard_active(
            &ctx.caps,
            cli.json,
            dashboard_enabled(),
            fits,
            stdout_tty,
            stdin_tty,
        );
    if verb_screen || bare_screen {
        match run_dashboard(&mut backend, &ctx) {
            Ok(Some(render)) => emit(&render),
            Ok(None) => {}
            Err(e) => {
                eprintln!("error [{}]: {}", code_str(&e), e.message);
                exit(e.exit_code());
            }
        }
        return Exit::SelfFramed;
    }

    // `memory list` on a terminal is the memory browser (D121), decided here
    // for the reason the dashboard is decided just above: the screen frames
    // itself, so it leaves as `SelfFramed` and never reaches `emit`.
    if let Some(Command::Memory {
        action:
            MemoryAction::List {
                limit,
                offset,
                project,
                standing,
                include_unscoped,
                unscoped_only,
            },
    }) = &cli.command
    {
        let paged =
            limit.is_some() || *offset > 0 || *standing || *include_unscoped || *unscoped_only;
        if memory_screen_active(&ctx.caps, cli.json, paged, term_size, stdout_tty, stdin_tty) {
            if let Err(e) = run_memory_screen(&mut backend, &ctx, project.as_deref()) {
                eprintln!("error [{}]: {}", code_str(&e), e.message);
                exit(e.exit_code());
            }
            return Exit::SelfFramed;
        }
    }

    // `notes` on a terminal is the notes browser (task #929), opened by the
    // memory browser's rule: `notes` has no paging flags, so nothing else
    // turns a person's question into a script's.
    if let Some(Command::Notes {
        links,
        archived,
        all,
        search,
        project,
    }) = &cli.command
    {
        if memory_screen_active(&ctx.caps, cli.json, false, term_size, stdout_tty, stdin_tty) {
            let filter = tui::notes::Filter {
                show: match (archived, all) {
                    (true, _) => tui::notes::Show::Archived,
                    (_, true) => tui::notes::Show::All,
                    _ => tui::notes::Show::Open,
                },
                links: *links,
                query: search.clone().unwrap_or_default(),
                project: project.clone(),
            };
            if let Err(e) = run_notes_screen(&mut backend, &ctx, filter) {
                eprintln!("error [{}]: {}", code_str(&e), e.message);
                exit(e.exit_code());
            }
            return Exit::SelfFramed;
        }
    }

    Exit::Out(match cli.command {
        None => run_list(&mut backend, &ctx, ListArgs::default()),
        // Only the `--json` spelling reaches here: the screen leaves as
        // `SelfFramed` above, for the same D57-hint reason the bare invocation
        // does.
        Some(Command::Dashboard { panels }) => {
            run_dashboard_json(&mut backend, &ctx, panels.as_deref())
        }
        Some(Command::Init { name, desc }) => run_init(&mut backend, &ctx, name, desc),
        Some(Command::Add {
            title,
            project,
            priority,
            due,
            scheduled,
            wait,
            repeat,
            remind,
            estimate,
            budget_tokens,
            tags,
            triage,
            discovered_from,
        }) => run_add(
            &mut backend,
            &ctx,
            title,
            verbs::Proposal {
                triage,
                discovered_from,
            },
            sugar::AddFlags {
                project,
                priority,
                tags,
                due,
                scheduled,
                wait,
                repeat,
                remind,
                estimate,
                tracked: None,
                budget_tokens,
            },
        ),
        Some(Command::Modify {
            r#ref,
            rest,
            project,
            priority,
            due,
            scheduled,
            wait,
            repeat,
            remind,
            estimate,
            tracked,
            budget_tokens,
            tags,
            clear,
            expected_rev,
            holder,
            force_claim,
        }) => run_modify(
            &mut backend,
            &ctx,
            ModifyArgs {
                r#ref,
                rest,
                flags: sugar::AddFlags {
                    project,
                    priority,
                    tags,
                    due,
                    scheduled,
                    wait,
                    repeat,
                    remind,
                    estimate,
                    tracked,
                    budget_tokens,
                },
                clear,
                expected_rev,
                holder,
                force_claim,
            },
        ),
        Some(Command::List {
            filter,
            sort,
            limit,
            offset,
            fields,
            holder,
        }) => run_list(
            &mut backend,
            &ctx,
            ListArgs {
                filter: &filter,
                sort: &sort,
                limit,
                offset,
                fields: &fields,
                holder,
            },
        ),
        Some(Command::Agenda { filter, days }) => run_agenda(&mut backend, &ctx, &filter, days),
        Some(Command::Start {
            r#ref,
            keep,
            holder,
            correlation,
        }) => run_start(&mut backend, &ctx, r#ref, keep, holder, &correlation),
        Some(Command::Stop {
            r#ref,
            holder,
            force_claim,
        }) => run_claimed_ref(
            &mut backend,
            &ctx,
            "task.stop",
            r#ref,
            holder,
            force_claim,
            render::stopped,
        ),
        Some(Command::Claim {
            r#ref,
            lease,
            holder,
        }) => run_claim(&mut backend, &ctx, r#ref, lease, holder),
        Some(Command::Release {
            r#ref,
            holder,
            force_claim,
        }) => run_claimed_ref(
            &mut backend,
            &ctx,
            "task.release",
            r#ref,
            holder,
            force_claim,
            render::claim_released,
        ),
        Some(Command::Adjust {
            r#ref,
            delta,
            reason,
        }) => run_adjust(&mut backend, &ctx, r#ref, delta, reason),
        Some(Command::Done {
            r#ref,
            force,
            holder,
            force_claim,
            correlation,
            self_report,
        }) => run_done(
            &mut backend,
            &ctx,
            r#ref,
            (force, force_claim),
            holder,
            &correlation,
            &self_report,
        ),
        Some(Command::Show { r#ref, card, ascii }) => {
            run_show(&mut backend, &ctx, r#ref, card, ascii)
        }
        Some(Command::Brief {
            r#ref,
            memory_limit,
            card,
            ascii,
        }) => run_brief(&mut backend, &ctx, r#ref, memory_limit, card, ascii),
        Some(Command::Cancel {
            r#ref,
            holder,
            force_claim,
        }) => {
            let mut params = json!({ "ref": r#ref });
            verbs::claim_params(&mut params, holder, force_claim);
            run_simple_ref(&mut backend, &ctx, "task.cancel", params)
        }
        Some(Command::Reopen { r#ref }) => {
            run_simple_ref(&mut backend, &ctx, "task.reopen", json!({ "ref": r#ref }))
        }
        Some(Command::Triage) => verbs::run_triage_inbox(&mut backend, &ctx),
        Some(Command::Accept { r#ref }) => {
            verbs::run_triage(&mut backend, &ctx, r#ref, json!({ "action": "accept" }))
        }
        Some(Command::Decline {
            r#ref,
            reason,
            holder,
            force_claim,
        }) => {
            let mut p = json!({ "action": "decline" });
            if let Some(r) = reason {
                p["reason"] = json!(r);
            }
            verbs::claim_params(&mut p, holder, force_claim);
            verbs::run_triage(&mut backend, &ctx, r#ref, p)
        }
        Some(Command::Duplicate {
            r#ref,
            of,
            holder,
            force_claim,
        }) => {
            let mut p = json!({ "action": "duplicate", "of": of });
            verbs::claim_params(&mut p, holder, force_claim);
            verbs::run_triage(&mut backend, &ctx, r#ref, p)
        }
        Some(Command::Undo) => run_undo(&mut backend, &ctx),
        Some(Command::History { r#ref, limit }) => run_history(&mut backend, &ctx, r#ref, limit),
        Some(Command::Annotate {
            r#ref,
            edit,
            move_,
            to,
            text,
        }) => run_annotate(&mut backend, &ctx, r#ref, edit, move_.zip(to), text),
        Some(Command::Unannotate {
            r#ref,
            annotation_id,
        }) => run_unannotate(&mut backend, &ctx, r#ref, annotation_id),
        Some(Command::Tag { r#ref, tags }) => run_tag(&mut backend, &ctx, "tag.add", r#ref, &tags),
        Some(Command::Untag { r#ref, tags }) => {
            run_tag(&mut backend, &ctx, "tag.remove", r#ref, &tags)
        }
        Some(Command::Dep { r#ref, depends_on }) => {
            run_dep(&mut backend, &ctx, "dependency.add", r#ref, depends_on)
        }
        Some(Command::Undep { r#ref, depends_on }) => {
            run_dep(&mut backend, &ctx, "dependency.remove", r#ref, depends_on)
        }
        Some(Command::Use { name }) => run_call(
            &mut backend,
            &ctx,
            "project.use",
            &json!({ "name": name }),
            render::default_switched,
        ),
        Some(Command::Archive { name }) => run_call(
            &mut backend,
            &ctx,
            "project.archive",
            &json!({ "name": name }),
            render::project_archived,
        ),
        Some(Command::Unarchive { name }) => run_call(
            &mut backend,
            &ctx,
            "project.unarchive",
            &json!({ "name": name }),
            render::project_unarchived,
        ),
        Some(Command::Projects { all }) => run_call(
            &mut backend,
            &ctx,
            "project.list",
            &json!({ "include_archived": all }),
            render::project_table,
        ),
        Some(Command::Report {
            args,
            all,
            since,
            until,
            metrics,
            outcomes,
            ..
        }) => run_report(
            &mut backend,
            &ctx,
            ReportArgs {
                args,
                all,
                since,
                until,
                metrics,
                outcomes,
            },
        ),
        Some(Command::Config { action }) => {
            run_config(&mut backend, &ctx, &action, theme_flag.as_deref())
        }
        Some(Command::Check { action }) => run_check(&mut backend, &ctx, &action),
        Some(Command::Git { action }) => run_git(&mut backend, &ctx, &action),
        Some(Command::Memory { action }) => run_memory(&mut backend, &ctx, &action),
        Some(Command::Note {
            action,
            text,
            project,
        }) => run_note(&mut backend, &ctx, action, text, project),
        Some(Command::Notes {
            links,
            archived,
            all,
            search,
            project,
        }) => {
            let status = match (archived, all) {
                (true, _) => "archived",
                (_, true) => "all",
                _ => "open",
            };
            let mut params = json!({ "status": status, "links": links });
            if let Some(q) = search {
                params["query"] = json!(q);
            }
            if let Some(p) = project {
                params["project"] = json!(p);
            }
            run_notes(&mut backend, &ctx, params)
        }
        Some(Command::Tokens { action }) => run_tokens(&mut backend, &ctx, &action),
        Some(Command::Export {
            filter,
            include_unscoped,
            out,
        }) => run_export(&mut backend, &filter, include_unscoped, out),
        Some(Command::Import {
            file,
            dry_run,
            merge,
        }) => run_import(&mut backend, &ctx, file, dry_run, merge),
        Some(Command::Sync { action, status }) => match action {
            Some(SyncAction::Setup { connector, set }) => {
                sync::setup(&mut backend, &ctx, &connector, &set)
            }
            None if status => sync::status(&mut backend, &ctx),
            None => sync::run(&mut backend, &ctx),
        },
        Some(Command::Next {
            filter,
            card,
            ascii,
            holder,
        }) => run_next(&mut backend, &ctx, &filter, card, ascii, holder),
        Some(Command::Pick { filter, holder }) => run_pick(&mut backend, &ctx, &filter, holder),
        Some(Command::Work { r#ref, agent }) => {
            match work::run_work(&mut backend, &ctx, r#ref, agent) {
                Ok(_) => return work_exit.expect("the work gate framed it"),
                Err(e) => Err(e),
            }
        }
        Some(Command::Why { r#ref, card, ascii }) => {
            run_why(&mut backend, &ctx, r#ref, card, ascii)
        }
        Some(Command::Chart { .. }) => unreachable!("handled above"),
        Some(Command::Theme { .. }) => unreachable!("handled above"),
        Some(Command::Docs { .. }) => unreachable!("handled above"),
        Some(Command::Watch { .. }) => unreachable!("handled above"),
        Some(Command::Board { .. }) => unreachable!("handled above"),
        Some(Command::Api) => unreachable!("handled above"),
        Some(Command::Daemon { .. }) => unreachable!("handled above"),
        Some(Command::Mcp { .. }) => unreachable!("handled above"),
        Some(Command::Hook { .. }) => unreachable!("handled above"),
        Some(Command::About { .. }) => unreachable!("handled above"),
        Some(Command::Manual { .. }) => unreachable!("handled above"),
        Some(Command::Completions { .. }) => unreachable!("handled above"),
        Some(Command::Setup { .. }) => unreachable!("handled above"),
    })
}

/// Result of a rendered command: the raw API result (for `--json`) plus the
/// pre-rendered human string.
type CmdOutcome = Result<(Value, String), tasqx_core::ApiError>;

/// How the settings layer reads a `Home::Store` value, as a closure.
///
/// A seam, and a deliberate one: `Backend::Local` cannot fail this call, so
/// without it the error path below is unreachable from a test and the very bug
/// it exists to prevent could be reintroduced with the suite staying green.
type StoreLookup<'a> = &'a mut dyn FnMut(&str) -> Result<Option<String>, ApiError>;

/// The stable error `code` as a string (for CLI diagnostics).
fn code_str(e: &tasqx_core::ApiError) -> String {
    serde_json::to_value(e.code)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests;
