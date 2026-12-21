//! The task enter opens, under its own row.

use std::rc::Rc;

use ratatui::crossterm::event::KeyCode;
use serde_json::json;

use super::{all_text, app, draw, line_at, press, task, uid};
use crate::tui::list::Mode;
use crate::tui::pick::App;

/// The task is read once, and Esc goes back to the row it came from.
#[test]
fn the_card_is_asked_for_once_and_esc_returns_to_its_row() {
    let mut a = app();
    a.on_key(press(KeyCode::Down));
    a.on_key(press(KeyCode::Enter));
    assert_eq!(a.wanted().map(|r| r.short_id), Some(43));
    a.set_detail(
        &uid(43),
        Ok(task(43, "Publish API docs", "work.tasqx", "M", 6.0, &[])),
    );
    assert!(a.wanted().is_none());
    a.on_key(press(KeyCode::Char('q')));
    assert_eq!(a.mode(), Mode::List, "q on the card goes back, not out");
    assert_eq!(a.selected().map(|r| r.short_id), Some(43));
    a.on_key(press(KeyCode::Down));
    a.on_key(press(KeyCode::Enter));
    assert_eq!(
        a.wanted().map(|r| r.short_id),
        Some(47),
        "a different row wants its own card"
    );
}

/// A task that cannot be read says so where its text would be.
#[test]
fn a_task_that_cannot_be_read_says_so() {
    let mut a = app_with_card();
    a.set_detail(&uid(42), Err("#42 could not be read".into()));
    assert!(all_text(&draw(&a, 100, 24)).contains("#42 could not be read"));
}

fn app_with_card() -> App {
    let mut a = app();
    a.on_key(press(KeyCode::Enter));
    a.set_detail(&uid(42), Ok(task(42, "Ship", "w", "H", 11.8, &[])));
    a
}

/// `app` reading a task with `notes` annotations, at this size.
fn reading(notes: usize, w: u16, h: u16) -> App {
    let mut a = app();
    a.on_key(press(KeyCode::Enter));
    let mut t = task(42, "Ship", "w", "H", 11.8, &[]);
    t["annotations"] = json!((0..notes)
        .map(|n| json!({ "body": format!("note {n}"), "created": "2026-09-01T00:00:00Z" }))
        .collect::<Vec<_>>());
    a.set_detail(&uid(42), Ok(t));
    a.observe(w, h);
    a
}

/// A text longer than its lines scrolls, and the bar says where the reader is.
#[test]
fn a_long_text_scrolls_and_says_where_it_is() {
    let mut a = reading(40, 100, 24);
    let bar = |a: &App| line_at(&draw(a, 100, 24), 23);
    let (view, total) = (a.view(), a.text().len());
    assert!(
        bar(&a).ends_with(&format!("1–{view} of {total}")),
        "{}",
        bar(&a)
    );
    a.on_key(press(KeyCode::Char('j')));
    assert!(bar(&a).ends_with(&format!("2–{} of {total}", view + 1)));
    a.on_key(press(KeyCode::Char('G')));
    a.on_key(press(KeyCode::Char('j')));
    assert!(bar(&a).ends_with(&format!("–{total} of {total}")));
}

/// The position is a number too: at 44 columns it must not be cut to `1–4 of 1`
/// by the hints beside it.
#[test]
fn the_position_stays_whole_on_a_narrow_terminal() {
    let a = reading(8, 44, 12);
    let bar = line_at(&draw(&a, 44, 12), 11);
    let (view, total) = (a.view(), a.text().len());
    assert!(bar.ends_with(&format!("1–{view} of {total}")), "{bar}");
}

/// A task is read each time it is opened, so one that failed is tried again
/// and one left open does not go stale behind a list the reader moved on in.
#[test]
fn the_card_is_read_again_each_time_it_opens() {
    let mut a = app();
    a.on_key(press(KeyCode::Enter));
    a.set_detail(&uid(42), Err("#42 could not be read".into()));
    a.on_key(press(KeyCode::Esc));
    a.on_key(press(KeyCode::Enter));
    assert_eq!(
        a.wanted().map(|r| r.short_id),
        Some(42),
        "a failed read is never retried"
    );
}

/// A text that fits has nothing to scroll: the bar names only
/// `s` and the way back (D62: only live keys).
#[test]
fn a_text_that_fits_offers_no_scrolling_keys() {
    let a = app_with_card();
    let bar = line_at(&draw(&a, 100, 24), 23);
    for dead in ["scroll", "page", "ends"] {
        assert!(
            !bar.contains(dead),
            "{dead:?} offered on a text that fits: {bar}"
        );
    }
    assert!(bar.contains("s start") && bar.contains("esc back"), "{bar}");
}

/// A text longer than its lines says which key scrolls it, at every width it
/// draws: the position alone says there is more and not how to reach it.
#[test]
fn a_scrolling_text_always_says_what_scrolls_it() {
    for w in [40u16, 60, 100] {
        let bar = line_at(&draw(&reading(40, w, 12), w, 12), 11);
        assert!(bar.contains("j/k scroll"), "at {w}: {bar}");
        assert!(bar.contains("esc back"), "at {w}: {bar}");
    }
}

/// #36: the text is laid out once per answer and width, not on every frame. The
/// same `Rc` back is the proof; a new width or a new answer builds it afresh.
#[test]
fn the_text_is_built_once_per_answer_and_width() {
    let mut a = app_with_card();
    let same = |x: &Rc<_>, y: &Rc<_>| Rc::ptr_eq(x, y);
    let first = a.text();
    draw(&a, 100, 24);
    a.observe(100, 24);
    assert!(same(&first, &a.text()), "a redraw laid it out again");
    a.observe(80, 24);
    let narrower = a.text();
    assert!(!same(&first, &narrower), "a resize kept the old lines");
    let mut t = task(42, "Ship", "w", "H", 11.8, &[]);
    t["estimate"] = json!("PT9H");
    a.set_detail(&uid(42), Ok(t));
    assert!(
        !same(&narrower, &a.text()),
        "a new answer kept the old lines"
    );
    assert!(all_text(&draw(&a, 80, 24)).contains("9h estimate"));
}
