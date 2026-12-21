//! The dashboard driver (D58): the terminal-fitness questions, the settings
//! that shape the screen, the four-payload data fetch, the auto-refresh loop
//! and the `--json` document. The pure model and the panels live under
//! `tui::dashboard`; the bare-invocation decision stays in `execute`, where
//! it must order against the store-open.

use serde_json::{json, Value};
use tasqx_core::{dispatch, ApiError, Engine};

use crate::backend::Backend;
use crate::theme::{Caps, Ctx};
use crate::tui::notes_screen::notes_on;
use crate::tui::pick_screen::pick_on;
use crate::verbs::run_list;
use crate::{chart, config, tui, CmdOutcome};

pub(crate) const DASHBOARD_NEEDS_A_TERMINAL: &str =
    "`tasqx dashboard` needs an interactive terminal on stdin and stdout \
     (one of them is piped, redirected, or TERM=dumb). `tasqx --json dashboard` \
     gives the same panels as data, and `tasqx list` prints the working set.";

/// Why this terminal cannot show the dashboard, or `None` when it can.
///
/// The policy, with the two facts it depends on injected — the split
/// `is_interactive_with` exists for, and for the same reason: under cargo the
/// process has a piped stdout, so a predicate that asked the process directly
/// would be untestable at exactly the point it can go wrong.
///
/// `size` is `None` when it could not be measured, which is a refusal rather
/// than a default: entering the alternate screen on a guess is how you paint a
/// half-drawn frame onto a window nobody can read.
pub(crate) fn dashboard_refusal(
    caps: &Caps,
    stdout_tty: bool,
    stdin_tty: bool,
    size: Option<(u16, u16)>,
) -> Option<String> {
    use tui::dashboard::model::{MIN_HEIGHT, MIN_WIDTH};
    if !tui::is_interactive_with(caps, stdout_tty, stdin_tty) {
        return Some(DASHBOARD_NEEDS_A_TERMINAL.to_string());
    }
    match size {
        Some((w, h)) if w >= MIN_WIDTH && h >= MIN_HEIGHT => None,
        Some((w, h)) => Some(format!(
            "this terminal is {w}x{h}; `tasqx dashboard` needs at least \
             {MIN_WIDTH}x{MIN_HEIGHT}. Resize the window, or run `tasqx list`."
        )),
        None => Some(
            "`tasqx dashboard` could not measure this terminal, so it will not enter \
             the alternate screen. Run `tasqx list` instead."
                .to_string(),
        ),
    }
}

/// The terminal's size, asked only once there is a terminal to ask about.
///
/// `crossterm::terminal::size()` consults `/dev/tty` and can fall back to
/// spawning `tput`, so in a pipe it answers about a window the bytes are not
/// going to. Asking it there would be worse than not asking.
pub(crate) fn terminal_size(caps: &Caps, stdout_tty: bool, stdin_tty: bool) -> Option<(u16, u16)> {
    if tui::is_interactive_with(caps, stdout_tty, stdin_tty) {
        ratatui::crossterm::terminal::size().ok()
    } else {
        None
    }
}

/// Whether a bare `tasqx` opens the dashboard rather than printing the table.
///
/// Four signals: a human is at the keyboard, no machine is reading the output,
/// the user has not switched it off, and the window is big enough to draw on.
/// Pure, and separate from everything that touches a terminal or a store, so
/// the condition is testable without either.
///
/// `fits` is the one that was missing when the screen first shipped, and its
/// absence was a real bug rather than a rough edge: bare `tasqx` in a 40x10
/// window entered the alternate screen, painted NOTHING — `layout` returns
/// `None` below 56x14 and `render` returns early — blocked until `q`, and
/// created a 208 KB store on the way in. That is D55's refused-screen-leaves-a-
/// store failure, rebuilt one screen over. Below the minimum a bare invocation
/// falls through to `run_list`: whoever typed nothing did not ask for a
/// dashboard, so silence is the right answer and the table is still useful.
///
/// `is_interactive` and nothing else answers the first: it asks about **stdout
/// and stdin both**, because the alternate screen is written to one and the key
/// loop blocks on the other. `Caps::detect() != PLAIN` is NOT the same question
/// — `CLICOLOR_FORCE=1` says "colour even when piped", and conflating the two is
/// what made `config edit | cat` hang forever (D26).
pub(crate) fn dashboard_active(
    caps: &Caps,
    json: bool,
    enabled: bool,
    fits: bool,
    stdout_tty: bool,
    stdin_tty: bool,
) -> bool {
    enabled && !json && fits && tui::is_interactive_with(caps, stdout_tty, stdin_tty)
}

/// Read `dashboard.enabled` — the escape hatch a breaking change owes its users.
///
/// Env before file so a CI image can switch it off in one line, and the default
/// is on. A malformed value reads as "on" for the same reason D57's hint does:
/// the failure of a setting that governs one screen must be the screen, not
/// silence.
///
/// The doc above said "env before file" while the code read the environment and
/// stopped. `dashboard.enabled` is a registered `Home::Toml` setting: `config
/// edit` draws it, `config list` prints it, `config set` writes it to
/// `config.toml` and reports success — and none of that did anything. A setting
/// that acknowledges a write and then ignores it is worse than one that does not
/// exist. It now goes through `config::resolve` like its three siblings, which
/// is where the precedence lives.
pub(crate) fn dashboard_enabled() -> bool {
    let s = config::find("dashboard.enabled").expect("dashboard.enabled is registered");
    dashboard_enabled_with(config::toml_value(None, s).as_deref())
}

