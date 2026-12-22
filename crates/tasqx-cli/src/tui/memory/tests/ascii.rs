//! The memory browser on a terminal without Unicode (task #165).

use ratatui::crossterm::event::KeyCode::{self, Char, Enter};

use super::{all, app, draw, press, render, App};
use crate::theme;
use crate::tui::testing::{assert_ascii, assert_scrolled_ascii, ASCII};

fn check(what: &str, mut a: App, keys: &[KeyCode]) {
    a.unicode = false;
    let body = "# Head\n\n- one\n- two\n\n> said\n\n`code` **bold**\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n---\n\n```\nlet x;\n```\n";
    for id in ["a", "b", "c", "d"] {
        a.set_body(id, &format!("{body}{}", "a long line of words ".repeat(90)));
    }
    for k in keys {
        a.on_key(press(*k));
    }
    let th = theme::load("slate", None);
    assert_ascii(what, |(w, h), f| {
        a.observe(w, h);
        render(&a, &th, &ASCII, f);
    });
}

#[test]
fn nothing_in_the_memory_browser_is_outside_ascii() {
    check("list", app(), &[]);
    check("lower down", app(), &[Char('j'), Char('j')]);
    check("scoped", app().scoped(Some("infra")), &[]);
    check("empty", App::new(Vec::new(), false), &[]);
    check("search", app(), &[Char('/'), Char('o')]);
    check("applied", app(), &[Char('/'), Char('o'), Enter]);
    check("no match", app(), &[Char('/'), Char('z'), Char('q')]);
    check("doc", app(), &[Enter]);
    check("the end of a doc", app(), &[Enter, Char('G')]);
}

/// The help, to its last line.
#[test]
fn the_help_is_ascii_to_its_end() {
    let (mut a, th) = (app(), theme::load("slate", None));
    a.unicode = false;
    a.on_key(press(Char('?')));
    assert_scrolled_ascii("help", |j, f| {
        if j {
            a.on_key(press(Char('j')));
        }
        render(&a, &th, &ASCII, f);
        a.help.scroll()
    });
}

/// Task #262: the marks a preview draws are ASCII, and a bullet a person typed
/// inside a word is theirs.
#[test]
fn a_preview_keeps_the_marks_a_person_typed() {
    for (body, said) in [
        ("- call API•v2 │ now", "- call API•v2 │ now"),
        ("> said •", "| said •"),
    ] {
        let mut a = app();
        a.unicode = false;
        a.set_body("a", body);
        for (w, h) in [(60, 20), (120, 30)] {
            a.observe(w, h);
            let text = all(&draw(&a, w, h));
            assert!(text.contains(said), "{w}: {said:?} is missing:\n{text}");
        }
    }
}
