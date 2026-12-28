//! The loop, driven by a script on a recording terminal.

mod reader;
mod round_trip;

use serde_json::json;
use tasqx_core::ApiError;

use super::after::{after_notes, after_pick};
use super::data::{dashboard_data, marked_data, FULL_READS};
use super::options::dashboard_panels;
use super::session::{dashboard_session, Leave};
use crate::backend::Backend;
use crate::theme::Ctx;
use crate::tui::pick_screen::nothing_picked;
use crate::tui::ticker::data_mark;
use crate::{chart, render, tui, CmdOutcome};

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
    let mut shown = ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 36)).unwrap();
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
    let gone = ApiError::not_found("#3 no longer exists; nothing started", None);
    let said = after_pick(Err(gone), &mut picked).unwrap();
    assert_eq!(
        said.as_deref(),
        Some("#3 no longer exists; nothing started")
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

/// A check that takes longer than a tick, with and without something to read
/// again: the next one is a tick after its end, so the `q` is read.
#[test]
fn a_slow_store_does_not_take_the_keys() {
    use crate::tui::testing::{Script, Slow};
    use std::time::Duration;
    for written in [false, true] {
        let (mut be, ctx, mut app, mark, mut term) = refreshing();
        if written {
            be.call("task.add", &json!({ "title": "written elsewhere" }))
                .unwrap();
        }
        let slow = Duration::from_secs(6);
        let keys = Script::new().key(slow, ratatui::crossterm::event::KeyCode::Char('q'));
        let (mut keys, mut be) = Slow::over(be, slow, keys);
        let leave = dashboard_session(
            &mut term, &mut keys, &mut be, &ctx, &mut app, mark, &mut None,
        )
        .expect("terminal")
        .expect("store");
        assert_eq!(leave, Leave::Quit);
    }
}