/// [`dashboard_enabled`] over an explicit file value.
///
/// Split for the reason `config::toml_value` takes a directory: the file half must be
/// testable without mutating process-global env, which cargo's parallel test
/// threads make racy.
pub(crate) fn dashboard_enabled_with(file: Option<&str>) -> bool {
    dashboard_enabled_in(file, |name| std::env::var(name).ok())
}

/// [`dashboard_enabled_with`] over an explicit environment lookup.
pub(crate) fn dashboard_enabled_in(
    file: Option<&str>,
    env: impl Fn(&str) -> Option<String>,
) -> bool {
    let s = config::find("dashboard.enabled").expect("dashboard.enabled is registered");
    let (v, _) = config::resolve_with(s, None, file, env);
    // The env layer arrives verbatim — `resolve` does not coerce it — so the
    // three spellings a shell user reaches for are matched here rather than
    // leaving `TASQX_DASHBOARD=0` reading as "on". The file layer is already
    // normalised to `true`/`false` by `coerce`.
    !matches!(v.trim().to_ascii_lowercase().as_str(), "false" | "0" | "no")
}

/// Read `dashboard.panels` — which panels the screen draws, in which order.
///
/// Total rather than fallible, and that is `coerce`'s doing: a value outside the
/// vocabulary is not a value, so it never reaches here and the resolver hands
/// back the default. What arrives is either the user's list or the built-in one.
pub(crate) fn dashboard_panels() -> Vec<tui::dashboard::model::PanelId> {
    let s = config::find("dashboard.panels").expect("dashboard.panels is registered");
    let (v, _) = config::resolve(s, None, config::toml_value(None, s).as_deref());
    parse_panel_list(&v)
}

/// Parse a comma-separated panel list into the panels it names, in the order
/// given — the same vocabulary and the same "unknown word is dropped, not
/// refused" rule `dashboard.panels` applies through `coerce`, so a `--panels`
/// typo on the CLI and a bad value in `config.toml` fail the same quiet way
/// rather than the CLI inventing a second policy for the same string.
pub(crate) fn parse_panel_list(v: &str) -> Vec<tui::dashboard::model::PanelId> {
    use tui::dashboard::model::PanelId;
    // Deduplicated, in first-mention order. Five of D80's retired names now
    // resolve to the same panel, so a config saying `now,next,due` would
    // otherwise place TASKS three times — and a panel placed twice is a column
    // drawn twice over the same rows.
    let mut out: Vec<PanelId> = Vec::new();
    for name in v.split(',') {
        if let Some(id) = PanelId::from_slug(name.trim()) {
            if !out.contains(&id) {
                out.push(id);
            }
        }
    }
    out
}

/// Read `dashboard.window` as a day count.
///
/// Converted through `WINDOW_CHOICES` BY NAME, never by inventing a number:
/// `App::new` maps a day count back to an index with `unwrap_or(0)`, so a count
/// that is not in the list would silently become "week" and the `w` key would
/// start from somewhere the config never asked for.
pub(crate) fn dashboard_window_days() -> usize {
    let s = config::find("dashboard.window").expect("dashboard.window is registered");
    let (v, _) = config::resolve(s, None, config::toml_value(None, s).as_deref());
    tui::dashboard::WINDOW_CHOICES
        .iter()
        .find(|(name, _)| *name == v)
        .map(|(_, days)| *days)
        .unwrap_or(7)
}

/// Read `dashboard.refresh` — whether the screen re-reads on a timer.
pub(crate) fn dashboard_auto_refresh() -> bool {
    let s = config::find("dashboard.refresh").expect("dashboard.refresh is registered");
    let (v, _) = config::resolve(s, None, config::toml_value(None, s).as_deref());
    v != "manual"
}

/// The four reads one dashboard refresh makes.
///
/// One `task.list {}` — UNFILTERED, because the burndown reconstructs backwards
/// from current state and needs every task's status — feeding five panels, and
/// one `report.summary` feeding two. `Engine::task_list` loads every row and
/// filters in Rust, so five limited calls would be five full scans; and two
/// summaries would double the heaviest read in the set.
pub(crate) fn dashboard_data(
    be: &mut Backend,
    days: usize,
    now: jiff::Timestamp,
    today: jiff::civil::Date,
) -> Result<tui::dashboard::model::Dashboard, ApiError> {
    use jiff::ToSpan;
    const EVENT_LIMIT: usize = 100_000;
    #[cfg(test)]
    FULL_READS.with(|n| n.set(n.get() + 1));

    // `task.list` answers one page (100 rows) when no `limit` is named, and the
    // header counts and every panel are drawn from these rows, so walk the
    // pages: a store past one page opened on "5 open · 0 active" (#1112).
    let tasks = crate::tui::pick_screen::candidates_in_pages(
        be,
        "",
        tasqx_core::engine::task::MAX_TASK_LIST_LIMIT,
        None,
    )?;
    let summary = be.call(
        "report.summary",
        &json!({
            "group_by": "project",
            "metrics": [
                "est_total", "tracked_total",
                "tokens_cache_read", "tokens_cache_creation", "tokens_in", "tokens_out"
            ]
        }),
    )?;
    // Archived projects still hold tasks and still get a summary group, so
    // hiding them here would leave that group unjoinable.
    let projects = be.call("project.list", &json!({ "include_archived": true }))?;
    let from = today.saturating_sub((days as i64 + 1).days());
    let events = be.call(
        "event.list",
        &json!({ "limit": EVENT_LIMIT, "from": format!("{from}T00:00:00Z") }),
    )?;

    Ok(tui::dashboard::model::build(
        tui::dashboard::model::Sources {
            tasks: &tasks,
            summary: &summary,
            projects: &projects,
            events: &events,
            event_limit: EVENT_LIMIT,
            days,
        },
        now,
        today,
    ))
}

