//! The memory browser on a terminal without Unicode (task #165).

use ratatui::crossterm::event::KeyCode::{self, Char, Enter};

use super::{app, press, render, App};
use crate::theme;
use crate::tui::testing::{assert_ascii, ASCII};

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
    for down in 0..30 {
        let mut keys = vec![Char('?')];
        keys.extend(vec![Char('j'); down]);
        check("help", app(), &keys);
    }
}
