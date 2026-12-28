//! Task #741: `pick` reads its list again when the store changed, as the
//! dashboard does, and stays on the task it was on.

use std::time::Duration;

use ratatui::crossterm::event::KeyCode::{self, Char, Enter};
use serde_json::json;

use super::super::{open_pick, pick_loop};
use crate::backend::Backend;
use crate::tui;
use crate::tui::testing::harbor::{call, harbor, plain, rows_of};
use crate::tui::testing::{Recording, Script};

/// Past one tick, so the key that follows meets the list as it is now.
const TICK: Duration = Duration::from_secs(6);

/// `pick` over the harbor queue after `keys`.
fn opened(be: &mut Backend, keys: &[KeyCode]) -> tui::pick::App {
    let mut app = open_pick(be, &plain(), &[], None, crate::clock::now()).unwrap();
    let script = |s: Script, k: &KeyCode| s.key(Duration::ZERO, *k);
    drive(be, &mut app, keys.iter().fold(Script::new(), script));
    app
}

/// Run `keys` until the script ends, and give the screen at 80x24.
fn drive(be: &mut Backend, app: &mut tui::pick::App, mut keys: Script) -> String {
    let mut term = ratatui::Terminal::new(Recording::new(80, 24)).unwrap();
    let end = pick_loop(&mut term, &mut keys, be, app);
    assert!(end.is_err(), "the screen closed: {end:?}");
    let mut shown = ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
    shown.draw(|f| tui::pick::render(app, f)).unwrap();
    rows_of(shown.backend().buffer()).join("\n")
}

/// The screen one tick later, after a key that does nothing.
fn after_a_tick(be: &mut Backend, app: &mut tui::pick::App) -> String {
    let resize = ratatui::crossterm::event::Event::Resize(80, 24);
    drive(be, app, Script::new().event(TICK, resize))
}

#[test]
fn a_change_from_outside_shows_and_the_selection_stays_on_its_task() {
    let mut be = harbor();
    let mut app = opened(&mut be, &[Char('j'), Char('j')]);
    let on = app.selected().unwrap().short_id;
    let first = app.rows()[0].short_id;
    assert_ne!(on, first);
    call(&mut be, "task.done", json!({ "ref": first }));
    call(
        &mut be,
        "task.modify",
        json!({ "ref": on, "set": { "title": "Paint the buoys" } }),
    );
    call(
        &mut be,
        "task.add",
        json!({ "title": "Oil the winch", "project": "harbor" }),
    );

    let shown = after_a_tick(&mut be, &mut app);
    assert!(shown.contains("Paint the buoys"), "{shown}");
    assert!(app.rows().iter().any(|r| r.title == "Oil the winch"));
    assert!(app.rows().iter().all(|r| r.short_id != first), "{shown}");
    assert_eq!(app.selected().unwrap().short_id, on, "{shown}");
}

/// The row that takes its place is another task: that is said before a key
/// can act on it.
#[test]
fn a_selected_task_that_left_the_list_is_named() {
    for keys in [&[Char('j')][..], &[Char('j'), Enter]] {
        let mut be = harbor();
        let mut app = opened(&mut be, keys);
        let on = app.selected().unwrap().short_id;
        call(&mut be, "task.done", json!({ "ref": on }));
        let shown = after_a_tick(&mut be, &mut app);
        assert!(
            shown.contains(&format!("#{on} is no longer in this list")),
            "{shown}"
        );
        assert_eq!(app.mode(), tui::list::Mode::List);
        assert_eq!(app.cursor(), 1, "{shown}");
    }
}

/// An open task is read again too, and a typed search still holds.
#[test]
fn an_open_task_and_a_search_live_through_a_refresh() {
    let mut be = harbor();
    let mut app = opened(
        &mut be,
        &[Char('/'), Char('f'), Char('e'), Char('r'), Enter, Enter],
    );
    let (on, listed) = (app.selected().unwrap().short_id, app.matches().len());
    assert!(listed < app.rows().len());
    call(
        &mut be,
        "annotation.add",
        json!({ "ref": on, "body": "Seen at dawn." }),
    );
    let shown = after_a_tick(&mut be, &mut app);
    assert!(shown.contains("Seen at dawn."), "{shown}");
    assert_eq!(app.matches().len(), listed);
    assert_eq!(app.selected().unwrap().short_id, on);
}

/// The wait for a key is cut in ticks: the chooser must still see one long
/// wait, or it takes a fresh Enter for a held one and does nothing (D320).
#[test]
fn an_enter_after_a_tick_is_a_fresh_press() {
    let mut be = harbor();
    let mut app = open_pick(&mut be, &plain(), &[], None, crate::clock::now())
        .unwrap()
        .choosing(None);
    let mut term = ratatui::Terminal::new(Recording::new(80, 24)).unwrap();
    let mut keys = Script::new().key(Duration::from_millis(5_100), Enter);
    let chosen = pick_loop(&mut term, &mut keys, &mut be, &mut app).expect("a fresh Enter");
    assert_eq!(chosen.unwrap().short_id, app.rows()[0].short_id);
}

/// `work`'s chooser offers what a launch can claim, also after a refresh: a
/// task that somebody started in the meantime is not one of them.
#[test]
fn the_chooser_still_offers_only_what_it_can_launch() {
    let mut be = harbor();
    let mut app = open_pick(&mut be, &plain(), &[], None, crate::clock::now())
        .unwrap()
        .choosing(None);
    let taken = app.rows()[1].short_id;
    call(&mut be, "task.start", json!({ "ref": taken }));
    let shown = after_a_tick(&mut be, &mut app);
    assert!(app.rows().iter().all(|r| r.short_id != taken), "{shown}");
}