#[cfg(test)]
thread_local! {
    /// How many times `dashboard_data` ran on this thread: what the refresh
    /// tests count.
    static FULL_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The store's write watermark: the newest event in append order, or `None`
/// on a store with none. Every write logs an event (a token measurement and an
/// attribution included), so an unchanged mark means nothing the dashboard
/// draws was written (#33, D286). One indexed row, against the four reads
/// `dashboard_data` makes.
pub(crate) fn data_mark(be: &mut Backend) -> Result<Option<String>, ApiError> {
    let page = be.call("event.list", &json!({ "limit": 1, "order": "append" }))?;
    Ok(page["events"][0]["id"].as_str().map(str::to_string))
}

/// The dashboard's data, and the mark it was read at. The mark is read FIRST,
/// so a write landing between the two moves the mark past the one kept and
/// the next tick reads again, rather than the write being taken as seen.
fn marked_data(
    be: &mut Backend,
    days: usize,
) -> Result<(tui::dashboard::model::Dashboard, Option<String>), ApiError> {
    let mark = data_mark(be)?;
    // One instant per data fetch, `today` DERIVED from it — never a second
    // clock read beside it, and never captured once for the process: a session
    // left open across UTC midnight kept bucketing DUE against yesterday
    // (OVERDUE/TODAY wrong until restart) while `now` moved on without it.
    let now = crate::clock::now();
    let today = now.to_zoned(jiff::tz::TimeZone::UTC).date();
    Ok((dashboard_data(be, days, now, today)?, mark))
}

/// How often the dashboard checks the store, with auto-refresh on: five
/// seconds after the last check, however many keys were pressed in between
/// (#33). A check reads [`data_mark`] alone and re-reads the dashboard only
/// when the mark moved.
///
/// Five seconds rather than a configurable interval: a refresh is four reads,
/// one of which (`report.summary`) aggregates token measurements across the
/// store, so a knob here is an invitation to set a number that makes the
/// screen slow and blame the screen. `r` is always available, and `R` turns the
/// tick off entirely.
pub(crate) const REFRESH_TICK: u64 = 5;

/// The longest the dashboard goes without a full read while it ticks, even
/// when nothing was written (D286). What it draws also moves with the clock:
/// a running task's elapsed time (which the read carries), a deadline that
/// turns overdue, "2d ago". At minute resolution, a minute is how late any
/// of them may be.
pub(crate) const STALE_AFTER: u64 = 60;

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
    use std::time::Duration;
    use tui::dashboard::Action;

    // What the screen was last read at: the mark, and when, on the input's
    // clock. `checked` is the last tick, read or not.
    let mut seen = mark;
    let mut read_at = input.now();
    let mut checked = read_at;
    // A read that fails mid-session ends the session rather than redrawing
    // stale numbers under a live-looking screen. The error is carried out and
    // reported on the normal terminal, because a message printed here is wiped
    // by the restore that follows it.
    let reload =
        |be: &mut Backend, app: &mut tui::dashboard::App| -> Result<Option<String>, ApiError> {
            let (data, mark) = marked_data(be, app.window_days())?;
            app.replace(data);
            Ok(mark)
        };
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
        //
        // The wait is what is LEFT of the tick since the last check, not a
        // fresh five seconds per event (#33): every key, resize and (on
        // Windows) key release used to restart it, so steady navigation never
        // refreshed at all.
        //
        // A tick that is due runs BEFORE another event is taken: a zero wait
        // still hands back a key already queued, so a burst of queued keys
        // would otherwise starve the read for as long as it lasts.
        let wait = app
            .auto_refresh()
            .then(|| Duration::from_secs(REFRESH_TICK).saturating_sub(input.now() - checked));
        let ev = match wait {
            Some(left) if left.is_zero() => None,
            _ => input.next(wait)?,
        };
        let Some(ev) = ev else {
            // The tick: one small read, and the four big ones only when the
            // store moved or the clock-driven text is a minute old (D286).
            checked = input.now();
            let stale = checked - read_at >= Duration::from_secs(STALE_AFTER);
            let moved = match data_mark(be) {
                Ok(mark) => mark != seen,
                Err(e) => return Ok(Err(e)),
            };
            if moved || stale {
                match reload(be, app) {
                    Ok(mark) => (seen, read_at) = (mark, checked),
                    Err(e) => return Ok(Err(e)),
                }
            }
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
        match app.on_key(key) {
            Some(Action::Quit) => return Ok(Ok(Leave::Quit)),
            Some(Action::Refresh) => match reload(be, app) {
                Ok(mark) => (seen, read_at, checked) = (mark, input.now(), input.now()),
                Err(e) => return Ok(Err(e)),
            },
            Some(Action::Detail(id)) => {
                match be.call("task.get", &json!({ "ref": id })) {
                    Ok(v) => match tui::dashboard::model::TaskDetail::from_json(&v) {
                        Some(card) => app.show_detail(card),
                        None => {
                            app.say(format!("#{id} came back in a shape this build cannot read"))
                        }
                    },
                    // A row can be gone by the time the key arrives —
                    // auto-refresh redraws on a timer and another terminal can
                    // finish the task in between. Expected, so it is a line in
                    // the footer; anything else ends the session as `Refresh`
                    // does.
                    Err(e) if e.code == tasqx_core::ErrorCode::NotFound => {
                        app.say(format!("#{id} is gone — r to refresh"));
                    }
                    Err(e) => return Ok(Err(e)),
                }
            }
            Some(Action::List(scope)) => return Ok(Ok(Leave::List(scope))),
            Some(Action::Pick(scope)) => {
                let outcome = pick_on(term, input, be, ctx, &scope)?;
                match after_pick(outcome, picked) {
                    Ok(Some(said)) => app.say(said),
                    Ok(None) => {}
                    Err(e) => return Ok(Err(e)),
                }
                // Whatever happened, the screen shows it: a started task turns
                // up in NOW, and a cancelled pick redraws unchanged.
                match reload(be, app) {
                    Ok(mark) => (seen, read_at, checked) = (mark, input.now(), input.now()),
                    Err(e) => return Ok(Err(e)),
                }
            }
            Some(Action::Notes) => {
                let outcome = notes_on(term, input, be, ctx, tui::notes::Filter::default())?;
                if let Some(said) = after_notes(outcome) {
                    app.say(said);
                }
                // A promote there is a task here.
                match reload(be, app) {
                    Ok(mark) => (seen, read_at, checked) = (mark, input.now(), input.now()),
                    Err(e) => return Ok(Err(e)),
                }
            }
            None => {}
        }
    }
}

