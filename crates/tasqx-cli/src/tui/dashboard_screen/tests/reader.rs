//! The task `enter` opens, read by its UUID.

use ratatui::crossterm::event::KeyCode;

use super::dashboard_session;
use crate::backend::Backend;
use crate::theme::{Caps, Ctx};
use crate::tui;
use crate::tui::dashboard_screen::data::marked_data;
use crate::tui::dashboard_screen::options::dashboard_panels;
use crate::tui::pick_screen::tests::{hand_two_to_another_task, untouched, with_a_successor};
use crate::tui::testing::{Recording, Script};

const NOW: std::time::Duration = std::time::Duration::ZERO;

fn ctx() -> Ctx {
    Ctx::new(crate::theme::load("nord", None), Caps::PLAIN)
}

fn open(be: &mut Backend) -> tui::dashboard::App {
    let (data, _) = marked_data(be, 7).unwrap();
    tui::dashboard::App::new(data, dashboard_panels(), 7, false)
}

/// Run `keys` until the script ends, which leaves the screen as the last key
/// left it.
fn drive(be: &mut Backend, app: &mut tui::dashboard::App, mut keys: Script) {
    let mut term = ratatui::Terminal::new(Recording::new(80, 24)).unwrap();
    let end = dashboard_session(&mut term, &mut keys, be, &ctx(), app, None, &mut None);
    assert!(end.is_err(), "the dashboard closed: {end:?}");
    assert_eq!(keys.remaining(), 0);
}

fn text_of(app: &tui::dashboard::App) -> String {
    let ctx = ctx();
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
    term.draw(|f| tui::dashboard::render(app, &ctx.theme, &ctx.caps, f))
        .unwrap();
    let buf = term.backend().buffer().clone();
    (0..24)
        .map(|y| (0..80).map(|x| buf[(x, y)].symbol()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

/// Task #180: `enter` asked the store for the number on the row, so when that
/// number had passed to another task the dashboard showed the other one.
#[test]
fn a_number_that_passed_to_another_task_does_not_open_that_task() {
    let mut be = with_a_successor();
    let mut app = open(&mut be);
    hand_two_to_another_task(&mut be);
    drive(&mut be, &mut app, Script::new().key(NOW, KeyCode::Enter));
    let text = text_of(&app);
    assert!(!text.contains("wipe the disk"), "{text}");
    assert!(
        text.contains("#2 no longer exists; nothing opened"),
        "{text}"
    );
    untouched(&mut be);
}

/// Task #180: the cursor remembered the number too, so a refresh moved it to
/// whatever task holds that number now.
#[test]
fn a_refresh_does_not_move_the_cursor_to_the_number_s_new_task() {
    let mut be = with_a_successor();
    let mut app = open(&mut be);
    drive(&mut be, &mut app, Script::new().ch('g'));
    assert!(text_of(&app).contains("> #2"), "{}", text_of(&app));
    hand_two_to_another_task(&mut be);
    drive(&mut be, &mut app, Script::new().ch('r'));
    let text = text_of(&app);
    assert!(text.contains("wipe the disk"), "{text}");
    assert!(text.contains("> #1"), "{text}");
}
