//! The commands that take over the terminal: whether they may, asked before the
//! store is opened, and the dashboard and the two browsers themselves.

use std::process::exit;

use tasqx_core::ApiError;

use crate::backend::Backend;
use crate::command::{Cli, Command, Memory, MemoryAction, Notes, Sync, Work};
use crate::exit::Exit;
use crate::output::emit;
use crate::theme::Ctx;
use crate::tui::dashboard_screen::{
    dashboard_active, dashboard_enabled, dashboard_refusal, run_dashboard, terminal_size,
};
use crate::tui::memory_screen::{memory_screen_active, run_memory_screen};
use crate::tui::notes_screen::run_notes_screen;
use crate::tui::pick_screen::PICK_NEEDS_A_TERMINAL;
use crate::{code_str, sync, tui, work};

/// The terminal facts, read ONCE for both gates that consult them: the
/// explicit refusal (which must stay ABOVE the store-open — see the pick
/// gate's comment) and the bare-invocation screen decision further down.
/// They used to be computed twice, one recomputation per gate.
pub(super) struct Window {
    stdout_tty: bool,
    stdin_tty: bool,
    size: Option<(u16, u16)>,
}

impl Window {
    fn read(ctx: &Ctx) -> Window {
        let (stdout_tty, stdin_tty) = {
            use std::io::IsTerminal;
            (
                std::io::stdout().is_terminal(),
                std::io::stdin().is_terminal(),
            )
        };
        Window {
            stdout_tty,
            stdin_tty,
            size: terminal_size(&ctx.caps, stdout_tty, stdin_tty),
        }
    }

    fn dashboard_refusal(&self, ctx: &Ctx) -> Option<String> {
        dashboard_refusal(&ctx.caps, self.stdout_tty, self.stdin_tty, self.size)
    }
}

/// Refuse a screen this terminal cannot hold, before any store is opened.
pub(super) fn gate(cli: &Cli, ctx: &Ctx) -> Result<Window, ApiError> {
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
        return Err(ApiError::bad_request(PICK_NEEDS_A_TERMINAL));
    }
    // `work` refuses above the store-open for the same reason: a question it
    // cannot ask off a terminal creates no database (D245).
    if let Some(Command::Work(Work { r#ref, agent })) = &cli.command {
        // For its note under `--json`; `verb::run` frames the exit itself.
        let _ = Exit::self_framed("work", cli.json);
        let interactive = tui::is_interactive(&ctx.caps);
        if let Some(e) = work::refusal(r#ref.as_deref(), agent.as_deref(), interactive) {
            return Err(e);
        }
    }
    // `sync setup` without a connector asks for one, and refuses here too. So does
    // `sync join` with a mistake in its code.
    if let Some(Command::Sync(Sync { action, .. })) = &cli.command {
        sync::setup_refusal(action.as_ref())?;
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
    let window = Window::read(ctx);
    if matches!(&cli.command, Some(Command::Dashboard { .. })) && !cli.json {
        if let Some(msg) = window.dashboard_refusal(ctx) {
            return Err(ApiError::bad_request(msg));
        }
    }
    Ok(window)
}

/// Run the screen `cli` asks for, if it asks for one this terminal can hold.
/// `true` when one ran: it framed itself, and nothing is left to render.
pub(super) fn open(cli: &Cli, be: &mut Backend, ctx: &Ctx, window: &Window) -> bool {
    let ran = if wants_dashboard(cli, ctx, window) {
        run_dashboard(be, ctx).map(|render| {
            if let Some(render) = render {
                emit(&render);
            }
        })
    } else if let Some(project) = memory_browser(cli, ctx, window) {
        run_memory_screen(be, ctx, project)
    } else if let Some(filter) = notes_browser(cli, ctx, window) {
        run_notes_screen(be, ctx, filter)
    } else {
        return false;
    };
    if let Err(e) = ran {
        eprintln!("error [{}]: {}", code_str(&e), e.message);
        exit(e.exit_code());
    }
    true
}

/// A bare `tasqx` opens the dashboard when — and only when — a human is
/// watching (D58). Everything else about a bare invocation is unchanged, and
/// that is the whole promise: `tasqx | cat`, `tasqx > file`, `--json`,
/// `TERM=dumb`, `TASQX_DASHBOARD=false` and a window under 56x14 all fall
/// through to the working-set table below, byte for byte.
///
/// Note what is NOT in that list: CI. Nothing here reads a `CI` variable, so
/// a CI job is safe because it redirects rather than because it was
/// recognised — and a caller that hands its child a pty is interactive by
/// this test however unattended it is.
///
/// `Exit::SelfFramed` rather than a `CmdOutcome`, and it is not decoration:
/// `run()` prints an ordinary outcome's render on the `Exit::Out(Ok)` arm —
/// AFTER `execute` returns. A dashboard handed back as one would leave the
/// alternate screen and then write a rendered table into the scrollback of a
/// user who had just pressed `q`.
///
/// Constructed directly rather than through `Exit::self_framed`, whose job is
/// to make a command that accepts `--json` and ignores it impossible. That
/// cannot happen here: `--json` is in the condition above, so the flag never
/// reaches this path. There is also no command name to declare — this is the
/// absence of a command.
fn wants_dashboard(cli: &Cli, ctx: &Ctx, window: &Window) -> bool {
    let fits = window.size.is_some() && window.dashboard_refusal(ctx).is_none();
    let verb_screen = matches!(&cli.command, Some(Command::Dashboard { .. })) && !cli.json;
    let bare_screen = cli.command.is_none()
        && dashboard_active(
            &ctx.caps,
            cli.json,
            dashboard_enabled(),
            fits,
            window.stdout_tty,
            window.stdin_tty,
        );
    verb_screen || bare_screen
}

/// `memory list` on a terminal is the memory browser (D121), decided here
/// for the reason the dashboard is decided just above: the screen frames
/// itself, so it leaves as `SelfFramed` and never reaches `emit`.
///
/// `Some` holds the project it opens on.
fn memory_browser<'a>(cli: &'a Cli, ctx: &Ctx, window: &Window) -> Option<Option<&'a str>> {
    let Some(Command::Memory(Memory {
        action:
            MemoryAction::List {
                limit,
                offset,
                project,
                standing,
                include_unscoped,
                unscoped_only,
            },
    })) = &cli.command
    else {
        return None;
    };
    let paged = limit.is_some() || *offset > 0 || *standing || *include_unscoped || *unscoped_only;
    browser_opens(cli, ctx, paged, window).then_some(project.as_deref())
}

/// `notes` on a terminal is the notes browser (task #929), opened by the
/// memory browser's rule: `notes` has no paging flags, so nothing else
/// turns a person's question into a script's.
fn notes_browser(cli: &Cli, ctx: &Ctx, window: &Window) -> Option<tui::notes::Filter> {
    let Some(Command::Notes(Notes {
        links,
        archived,
        all,
        search,
        project,
    })) = &cli.command
    else {
        return None;
    };
    browser_opens(cli, ctx, false, window).then(|| tui::notes::Filter {
        show: match (archived, all) {
            (true, _) => tui::notes::Show::Archived,
            (_, true) => tui::notes::Show::All,
            _ => tui::notes::Show::Open,
        },
        links: *links,
        query: search.clone().unwrap_or_default(),
        project: project.clone(),
    })
}

fn browser_opens(cli: &Cli, ctx: &Ctx, paged: bool, window: &Window) -> bool {
    memory_screen_active(
        &ctx.caps,
        cli.json,
        paged,
        window.size,
        window.stdout_tty,
        window.stdin_tty,
    )
}
