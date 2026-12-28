//! The loop: draw, wait, act, read again.

use serde_json::json;
use tasqx_core::ApiError;

use super::after::{after_notes, after_pick, started_in};
use super::data::marked_data;
use super::options::{dashboard_auto_refresh, dashboard_panels, dashboard_window_days};
use crate::backend::Backend;
use crate::theme::Ctx;
use crate::tui;
use crate::tui::notes_screen::notes_on;
use crate::tui::pick_screen::pick_on;
use crate::tui::ticker::Ticker;
use crate::verbs::run_list;

/// Open the dashboard and stay in it until the user leaves.
///
/// Returns whatever should be printed into the scrollback afterwards — nothing,
/// normally, because a viewer writes nothing and there is nothing to audit.
pub(crate) fn run_dashboard(be: &mut Backend, ctx: &Ctx) -> Result<Option<String>, ApiError> {
    use tui::dashboard::App;

    let days = dashboard_window_days();
    let (data, mark) = marked_data(be, days)?;
    let mut app = App::new(data, dashboard_panels(), days, dashboard_auto_refresh());
    app.braille = crate::theme::draws_braille();
    app.time_format = ctx.time_format;

    // ONE terminal session for the whole visit (D58, #31). `p` and `N` used
    // to close it, let `pick` or the notes browser open their own, and open it
    // again afterwards: the shell's scrollback flashed between the screens,
    // through the store reads on the way back. They now run on this terminal.
    let mut picked: Option<String> = None;
    let leave = tui::with_terminal(|term| {
        dashboard_session(
            term,
            &mut tui::Crossterm,
            be,
            ctx,
            &mut app,
            mark,
            &mut picked,
        )
    })
    .map_err(|e| ApiError::internal(format!("terminal error: {e}")))??;
    match leave {
        // `l` is the one key that means "leave", so it does: the list is
        // printed into the scrollback, which is on the other side of the
        // alternate screen.
        Leave::List(scope) => run_list(
            be,
            ctx,
            crate::verbs::ListArgs {
                filter: &scope,
                ..Default::default()
            },
        )
        .map(|(_, r)| Some(r)),
        Leave::Quit => Ok(picked),
    }
}

/// The open task as a refresh finds it: read by its own UUID, or closed and
/// said when it is gone (D341).
fn read_open_again(be: &mut Backend, app: &mut tui::dashboard::App) -> Result<(), ApiError> {
    let Some((short_id, id)) = app.reading() else {
        return Ok(());
    };
    match be.call("task.get", &json!({ "ref": id })) {
        Ok(task) => app.reread(task),
        Err(e) if e.code == tasqx_core::ErrorCode::NotFound => {
            app.close_detail();
            app.say(tui::pick::gone(short_id, "opened"));
        }
        Err(e) => return Err(e),
    }
    Ok(())
}

/// Read everything on the screen again; the mark it was read at.
///
/// A read that fails mid-session ends the session rather than redrawing
/// stale numbers under a live-looking screen. The error is carried out and
/// reported on the normal terminal, because a message printed here is wiped
/// by the restore that follows it.
fn reload(be: &mut Backend, app: &mut tui::dashboard::App) -> Result<Option<String>, ApiError> {
    let (data, mark) = marked_data(be, app.window_days())?;
    app.replace(data);
    read_open_again(be, app)?;
    Ok(mark)
}

/// A tick that began at `now`: the screen read again when that is due.
fn tick(
    be: &mut Backend,
    app: &mut tui::dashboard::App,
    ticker: &mut Ticker,
    now: std::time::Instant,
) -> Result<(), ApiError> {
    if ticker.due(be, now)?.is_some() {
        ticker.read(reload(be, app)?, now);
    }
    Ok(())
}

/// Open the task `enter` asked for, read by its UUID. A row can be gone by
/// now, done in another terminal: that is said in the footer, and anything
/// else ends the session.
fn open_task(
    be: &mut Backend,
    app: &mut tui::dashboard::App,
    short_id: i64,
    id: &str,
) -> Result<(), ApiError> {
    match be.call("task.get", &json!({ "ref": id })) {
        Ok(task) => app.show_detail(task),
        Err(e) if e.code == tasqx_core::ErrorCode::NotFound => {
            app.say(tui::pick::gone(short_id, "opened"));
        }
        Err(e) => return Err(e),
    }
    Ok(())
}

/// How a dashboard session ended.
#[derive(Debug, PartialEq)]
pub(crate) enum Leave {
    Quit,
    /// `l`: print this scope's list after the alternate screen is gone.
    List(Vec<String>),
}

