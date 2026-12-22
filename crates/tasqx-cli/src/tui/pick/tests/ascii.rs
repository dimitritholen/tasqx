//! `pick` and the `work` chooser on a terminal without Unicode (task #165).

use ratatui::crossterm::event::KeyCode::{self, Char, Down, Enter, Esc};
use serde_json::{json, Value};

use super::{app_tasks, app_with, harbor, press, uid};
use crate::tui::pick::{render, App};
use crate::tui::testing::{assert_ascii, assert_scrolled_ascii, ASCII};

fn check(what: &str, mut a: App, keys: &[KeyCode]) {
    for k in keys {
        a.on_key(press(*k));
    }
    assert_ascii(what, |(w, h), f| {
        a.observe(w, h);
        render(&a, f);
    });
}

/// The list in each of its states, the search, and the help.
#[test]
fn nothing_on_the_list_is_outside_ascii() {
    for running in [false, true] {
        for down in 0..5 {
            check("list", harbor(running, ASCII), &vec![Down; down]);
        }
    }
    check("empty", app_with(vec![], ASCII, "slate"), &[]);
    let typing = [Char('/'), Char('f'), Char('e')];
    check("search", harbor(false, ASCII), &typing);
    let applied = [Char('/'), Char('f'), Char('e'), Enter];
    check("applied", harbor(false, ASCII), &applied);
    let nothing = [Char('/'), Char('z'), Char('q'), Char('x')];
    check("no match", harbor(false, ASCII), &nothing);
    let chooser = |keys: &[KeyCode]| check("work", harbor(true, ASCII).choosing(None), keys);
    chooser(&[]);
    chooser(&typing);
}

/// The help of `pick` and of the chooser, to its last line.
#[test]
fn the_help_is_ascii_to_its_end() {
    for mut a in [harbor(false, ASCII), harbor(true, ASCII).choosing(None)] {
        a.on_key(press(Char('?')));
        assert_scrolled_ascii("help", |j, f| {
            if j {
                a.on_key(press(Char('j')));
            }
            render(&a, f);
            a.help.scroll()
        });
    }
}

fn task_42() -> Value {
    let mut task = app_tasks().swap_remove(0);
    task["status"] = json!("done");
    task["completed"] = json!("2026-09-10T11:00:00Z");
    task["annotations"] = json!([
        { "created": "2026-09-09T09:00:00Z", "body": "a long note ".repeat(80) },
    ]);
    task
}

/// An open task, one that could not be read, and what the bar says instead of
/// the keys.
#[test]
fn nothing_about_an_open_task_is_outside_ascii() {
    let open = || {
        let mut a = app_with(app_tasks(), ASCII, "slate");
        a.on_key(press(Enter));
        a
    };
    let mut a = open();
    a.set_detail(&uid(42), Ok(task_42()));
    check("open", a, &[]);
    let mut a = open();
    a.set_detail(&uid(42), Ok(task_42()));
    check("open, at the end", a, &[Char('G')]);
    let mut a = open();
    a.set_detail(&uid(42), Err("#42 could not be read".into()));
    check("unread", a, &[]);
    let mut a = open();
    a.set_detail(&uid(42), Ok(task_42()));
    assert!(!a.recheck(&uid(42), &task_42()));
    check("refused", a, &[]);
    let mut a = open();
    a.gone();
    check("gone", a, &[]);
    let other = app_with(app_tasks(), ASCII, "slate").coming_from((7, "x"), true);
    check("not in this list", other, &[]);
    check("closed", open(), &[Esc]);
}
