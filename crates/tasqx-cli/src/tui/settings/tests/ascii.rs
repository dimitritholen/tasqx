//! The settings screen on a terminal without Unicode (task #165).

use ratatui::crossterm::event::KeyCode;

use super::{app, in_mode, press, render, App};
use crate::config;
use crate::theme;
use crate::tui::testing::{assert_ascii, ASCII};

/// No Unicode, no `…`, `·` or `▏` either, in any mode.
#[test]
fn every_mode_is_ascii_on_an_ascii_terminal() {
    let th = theme::load("slate", None);
    let check = |what: &str, a: &App| {
        assert_ascii(what, |_, f| {
            render(a, &th, &ASCII, f);
        });
    };
    for mode in [
        "browse",
        "pick",
        "sync pick",
        "form",
        "form end",
        "confirm",
        "confirm unread",
        "renumbered",
    ] {
        let mut a = in_mode(mode);
        if mode == "browse" {
            a.warn(config::store_home_message(
                config::find("default_project").unwrap(),
            ));
        }
        check(mode, &a);
    }
    let mut a = app();
    for _ in 0..60 {
        check("a row", &a);
        a.on_key(press(KeyCode::Char('j')));
    }
    a.on_key(press(KeyCode::Char('?')));
    for _ in 0..30 {
        check("help", &a);
        a.on_key(press(KeyCode::Char('j')));
    }
}
