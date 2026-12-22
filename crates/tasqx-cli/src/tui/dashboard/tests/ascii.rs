//! The whole dashboard on a terminal without Unicode (task #165).

use ratatui::crossterm::event::KeyCode;
use ratatui::Frame;
use serde_json::{json, Value};

use super::{
    all_panels, app, blocked_card, chart_stores, dash, deadline_heavy, ferry_queue, harbor, key,
    settle,
};
use crate::theme;
use crate::tui::dashboard::model::Dashboard;
use crate::tui::dashboard::{render, App};
use crate::tui::testing::{assert_ascii, ASCII};

fn draw(a: &App, frame: &mut Frame) {
    render(a, &theme::load("slate", None), &ASCII, frame);
}

/// The dashboard over `d` with each panel focused in turn, and the cursor a
/// row down in it.
fn assert_every_focus(what: &str, d: impl Fn() -> Dashboard) {
    for digit in '1'..='7' {
        let mut a = App::new(d(), all_panels(), 7, true);
        a.braille = false;
        assert_ascii(&format!("{what}, panel {digit}"), |(w, h), f| {
            settle(&mut a, w, h);
            a.on_key(key(KeyCode::Char(digit)));
            a.on_key(key(KeyCode::Char('j')));
            draw(&a, f);
        });
    }
}

/// Every panel over every kind of store, focused and not: the header's counts,
/// the headings, the previews and the `...N more` lines included.
#[test]
fn nothing_on_the_dashboard_is_outside_ascii() {
    assert_every_focus("one project", dash);
    assert_every_focus("deadlines", deadline_heavy);
    assert_every_focus("two projects", harbor);
    assert_every_focus("ferry", || ferry_queue(false));
    assert_every_focus("ferry, running", || ferry_queue(true));
    for (n, (name, _)) in chart_stores().iter().enumerate() {
        assert_every_focus(name, || chart_stores().swap_remove(n).1);
    }
}

/// What a key puts in the footer or on the list's rule: every order, both
/// states of auto-refresh, the windows, and a message.
#[test]
fn no_key_brings_a_mark_outside_ascii() {
    let mut a = App::new(harbor(), all_panels(), 7, false);
    for k in ['s', 's', 's', 's', 'R', 'w', 'w', 'R', '8', 'G', 'g'] {
        a.on_key(key(KeyCode::Char(k)));
        assert_ascii(&format!("after {k}"), |_, f| draw(&a, f));
    }
    a.say("#42 no longer exists; nothing opened");
    assert_ascii("a message", |_, f| draw(&a, f));
}

/// The help, to its last line.
#[test]
fn the_help_is_ascii_to_its_end() {
    let mut a = app();
    a.on_key(key(KeyCode::Char('?')));
    for _ in 0..60 {
        assert_ascii("help", |_, f| draw(&a, f));
        a.on_key(key(KeyCode::Char('j')));
    }
}

/// Every fact the store keeps about a task that is open.
fn full_card() -> Value {
    let mut task = blocked_card();
    let more = json!({
        "status": "active", "active_since": "2026-08-05T11:00:00Z",
        "claimed_by": "mcp:x", "claimed_until": "2026-08-05T13:00:00Z",
        "due": "2026-08-05T17:00:00Z", "scheduled": "2026-08-05",
        "remind": "2026-08-05T16:00:00Z", "wait": "2026-08-06",
        "recurrence": "daily", "tracked": "PT5H12M", "blocks": [4],
        "tokens_in": 1234, "tokens_out": 5678, "budget_tokens": 9000,
        "checks": [
            { "body": "opens", "state": "passed", "evidence": "tried it" },
            { "body": "closes", "state": "pending" },
        ],
        "annotations": [
            { "created": "2026-08-02T09:00:00Z", "body": "# Head\n\n- one\n- two\n\n> said\n\n`code`" },
            { "created": "2026-08-03T09:00:00Z", "body": "1. long ".repeat(60) },
        ],
    });
    task.as_object_mut()
        .unwrap()
        .extend(more.as_object().unwrap().clone());
    task
}

/// An open task, scrolled from its first line to its last.
#[test]
fn an_open_task_is_ascii_to_its_end() {
    for task in [blocked_card(), full_card()] {
        let mut a = app();
        a.observe(&all_panels(), false);
        a.show_detail(task);
        assert_ascii("the top", |_, f| draw(&a, f));
        assert_ascii("further down", |_, f| {
            a.on_key(key(KeyCode::Char(' ')));
            draw(&a, f);
            a.on_key(key(KeyCode::Char('G')));
            draw(&a, f);
        });
    }
}
