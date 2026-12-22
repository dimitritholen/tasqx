//! The notes browser on a terminal without Unicode (task #165).

use ratatui::crossterm::event::KeyCode::{self, Char, Enter};

use super::{app, inbox, press, render, App, Filter};
use crate::theme;
use crate::tui::testing::{assert_ascii, assert_scrolled_ascii, ASCII};

fn check(what: &str, mut a: App, keys: &[KeyCode]) {
    a.unicode = false;
    a.observe(80, 24);
    for k in keys {
        a.on_key(press(*k));
        a.observe(80, 24);
    }
    let th = theme::load("slate", None);
    assert_ascii(what, |(w, h), f| {
        a.observe(w, h);
        render(&a, &th, &ASCII, f);
    });
}

#[test]
fn nothing_in_the_notes_browser_is_outside_ascii() {
    for down in 0..14 {
        let keys = vec![Char('j'); down];
        check("notes with links", app(), &keys);
        check("inbox", inbox(), &keys);
    }
    let links = Filter {
        links: true,
        ..Filter::default()
    };
    check("empty", App::new(Vec::new(), Filter::default(), false), &[]);
    check("no links", App::new(Vec::new(), links, false), &[]);
    for key in ['A', 'l', 'a', 't', 'm', 'x', '/'] {
        check(&format!("after {key}"), app(), &[Char(key)]);
        check(&format!("{key}, reading"), inbox(), &[Enter, Char(key)]);
    }
    check("search", inbox(), &[Char('/'), Char('o')]);
    check("applied", inbox(), &[Char('/'), Char('o'), Enter]);
    check("no match", inbox(), &[Char('/'), Char('z'), Char('q')]);
    for down in 0..4 {
        let mut keys = vec![Char('j'), Char('j'), Char('j'), Enter];
        keys.extend(vec![Char(' '); down]);
        check("note", inbox(), &keys);
    }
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

#[test]
fn what_a_write_answers_is_ascii() {
    for said in [Ok("#3 archived".to_string()), Err("no such note".into())] {
        let mut a = inbox();
        a.said(said);
        check("said", a, &[]);
    }
}
