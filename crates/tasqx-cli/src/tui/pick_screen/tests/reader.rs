//! The task `enter` opens in `pick`: under its own row, and `s` on it.

use ratatui::crossterm::event::KeyCode::{self, Enter, Esc};
use serde_json::json;

use super::super::{open_pick, pick_loop, Chosen};
use crate::backend::Backend;
use crate::tui;
use crate::tui::testing::harbor::{call, events, harbor, plain, row_with, rows_of};
use crate::tui::testing::{Recording, Script};

const NOW: std::time::Duration = std::time::Duration::ZERO;

fn open(be: &mut Backend) -> tui::pick::App {
    open_pick(be, &plain(), &[], None, crate::clock::now()).unwrap()
}

/// Run `keys` until the script ends, which leaves the screen as the last key
/// left it, and give its rows at 80x24.
fn drive(be: &mut Backend, app: &mut tui::pick::App, mut keys: Script) -> Vec<String> {
    let mut term = ratatui::Terminal::new(Recording::new(80, 24)).unwrap();
    let end = pick_loop(&mut term, &mut keys, be, app);
    assert!(end.is_err(), "the screen closed: {end:?}");
    assert_eq!(keys.remaining(), 0);
    let mut shown = ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
    shown.draw(|f| tui::pick::render(app, f)).unwrap();
    rows_of(shown.backend().buffer())
}

fn search(words: &str) -> Script {
    words
        .chars()
        .fold(Script::new().ch('/'), Script::ch)
        .key(NOW, Enter)
}

/// Task #68, the approved capture: the filtered ferry result is on the fifth
/// row of an 80x24 window, and stays there opened and closed.
#[test]
fn the_filtered_ferry_result_stays_on_row_five() {
    let mut be = harbor();
    let mut app = open(&mut be);
    let before = drive(&mut be, &mut app, search("ferry").ch('j'));
    let row = row_with(&before, "Keep the last ferry");
    assert_eq!(row + 1, 5, "{}", before.join("\n"));

    let read = drive(&mut be, &mut app, Script::new().key(NOW, Enter));
    let text = read.join("\n");
    assert_eq!(read[..=row], before[..=row], "{text}");
    assert_eq!(text.matches("Keep the last ferry").count(), 1, "{text}");
    assert!(row < row_with(&read, "Pending  /  harbor"), "{text}");
    assert!(read[0].contains("/ ferry"), "the query left: {text}");
    assert!(read[23].contains("s start"), "{text}");

    let after = drive(&mut be, &mut app, Script::new().key(NOW, Esc));
    assert_eq!(after, before);
}

/// Task #68: `s` starts the task that is open, and no other.
#[test]
fn s_starts_the_task_that_is_open_and_only_that_one() {
    let mut be = harbor();
    let was = events(&mut be);
    let mut app = open(&mut be);
    drive(
        &mut be,
        &mut app,
        Script::new().ch('j').ch('j').key(NOW, Enter),
    );
    assert_eq!(events(&mut be), was, "reading wrote to the store");
    let mut term = ratatui::Terminal::new(Recording::new(80, 24)).unwrap();
    let chosen = pick_loop(&mut term, &mut Script::new().ch('s'), &mut be, &mut app).unwrap();
    let three = call(&mut be, "task.get", json!({ "ref": 3 }));
    let id = three["id"].as_str().unwrap().to_string();
    assert_eq!(chosen, Some(Chosen { short_id: 3, id }));
}

/// Task #68: a task that is gone leaves the list with the key that found out,
/// and the row in its place is selected and acts only on the next key.
#[test]
fn a_task_that_is_gone_leaves_the_list_and_its_neighbour_is_selected() {
    let mut be = harbor();
    // #15 is done, which made #16: undoing that takes #16 back out.
    let daily = json!({ "title": "sweep the quay", "recurrence": "daily", "due": "2026-07-26" });
    call(&mut be, "task.add", daily);
    call(&mut be, "task.done", json!({ "ref": 15 }));
    let mut app = open(&mut be);
    let rows = drive(&mut be, &mut app, Script::new().ch('g'));
    let at = row_with(&rows, "sweep the quay");
    assert!(rows[at].starts_with(" > #16"), "{}", rows.join("\n"));
    call(&mut be, "event.revert", json!({}));
    let rows = drive(&mut be, &mut app, Script::new().ch('s'));
    let text = rows.join("\n");
    assert!(!text.contains("sweep the quay"), "{text}");
    assert!(rows[at].starts_with(" > #1 "), "{text}");
    assert!(
        rows[23].contains("#16 no longer exists; nothing started"),
        "{text}"
    );
}

/// Review of #68: the reader at the end of a long text stays at its end when
/// the terminal shrinks and the text wraps again, rather than landing on
/// whatever line has the old number.
#[test]
fn a_resize_keeps_the_reader_at_the_end_of_the_text() {
    let mut be = harbor();
    let mut app = open(&mut be);
    let keys = search("departure boards").key(NOW, Enter).ch('G');
    let mut term = ratatui::Terminal::new(Recording::new(56, 16)).unwrap();
    assert!(pick_loop(&mut term, &mut { keys }, &mut be, &mut app).is_err());
    // The text ends on its revision, under the dates.
    let end = |text: &str| text.contains("rev ");
    assert!(
        end(&super::text_of(&app, 56, 16)),
        "{}",
        super::text_of(&app, 56, 16)
    );
    app.observe(41, 12);
    let text = super::text_of(&app, 41, 12);
    assert!(end(&text), "{text}");
}

/// Task #233: each resize placed the reader from where the last one had
/// rounded them to, so eight round trips took line 9 to line 1.
#[test]
fn resizing_back_and_forth_never_moves_the_reader() {
    for keys in ["", "jjj", "jjjjjjjj", "G", "Gk"] {
        let mut be = harbor();
        let mut app = open(&mut be);
        drive(
            &mut be,
            &mut app,
            search("departure boards").key(NOW, Enter),
        );
        app.observe(120, 24);
        for c in keys.chars() {
            app.on_key(KeyCode::Char(c).into());
        }
        let before = super::text_of(&app, 120, 24);
        let six = call(&mut be, "task.get", json!({ "ref": 6 }));
        let id = six["id"].as_str().unwrap();
        for trip in 1..=8 {
            app.observe(56, 16);
            // Reading the same text again is not the reader moving either.
            app.set_detail(id, Ok(six.clone()));
            app.observe(120, 24);
            let now = super::text_of(&app, 120, 24);
            assert_eq!(now, before, "{keys:?}, round trip {trip}");
        }
    }
}

/// Task #262: another text of as many lines is a new text too. Read whole in a
/// wide window it has no place to go back to in a narrow one.
#[test]
fn a_changed_text_of_the_same_length_keeps_no_stale_place() {
    let mut be = harbor();
    let mut app = open(&mut be);
    let keys = search("departure boards").key(NOW, Enter);
    drive(&mut be, &mut app, keys);
    let mut six = call(&mut be, "task.get", json!({ "ref": 6 }));
    let id = six["id"].as_str().unwrap().to_string();
    let top = {
        app.observe(56, 16);
        super::text_of(&app, 56, 16)
    };
    for _ in 0..4 {
        app.on_key(KeyCode::Char('j').into());
    }
    assert_ne!(super::text_of(&app, 56, 16), top);
    app.observe(160, 60);
    six["estimate"] = json!("PT3H");
    app.set_detail(&id, Ok(six));
    app.observe(56, 16);
    let now = super::text_of(&app, 56, 16);
    assert!(now.contains("3h estimate"), "not back at the top:\n{now}");
}