/// The dashboard, and every screen it opens, on one terminal until the user
/// leaves. A read that fails ends the session as the inner `Err`; a terminal
/// that fails, as the outer one.
pub(crate) fn dashboard_session<T: tui::Term>(
    term: &mut ratatui::Terminal<T>,
    input: &mut dyn tui::Input,
    be: &mut Backend,
    ctx: &Ctx,
    app: &mut tui::dashboard::App,
    mark: Option<String>,
    picked: &mut Option<String>,
) -> std::io::Result<Result<Leave, ApiError>> {
    use ratatui::crossterm::event::Event;
    use tui::dashboard::Action;

    let mut ticker = Ticker::new(mark, input.now());
    loop {
        let mut placed = Vec::new();
        let mut has_slot = false;
        // Whether the LAST draw could lay panels out at all. `render`
        // draws the "too small" sentence instead of a blank frame when
        // it cannot (#201), but the state machine is never told the
        // terminal's size — this is what lets the check below answer
        // the same question without teaching `App` about pixels.
        let mut fits = true;
        term.draw(|f| {
            tui::dashboard::render(app, &ctx.theme, &ctx.caps, f);
            match app.screen(f.area().width, f.area().height) {
                Some(s) => {
                    placed = s.panels.iter().map(|p| p.id).collect();
                    has_slot = s.has_slot();
                }
                None => fits = false,
            }
        })?;
        // The state machine is told what was drawn, as data — that is what
        // keeps Tab from stopping on a panel this size cannot show.
        app.observe(&placed, has_slot);

        // With auto-refresh on, wait at most one tick for a key and then
        // re-read; otherwise block until the user does something. Polling
        // rather than a background thread keeps this loop the only thing
        // that touches the terminal, which is the invariant that lets the
        // existing panic hook and `Restore` guard stay sufficient.
        // A tick that is due runs BEFORE another event is taken: a zero wait
        // still hands back a key already queued, so a burst of queued keys
        // would otherwise starve the read for as long as it lasts.
        let wait = app.auto_refresh().then(|| ticker.left(input.now()));
        let ev = match wait {
            Some(left) if left.is_zero() => None,
            _ => input.next(wait)?,
        };
        let Some(ev) = ev else {
            let now = input.now();
            if let Err(e) = tick(be, app, &mut ticker, now) {
                return Ok(Err(e));
            }
            ticker.ended(input.now());
            continue;
        };
        // Resize and paste just redraw; only keys are decisions.
        let Event::Key(key) = ev else {
            continue;
        };
        // #201: below the floor the frame carries only the "too
        // small" sentence, so `?` or `⏎` would open an overlay
        // nobody can see — and a `q` meant to leave would then close
        // that invisible overlay instead of the program, which is
        // indistinguishable from a hang. `q`/`esc`/`ctrl-c` are the
        // only keys this state answers to, matched here rather than
        // through `app.on_key` so a modal `App` was already holding
        // open cannot swallow the one key that gets out.
        if !fits {
            if tui::leaves(&key) {
                return Ok(Ok(Leave::Quit));
            }
            continue;
        }
        let mut started = None;
        let again = match app.on_key(key) {
            Some(Action::Quit) => return Ok(Ok(Leave::Quit)),
            Some(Action::Refresh) => true,
            Some(Action::Detail { short_id, id }) => match open_task(be, app, short_id, &id) {
                Ok(()) => false,
                Err(e) => return Ok(Err(e)),
            },
            Some(Action::List(scope)) => return Ok(Ok(Leave::List(scope))),
            Some(Action::Pick(ask)) => {
                let outcome = pick_on(term, input, be, ctx, ask)?;
                started = started_in(&outcome);
                match after_pick(outcome, picked) {
                    Ok(Some(said)) => app.say(said),
                    Ok(None) => {}
                    Err(e) => return Ok(Err(e)),
                }
                // Read again whatever happened there.
                true
            }
            Some(Action::Notes) => {
                let outcome = notes_on(term, input, be, ctx, tui::notes::Filter::default())?;
                if let Some(said) = after_notes(outcome) {
                    app.say(said);
                }
                // A promote there is a task here.
                true
            }
            None => false,
        };
        if again {
            match reload(be, app) {
                Ok(mark) => ticker.read(mark, input.now()),
                Err(e) => return Ok(Err(e)),
            }
        }
        app.show_started(started);
    }
}
