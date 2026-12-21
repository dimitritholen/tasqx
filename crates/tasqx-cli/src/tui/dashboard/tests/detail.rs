//! The keys of an open task, and the strip that names them. What its text says
//! is `tui::reader`'s to test.

use ratatui::crossterm::event::KeyCode;
use serde_json::{json, Value};

use super::{all_panels, all_text, app, blocked_card, caps, draw_at, key};
use crate::tui::dashboard::keys::{DETAIL_FIT_KEYS, DETAIL_KEYS};
use crate::tui::dashboard::App;
use crate::tui::testing::{assert_table_agrees, Input};

/// [`blocked_card`] with more notes than any window holds.
fn tall_card() -> Value {
    let mut task = blocked_card();
    task["annotations"] = (0..60)
        .map(|i| json!({ "created": "2026-08-02T09:00:00Z", "body": format!("note number {i}") }))
        .collect();
    task
}

/// The dashboard with `task` open, drawn once at 100x30.
fn reading(task: Value) -> App {
    reading_at(task, 30)
}

fn reading_at(task: Value, h: u16) -> App {
    let mut a = app();
    a.observe(&all_panels(), false);
    a.show_detail(task);
    draw_at(&a, 100, h, &caps());
    a
}

/// BLOCKED can finally answer "why": the ids and titles of what blocks the
/// task come from `task.get` alone.
#[test]
fn an_open_task_says_what_blocks_it() {
    let text = all_text(&draw_at(&reading(blocked_card()), 120, 32, &caps()));
    let cause = text
        .lines()
        .find(|l| l.contains("Blocked by"))
        .unwrap_or_else(|| panic!("the text never says what blocks it:\n{text}"));
    assert!(cause.contains("#1") && cause.contains("#3"), "{cause:?}");
    for probe in ["#2", "the blocked one", "work", "the API freeze"] {
        assert!(text.contains(probe), "{probe:?} is missing:\n{text}");
    }
}

/// #228.11: `j` used to close the card. It scrolls, and only the keys the strip
/// names go back.
#[test]
fn j_and_k_scroll_an_open_task_instead_of_closing_it() {
    let mut a = reading(tall_card());
    a.on_key(key(KeyCode::Char('j')));
    assert!(a.detail_open(), "j must not close it");
    assert_eq!(a.detail_scroll(), 1);
    a.on_key(key(KeyCode::Char('k')));
    // A floor, not a panic: k at 0 must not underflow.
    a.on_key(key(KeyCode::Char('k')));
    assert_eq!(a.detail_scroll(), 0);
    assert_eq!(a.on_key(key(KeyCode::Esc)), None);
    assert!(!a.detail_open());
}

/// Scrolling stops at the last line the window can show: one `k` from there
/// moves the text at once, however many `j`s came first (D302).
#[test]
fn scrolling_stops_at_the_end_of_the_text() {
    let mut a = reading(tall_card());
    for _ in 0..400 {
        a.on_key(key(KeyCode::Char('j')));
    }
    let floor = all_text(&draw_at(&a, 100, 30, &caps()));
    a.on_key(key(KeyCode::Char('k')));
    assert_ne!(floor, all_text(&draw_at(&a, 100, 30, &caps())));
}

/// While a task is open the strip names its keys, not the dashboard's: `p` or
/// `s` would do nothing there. It names no scrolling when all of it is shown
/// (D62).
#[test]
fn an_open_task_replaces_the_dashboard_keys_on_the_strip() {
    let strip = |a: &App, w: u16, h: u16| {
        let text = all_text(&draw_at(a, w, h, &caps()));
        text.lines().last().unwrap().to_string()
    };
    assert!(strip(&app(), 100, 30).contains("p pick"));
    let short = strip(&reading(blocked_card()), 100, 40);
    assert!(short.contains("esc back"), "{short}");
    assert!(
        !short.contains("scroll") && !short.contains("p pick"),
        "{short}"
    );
    for (w, h) in [(56, 14), (60, 20), (100, 30)] {
        let mut a = reading(tall_card());
        for _ in 0..2 {
            let long = strip(&a, w, h);
            assert!(long.contains("j/k scroll"), "{w}x{h}: {long}");
            assert!(long.contains("esc back"), "{w}x{h}: {long}");
            assert!(long.contains(" of "), "{w}x{h}: no position: {long}");
            a.on_key(key(KeyCode::Char('G')));
        }
    }
}

/// D302: both tables agree with what an open task answers, both ways.
#[test]
fn the_open_task_s_key_tables_and_its_handler_agree() {
    let state = |a: &App| (a.detail_open(), a.detail_scroll(), a.help_open());
    for (name, task, table) in [
        ("long", tall_card(), DETAIL_KEYS),
        ("short", blocked_card(), DETAIL_FIT_KEYS),
    ] {
        assert_table_agrees(name, table, Input::Keys, &|ev| {
            let mut a = reading_at(task.clone(), 50);
            a.on_key(key(KeyCode::Char('j')));
            let before = state(&a);
            let action = a.on_key(ev);
            action.is_some() || state(&a) != before
        });
    }
}