/// What the dashboard does with the notes browser's outcome: a line for its
/// status bar when the browser ended on an error (a list it could not read
/// again after a write), so the dashboard stays rather than closing with it.
pub(crate) fn after_notes(outcome: Result<(), ApiError>) -> Option<String> {
    outcome.err().map(|e| format!("notes: {}", e.message))
}

/// What the dashboard does with `pick`'s outcome, pulled out of the loop so a
/// test can reach it: returns a sentence for the dashboard's status line, or
/// the error that ends the session.
pub(crate) fn after_pick(
    outcome: CmdOutcome,
    picked: &mut Option<String>,
) -> Result<Option<String>, ApiError> {
    match outcome {
        // Backing out of the picker leaves nothing behind. Since D128 that is
        // an ordinary `Ok` rather than a `not_found`, so this arm has to come
        // first — without it the empty render below turns `picked` into
        // `Some("")`, and the dashboard prints a blank line into the
        // scrollback of a user who pressed `q`.
        //
        // The test is `short_id`, NOT D128's `started`, because the two answer
        // different questions. `started` is "did this invocation open a timer",
        // and it is false on an idempotent re-start (D105) — but the reader
        // pressed `s` there and got `render::started`'s "already running"
        // card back, which may not vanish on the way out of the screen. What
        // this arm asks is whether the picker acted on a task at all, and only
        // a leave comes back without one. Reading the render's emptiness
        // instead would work by accident, and would quietly stop recording a
        // start whose echo came back empty.
        Ok((body, _)) if body["short_id"].is_null() => {}
        // Every start of the session reaches the scrollback, not only the
        // last: each one can have auto-stopped another timer (D124(g)).
        Ok((_, render)) => picked.get_or_insert_with(String::new).push_str(&render),
        // An empty candidate set still refuses (`no_candidates`, exit 4), and
        // reached from a screen the user is going back to, that is not the
        // dashboard's error either: `p` over a project with nothing pending
        // redraws unchanged rather than ending the session.
        Err(e) if e.code == tasqx_core::ErrorCode::NotFound => {}
        // A start `task.start` refused: the task changed under the browser,
        // a race with another writer, since `pick` refuses what it can see
        // itself. Said on the dashboard's status line; the dashboard stays.
        Err(e) if e.code == tasqx_core::ErrorCode::Conflict => return Ok(Some(e.message)),
        // Anything else ends the session, as a failed read does everywhere
        // else in this loop.
        Err(e) => return Err(e),
    }
    Ok(None)
}

/// `tasqx --json dashboard` — the panels as data, with no screen involved.
///
/// This is why the verb is not a `JSON_CARVE_OUTS` entry (D58): the whole data
/// layer — every mapper, every join, the burndown reconstruction — becomes
/// reachable from a script and from a test that has no terminal, which is
/// otherwise only testable through a pty.
///
/// The human rendering is the document too. A `--json` carve-out would have
/// been dishonest, and a prose summary here would be a second surface to keep
/// true; anyone who wants prose has the screen.
///
/// `panels` is the CLI's `--panels`, honoured on this path only (#152): the
/// interactive screen keeps reading `dashboard.panels` from config no matter
/// what was typed alongside the bare verb, because a flag that reached a
/// screen already sized and drawn on this terminal would need a redraw
/// nothing here triggers. `None` falls back to `dashboard_panels()`, same as
/// before this parameter existed.
pub(crate) fn run_dashboard_json(be: &mut Backend, _ctx: &Ctx, panels: Option<&str>) -> CmdOutcome {
    let days = dashboard_window_days();
    let order = panels
        .map(parse_panel_list)
        .unwrap_or_else(dashboard_panels);
    let data = dashboard_data(be, days, crate::clock::now(), chart::today())?;
    let doc = tui::dashboard::json::document(&data, days, &order);
    let render = serde_json::to_string_pretty(&doc).unwrap_or_default();
    Ok((doc, render))
}

