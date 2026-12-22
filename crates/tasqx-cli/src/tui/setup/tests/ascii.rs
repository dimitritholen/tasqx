//! The checklist on a terminal without Unicode (task #165).

use super::{all, mixed, press};
use crate::setup::Status;
use crate::theme;
use crate::tui::setup::{render, App};
use crate::tui::testing::{assert_ascii, ASCII};
use ratatui::crossterm::event::KeyCode::Char;

fn check(what: &str, a: &App) {
    let th = theme::load("slate", None);
    assert_ascii(what, |_, f| render(a, &th, &ASCII, f));
}

#[test]
fn nothing_on_the_checklist_is_outside_ascii() {
    let each: [fn() -> Status; 5] = [
        || Status::NotInstalled,
        || Status::Installed,
        || Status::Current,
        || Status::Differs,
        || Status::Unreadable("expected a table at line 3".into()),
    ];
    let same = each.map(|s| all(std::array::from_fn(|_| s())));
    for mut a in same.into_iter().chain([mixed()]) {
        for _ in 0..7 {
            check("checked", &a);
            a.on_key(press(Char(' ')));
            check("unchecked", &a);
            a.on_key(press(Char('j')));
        }
    }
    let mut a = mixed();
    a.on_key(press(Char('?')));
    for _ in 0..30 {
        check("help", &a);
        a.on_key(press(Char('j')));
    }
}