/// The event log from `days_back` days before `anchor`, for a chart that only
/// draws that far (D59).
///
/// Before `event.list` took a bound, every chart read `{limit: 100000}` — a full
/// scan of a log that is append-only and never pruned, on a table that grows
/// with every mutation the store has ever recorded. The bound is per-arm and not
/// hoisted: throughput, heatmap and burndown draw three different windows, and
/// one shared `from` would silently be the narrowest of them.
///
/// `days_back` is passed generously by callers (a week of slack on the
/// week-bucketed charts). The bound is an optimisation and not semantics —
/// which became TRUE only with D60: under the forwards reconstruction a
/// narrower window really did change the answer, and this comment claimed
/// otherwise for as long as that was the case. Backwards, existence comes from
/// `created` and today's state from the snapshot, so a clipped window costs
/// only the days whose changes it hid.
///
/// `limit` stays as the belt to this parameter's braces: `ORDER BY id DESC
/// LIMIT n` drops the OLDEST rows if it ever binds, which is the direction the
/// burndown can absorb.
pub(crate) fn events_since(
    engine: &Engine,
    anchor: jiff::civil::Date,
    days_back: usize,
) -> Result<Value, ApiError> {
    use jiff::ToSpan;
    let from = anchor.saturating_sub((days_back as i64).days());
    dispatch(
        engine,
        "event.list",
        &json!({ "limit": 100000, "from": format!("{from}T00:00:00Z") }),
    )
}

/// Resolve the task ids a burndown/throughput/heatmap chart covers, plus a
/// label for it. Split out of the `run_chart` arms so the scope rule is
/// testable on its own.
///
/// `filter` (#663/D173) is the SAME argv a caller would hand `run_list`: the
/// positional filter-DSL tail `tasqx chart <kind>` now takes, joined through
/// `filter::from_argv` rather than composed here — a project name with a
/// space is the caller's own quoting to get right (`chart burndown
/// 'project:"Home Renovation"'`), the identical rule `list`/`report`/`agenda`
/// already hold callers to, superseding the bespoke `--project`
/// quote-and-compose this function used to do for `burndown` alone.
///
/// Every branch goes through `task.list` with no status filter (D60). An
/// empty `filter` previously used an unfiltered `store.export`, which is what
/// let cancelled tasks inflate the whole-store burndown's "remaining work"
/// line.
pub(crate) fn burndown_members(
    engine: &Engine,
    filter: &[String],
) -> Result<(Vec<chart::Member>, String), ApiError> {
    let joined = tasqx_core::filter::from_argv(filter);
    let (filter, label) = if joined.trim().is_empty() {
        (None, "all tasks".to_string())
    } else {
        (Some(joined.clone()), joined)
    };
    // No `NOT_CANCELLED` any more. It existed because the old reconstruction
    // guessed "open" for a task whose closing event it could not see, so a
    // cancelled task hung open on the chart forever and had to be excluded
    // wholesale. Reconstructing backwards from the snapshot status closes it on
    // its cancel date instead — and keeping the filter would now DELETE the task
    // from the days it was genuinely open, which is a different wrong answer.
    //
    // Every page, not the first (#1111): a `task.list` naming no `limit` gets
    // D110's default page of 100, and a done task past it was out of scope, so
    // its completion vanished from every chart. `next_offset` walks to the end
    // however large the store grows past `MAX_TASK_LIST_LIMIT`.
    let mut params = json!({
        "fields": ["id", "status", "created"],
        "limit": tasqx_core::engine::task::MAX_TASK_LIST_LIMIT,
    });
    if let Some(f) = filter {
        params["filter"] = Value::String(f);
    }
    let pages =
        crate::tui::pick_screen::task_list_pages(|p| dispatch(engine, "task.list", p), params)?;
    let members = pages.iter().flat_map(chart::members_of).collect();
    Ok((members, label))
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use tasqx_core::ApiError;

    use super::*;
    use crate::backend::Backend;
    use crate::tui::pick_screen::{no_candidates, nothing_picked};
    use crate::{chart, render, CmdOutcome};

    /// #31: `p` and `N` used to close the dashboard's terminal session and let
    /// `pick` and the notes browser open their own, so the shell's scrollback
    /// flashed between the screens. Driven through both and back on a
    /// recording backend, the session never writes the leave (or enter)
    /// alternate-screen sequence, and each screen really ran: the `q` that
    /// closes it is read by it, not by the dashboard.
    #[test]
    fn pick_and_notes_open_on_the_dashboards_own_terminal() {
        use crate::tui::testing::{Recording, Script};
        let mut be = Backend::Local(tasqx_core::Engine::open_in_memory().expect("store"));
        for i in 0..3 {
            be.call("task.add", &json!({ "title": format!("task {i}") }))
                .unwrap();
        }
        be.call("note.add", &json!({ "body": "a thought" }))
            .unwrap();
        let caps = crate::theme::Caps {
            depth: crate::theme::ColorDepth::Truecolor,
            ansi: true,
            unicode: true,
        };
        let ctx = Ctx::new(crate::theme::load("nord", None), caps);
        let now = crate::clock::now();
        let today = now.to_zoned(jiff::tz::TimeZone::UTC).date();
        let mut app = tui::dashboard::App::new(
            dashboard_data(&mut be, 7, now, today).unwrap(),
            dashboard_panels(),
            7,
            false,
        );
        let mut term = ratatui::Terminal::new(Recording::new(120, 36)).unwrap();
        let mut input = Script::new().ch('p').ch('q').ch('N').ch('q').ch('q');
        let mut picked = None;
        let leave = dashboard_session(
            &mut term,
            &mut input,
            &mut be,
            &ctx,
            &mut app,
            None,
            &mut picked,
        )
        .expect("terminal")
        .expect("store");
        assert_eq!(leave, Leave::Quit);
        assert_eq!(input.remaining(), 0, "a screen did not read its own q");
        assert_eq!(picked, None);
        let bytes = String::from_utf8_lossy(&term.backend().bytes()).into_owned();
        assert!(bytes.contains("task 0"), "pick's rows were never drawn");
        assert!(
            bytes.contains("a thought"),
            "the notes browser was never drawn"
        );
        assert!(
            !bytes.contains("\x1b[?1049l") && !bytes.contains("\x1b[?1049h"),
            "a screen left or re-entered the alternate screen"
        );
    }

    /// #71: the running clock is drawn, never written. Moving the cursor
    /// past the running task, a refresh, and a round trip through `pick`
    /// that starts nothing leave the event log, the timer's start and the
    /// task's status exactly as they were: nothing on the way can stop,
    /// restart or double-count the session.
    #[test]
    fn moving_refreshing_and_returning_from_pick_write_no_tracking_event() {
        use crate::tui::testing::{Recording, Script};
        let mut be = Backend::Local(tasqx_core::Engine::open_in_memory().expect("store"));
        for i in 0..4 {
            be.call("task.add", &json!({ "title": format!("task {i}") }))
                .unwrap();
        }
        be.call("task.start", &json!({ "ref": "2" })).unwrap();
        let log = |be: &mut Backend| {
            be.call("event.list", &json!({ "limit": 1000 })).unwrap()["events"]
                .as_array()
                .unwrap()
                .iter()
                .map(|e| e["id"].as_str().unwrap().to_string())
                .collect::<Vec<_>>()
        };
        let timer = |be: &mut Backend| {
            let t = be.call("task.get", &json!({ "ref": "2" })).unwrap();
            (t["status"].clone(), t["active_since"].clone())
        };
        let (events, started) = (log(&mut be), timer(&mut be));

        let ctx = Ctx::new(crate::theme::load("nord", None), crate::theme::Caps::PLAIN);
        let (data, mark) = marked_data(&mut be, 7).unwrap();
        let mut app = tui::dashboard::App::new(data, dashboard_panels(), 7, true);
        let mut term = ratatui::Terminal::new(Recording::new(120, 36)).unwrap();
        // Scroll down past the running task and back, refresh, open pick,
        // move in it and leave it without starting, scroll again, quit.
        let mut input = Script::new()
            .ch('j')
            .ch('j')
            .ch('j')
            .ch('k')
            .ch('r')
            .ch('p')
            .ch('j')
            .ch('q')
            .ch('G')
            .ch('g')
            .ch('q');
        let mut picked = None;
        let leave = dashboard_session(
            &mut term,
            &mut input,
            &mut be,
            &ctx,
            &mut app,
            mark,
            &mut picked,
        )
        .expect("terminal")
        .expect("store");
        assert_eq!(leave, Leave::Quit);
        assert_eq!(input.remaining(), 0);
        assert_eq!(picked, None, "pick started something");
        assert_eq!(log(&mut be), events, "a tracking event was written");
        assert_eq!(
            timer(&mut be),
            started,
            "the session was stopped or restarted"
        );
    }

    /// A dashboard over a store of three tasks, its mark, and a terminal.
    fn refreshing() -> (
        Backend,
        Ctx,
        tui::dashboard::App,
        Option<String>,
        ratatui::Terminal<crate::tui::testing::Recording>,
    ) {
        let mut be = Backend::Local(tasqx_core::Engine::open_in_memory().expect("store"));
        for i in 0..3 {
            be.call("task.add", &json!({ "title": format!("task {i}") }))
                .unwrap();
        }
        let ctx = Ctx::new(crate::theme::load("nord", None), crate::theme::Caps::PLAIN);
        let (data, mark) = marked_data(&mut be, 7).unwrap();
        let app = tui::dashboard::App::new(data, dashboard_panels(), 7, true);
        let term = ratatui::Terminal::new(crate::tui::testing::Recording::new(120, 36)).unwrap();
        (be, ctx, app, mark, term)
    }

    fn full_reads() -> usize {
        FULL_READS.with(|n| n.get())
    }

    /// #33: the tick was a fresh five-second wait after EVERY event, so a key
    /// a second (or Windows' key releases) kept it from ever firing and a
    /// task written elsewhere never showed. It is now five seconds after the
    /// last check: with a key every second, the write is read and drawn
    /// within five.
    #[test]
    fn auto_refresh_fires_while_keys_are_pressed() {
        use crate::tui::testing::Script;
        use ratatui::crossterm::event::KeyCode;
        use std::time::Duration;
        let (mut be, ctx, mut app, mark, mut term) = refreshing();
        be.call("task.add", &json!({ "title": "written elsewhere" }))
            .unwrap();
        let mut input = Script::new();
        for _ in 0..5 {
            input = input.key(Duration::from_secs(1), KeyCode::Down);
        }
        let mut input = input.key(Duration::from_millis(500), KeyCode::Char('q'));
        let before = full_reads();
        dashboard_session(
            &mut term, &mut input, &mut be, &ctx, &mut app, mark, &mut None,
        )
        .expect("terminal")
        .expect("store");
        assert_eq!(
            full_reads() - before,
            1,
            "the write was not read within five seconds"
        );
        let mut shown =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 36)).unwrap();
        shown
            .draw(|f| tui::dashboard::render(&app, &ctx.theme, &ctx.caps, f))
            .unwrap();
        let buf = shown.backend().buffer();
        let text: String = (0..36)
            .map(|y| (0..120).map(|x| buf[(x, y)].symbol()).collect::<String>())
            .collect();
        assert!(
            text.contains("written elsewhere"),
            "the read did not reach the screen"
        );
    }

    /// Review round 1: once the tick was due, the loop still polled for an
    /// event with a zero wait, which hands back a key already queued, so keys
    /// queued faster than they are drawn starved the read. A key queued AT
    /// the deadline, and a burst behind it, must not keep a write off screen:
    /// the read happens before the next key is taken.
    #[test]
    fn a_key_queued_at_the_deadline_cannot_delay_the_read() {
        use crate::tui::testing::Script;
        use ratatui::crossterm::event::KeyCode;
        use std::time::Duration;
        let (mut be, ctx, mut app, mark, mut term) = refreshing();
        be.call("task.add", &json!({ "title": "written elsewhere" }))
            .unwrap();
        let mut input = Script::new().key(Duration::from_secs(5), KeyCode::Down);
        for _ in 0..50 {
            input = input.key(Duration::ZERO, KeyCode::Down);
        }
        let mut input = input.key(Duration::ZERO, KeyCode::Char('q'));
        let before = full_reads();
        dashboard_session(
            &mut term, &mut input, &mut be, &ctx, &mut app, mark, &mut None,
        )
        .expect("terminal")
        .expect("store");
        assert_eq!(
            full_reads() - before,
            1,
            "queued keys kept the due read from running"
        );
    }

    /// #33: an idle tick with nothing written reads the mark and nothing else;
    /// a minute without a full read reads once anyway, for the text that moves
    /// with the clock (D286).
    #[test]
    fn an_idle_tick_reads_only_the_mark_until_a_minute_has_passed() {
        use crate::tui::testing::Script;
        use ratatui::crossterm::event::KeyCode;
        use std::time::Duration;
        for (idle, reads) in [(23, 0), (59, 0), (61, 1), (125, 2)] {
            let (mut be, ctx, mut app, mark, mut term) = refreshing();
            let mut input = Script::new().key(Duration::from_secs(idle), KeyCode::Char('q'));
            let before = full_reads();
            dashboard_session(
                &mut term, &mut input, &mut be, &ctx, &mut app, mark, &mut None,
            )
            .expect("terminal")
            .expect("store");
            assert_eq!(full_reads() - before, reads, "{idle} s idle");
        }
    }

    /// A write moves the mark, and the next tick reads it whole.
    #[test]
    fn a_write_moves_the_mark() {
        let (mut be, ..) = refreshing();
        let first = data_mark(&mut be).unwrap();
        assert!(first.is_some());
        assert_eq!(data_mark(&mut be).unwrap(), first, "a read moved the mark");
        be.call("task.start", &json!({ "ref": "1" })).unwrap();
        assert_ne!(data_mark(&mut be).unwrap(), first);
    }

    /// `l` still leaves: the list is printed into the scrollback, which is on
    /// the other side of the alternate screen.
    #[test]
    fn l_leaves_the_session_with_the_scope_to_list() {
        use crate::tui::testing::{Recording, Script};
        let mut be = Backend::Local(tasqx_core::Engine::open_in_memory().expect("store"));
        be.call("task.add", &json!({ "title": "one" })).unwrap();
        let ctx = Ctx::new(crate::theme::load("nord", None), crate::theme::Caps::PLAIN);
        let now = crate::clock::now();
        let today = now.to_zoned(jiff::tz::TimeZone::UTC).date();
        let mut app = tui::dashboard::App::new(
            dashboard_data(&mut be, 7, now, today).unwrap(),
            dashboard_panels(),
            7,
            false,
        );
        let mut term = ratatui::Terminal::new(Recording::new(120, 36)).unwrap();
        let mut input = Script::new().ch('l');
        let leave = dashboard_session(
            &mut term, &mut input, &mut be, &ctx, &mut app, None, &mut None,
        )
        .expect("terminal")
        .expect("store");
        assert!(matches!(leave, Leave::List(_)), "{leave:?}");
    }

    /// #1112: the header counted the first page of `task.list {}` (the engine
    /// answers 100 rows when no `limit` is named), so a store past one page
    /// opened on "5 open · 0 active". The counts must be the store's, the same
    /// ones `report status` answers.
    #[test]
    fn header_counts_match_report_status_past_one_page() {
        let mut be = Backend::Local(tasqx_core::Engine::open_in_memory().expect("store"));
        for i in 0..250 {
            be.call("task.add", &json!({ "title": format!("task {i}") }))
                .unwrap();
        }
        be.call("task.start", &json!({ "ref": "1" })).unwrap();
        let dash = dashboard_data(&mut be, 7, crate::clock::now(), chart::today()).unwrap();

        let status = be
            .call("report.summary", &json!({ "group_by": "status" }))
            .unwrap();
        let groups = status["groups"].as_array().unwrap();
        let count = |keep: &dyn Fn(&str) -> bool| -> usize {
            groups
                .iter()
                .filter(|g| keep(g["status"].as_str().unwrap()))
                .map(|g| g["count"].as_u64().unwrap() as usize)
                .sum()
        };
        assert_eq!(dash.status.open, count(&render::status_is_open));
        assert_eq!(dash.status.active, count(&|s| s == "active"));
        assert_eq!(dash.status.open, 250);
        assert_eq!(dash.status.active, 1);
    }

    /// What `run_pick` hands back when `s` started a task — `pick_result`'s
    /// body. `short_id` is the load-bearing field here: it is what says the
    /// reader ACTED on a task, which is the dashboard's question. `started`
    /// answers a different one (D128, D105) and rides along.
    fn started(n: i64) -> CmdOutcome {
        Ok((
            json!({ "short_id": n, "started": true, "already_running": false }),
            format!("Started #{n}\n"),
        ))
    }

    /// What `run_pick` hands back when `s` hit a task that was ALREADY running
    /// — D105's idempotent re-start. Nothing started, so `started` is false,
    /// but `task.start` answered and `render::started` drew its "already
    /// running" card, which the reader pressed a key to get.
    fn already_running(n: i64) -> CmdOutcome {
        Ok((
            json!({ "short_id": n, "started": false, "already_running": true }),
            format!("#{n} already running\n"),
        ))
    }

    /// D124(g): every start of a dashboard session reaches the scrollback
    /// when it closes. Each start can have auto-stopped another timer, and
    /// keeping only the last lost the earlier "Stopped" lines.
    #[test]
    fn every_start_of_a_session_reaches_the_scrollback() {
        let mut picked = None;
        after_pick(started(1), &mut picked).unwrap();
        after_pick(started(2), &mut picked).unwrap();
        let text = picked.unwrap();
        assert!(text.contains("#1") && text.contains("#2"), "{text}");
    }

    /// D124(g): a start `task.start` refuses — the task changed under the
    /// browser, a race with another writer — is said on the dashboard's
    /// status line and the dashboard stays. Backing out is silent. Anything
    /// else still ends the session, as a failed read does elsewhere in it.
    #[test]
    fn a_refused_start_is_said_and_anything_else_still_ends_the_session() {
        let mut picked = None;
        let said = after_pick(
            Err(ApiError::conflict("cannot start a done task")),
            &mut picked,
        )
        .expect("a refused start must not end the dashboard");
        assert_eq!(said.as_deref(), Some("cannot start a done task"));
        // `no_candidates` is what reaches the `NotFound` arm now: since D128
        // leaving is an ordinary `Ok`, and the phrase this fixture used to
        // carry ("nothing picked") is an outcome `run_pick` can no longer
        // produce.
        assert_eq!(
            after_pick(Err(no_candidates("+nosuchtag")), &mut picked).unwrap(),
            None
        );
        assert!(picked.is_none());
        assert!(after_pick(Err(ApiError::internal("disk")), &mut picked).is_err());
    }

    /// The notes browser opened with `N` ends on an error only when it could
    /// not read the notes again after a write. That is said on the
    /// dashboard's status line, and the dashboard stays.
    #[test]
    fn a_notes_browser_that_fails_is_said_and_the_dashboard_stays() {
        assert_eq!(after_notes(Ok(())), None);
        let said = after_notes(Err(ApiError::internal("database is locked")));
        assert_eq!(said.as_deref(), Some("notes: database is locked"));
    }

    /// D128: leaving `pick` is exit 0 now, so the dashboard's `p` gets an `Ok`
    /// where it used to get a `not_found`. It must still leave nothing behind
    /// — backing out of the picker is silent (D124(g)) — and an outcome that
    /// started nothing must not make the dashboard print an empty line into
    /// the scrollback on its way out.
    #[test]
    fn a_picker_closed_without_starting_anything_leaves_nothing_behind() {
        let mut picked = None;
        assert_eq!(
            after_pick(nothing_picked(), &mut picked).unwrap(),
            None,
            "backing out of the picker is silent"
        );
        assert!(
            picked.is_none(),
            "an empty render may not become a line in the scrollback: {picked:?}"
        );
        // And a start still reaches it, through the same arm.
        after_pick(started(1), &mut picked).unwrap();
        assert!(picked.unwrap().contains("#1"));
    }

    /// The dashboard's question is not D128's. `started` answers "did this
    /// invocation start a task", and is false on an idempotent re-start
    /// (D105); what `p` has to decide is whether the reader ACTED on a task at
    /// all. `s` on an already-running row gets `render::started`'s "already
    /// running · running for X" card back, and a key the reader pressed and
    /// got an answer to may not vanish on the way out of the screen. Keying
    /// this arm on `started` swallowed it.
    #[test]
    fn a_restart_of_an_already_running_task_still_reaches_the_scrollback() {
        let mut picked = None;
        assert_eq!(
            after_pick(already_running(7), &mut picked).unwrap(),
            None,
            "it is not a refusal either — nothing goes on the status line"
        );
        assert!(
            picked.as_deref().is_some_and(|t| t.contains("#7")),
            "the reader pressed `s` and got an answer; it may not be dropped: {picked:?}"
        );
    }
}
