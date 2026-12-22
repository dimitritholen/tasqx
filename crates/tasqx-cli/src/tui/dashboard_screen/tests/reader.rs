//! The task `enter` opens: under its own row, by its UUID, read only.

use std::time::Duration;

use ratatui::crossterm::event::KeyCode::{self, Enter, Esc};
use serde_json::json;

use super::dashboard_session;
use crate::backend::Backend;
use crate::tui;
use crate::tui::dashboard_screen::data::marked_data;
use crate::tui::dashboard_screen::options::dashboard_panels;
use crate::tui::pick_screen::tests::{
    hand_two_to_another_task, renumber, untouched, with_a_successor,
};
use crate::tui::testing::harbor::{call, events, harbor, plain, row_with, rows_of, LAST_WORDS};
use crate::tui::testing::{Recording, Script};

const NOW: Duration = Duration::ZERO;

fn open(be: &mut Backend) -> tui::dashboard::App {
    let (data, _) = marked_data(be, 7).unwrap();
    tui::dashboard::App::new(data, dashboard_panels(), 7, false)
}

/// Run `keys` until the script ends, which leaves the screen as the last key
/// left it.
fn drive(be: &mut Backend, app: &mut tui::dashboard::App, mut keys: Script) {
    let mut term = ratatui::Terminal::new(Recording::new(80, 24)).unwrap();
    let (ctx, mark) = (plain(), marked_data(be, 7).unwrap().1);
    let end = dashboard_session(&mut term, &mut keys, be, &ctx, app, mark, &mut None);
    assert!(end.is_err(), "the dashboard closed: {end:?}");
    assert_eq!(keys.remaining(), 0);
}

/// The screen at 80x24, a row a line.
fn rows(app: &tui::dashboard::App) -> Vec<String> {
    let ctx = plain();
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
    term.draw(|f| tui::dashboard::render(app, &ctx.theme, &ctx.caps, f))
        .unwrap();
    rows_of(term.backend().buffer())
}

fn text_of(app: &tui::dashboard::App) -> String {
    rows(app).join("\n")
}

/// The row the cursor is on.
fn marked(rows: &[String]) -> usize {
    row_with(rows, "|> #")
}

/// Task #68: the text opens under the row, which stays where it was; the
/// neighbours above it stay too; and what decides comes before the dates.
#[test]
fn enter_opens_the_task_under_its_row_and_esc_puts_the_list_back() {
    let mut be = harbor();
    let mut app = open(&mut be);
    drive(&mut be, &mut app, Script::new().ch('j').ch('j'));
    let before = rows(&app);
    let row = marked(&before);
    assert!(before[row].contains("#3"), "{}", before.join("\n"));

    drive(&mut be, &mut app, Script::new().key(NOW, Enter));
    let read = rows(&app);
    let text = read.join("\n");
    assert_eq!(read[..=row], before[..=row], "the row moved:\n{text}");
    assert_eq!(text.matches("Keep the last ferry").count(), 1, "{text}");
    let at = |words: &str| row_with(&read, words);
    let order = [
        at("Pending  /  harbor"),
        at("Latest annotation"),
        at("airplane mode"),
        at("Annotation 1"),
        at("per pier, not per route"),
    ];
    assert!(row < order[0] && order.is_sorted(), "{order:?}\n{text}");
    assert!(read[order[0]].contains("2h estimate"), "{text}");
    assert!(!read[order[0]].contains("created"), "{text}");

    drive(&mut be, &mut app, Script::new().key(NOW, Esc));
    assert_eq!(rows(&app), before);
}

/// Task #68: on the last row the list moves up as far as the text needs, and
/// back when it closes.
#[test]
fn the_last_task_is_read_whole_and_the_list_comes_back() {
    let mut be = harbor();
    let mut app = open(&mut be);
    drive(&mut be, &mut app, Script::new().ch('G'));
    let before = rows(&app);
    drive(&mut be, &mut app, Script::new().key(NOW, Enter));
    let read = rows(&app);
    let text = read.join("\n");
    let title = row_with(&read, "Replace the clock in the waiting room");
    assert!(title < row_with(&read, "spare clock"), "{text}");
    assert!(title > row_with(&read, "Update the emergency"), "{text}");
    drive(&mut be, &mut app, Script::new().key(NOW, Esc));
    assert_eq!(rows(&app), before);
}

/// Task #68: every line of a long note is reached by scrolling, the strip says
/// which key does it, and the task's own row stays in sight.
#[test]
fn a_long_note_is_read_to_its_last_word() {
    let mut be = harbor();
    let mut app = open(&mut be);
    // The three `M` tasks after the three `H`: #6 is the sixth.
    drive(
        &mut be,
        &mut app,
        "jjjjj".chars().fold(Script::new(), Script::ch),
    );
    let row = marked(&rows(&app));
    drive(&mut be, &mut app, Script::new().key(NOW, Enter));
    let first = rows(&app);
    let text = first.join("\n");
    assert!(first[row].contains("#6"), "{text}");
    assert!(!text.contains(LAST_WORDS), "the note fits: {text}");
    assert!(first[23].contains("j/k scroll"), "{text}");
    assert!(first[23].contains("esc back"), "{text}");
    assert!(first[23].contains("1-"), "no position: {text}");
    let mut seen = false;
    for _ in 0..60 {
        drive(&mut be, &mut app, Script::new().ch('j'));
        let now = rows(&app);
        assert!(now[row].contains("#6"), "{}", now.join("\n"));
        seen |= now.join("\n").contains(LAST_WORDS);
    }
    assert!(seen, "the end of the note was never on screen");
}

/// Task #68: the dashboard only reads. With a task open no key writes, and
/// none reaches the list behind it.
#[test]
fn an_open_task_on_the_dashboard_writes_nothing() {
    let mut be = harbor();
    let was = events(&mut be);
    let mut app = open(&mut be);
    drive(&mut be, &mut app, Script::new().key(NOW, Enter));
    let read = rows(&app);
    let keys = "sprRwlNxd1234567".chars().fold(Script::new(), Script::ch);
    drive(&mut be, &mut app, keys.key(NOW, Enter));
    assert_eq!(rows(&app), read);
    assert_eq!(events(&mut be), was);
}

/// Task #68 and #180: a refresh that moves the task takes its text along; the
/// text is never left behind under another one.
#[test]
fn a_refresh_moves_the_text_with_its_task() {
    let mut be = harbor();
    let mut app = open(&mut be);
    drive(
        &mut be,
        &mut app,
        Script::new().ch('j').ch('j').key(NOW, Enter),
    );
    call(
        &mut be,
        "task.modify",
        json!({ "ref": 3, "set": { "priority": "L" } }),
    );
    call(
        &mut be,
        "annotation.add",
        json!({ "ref": 3, "body": "Moved to next week." }),
    );
    drive_ticking(&mut be, &mut app);
    let read = rows(&app);
    let text = read.join("\n");
    assert!(read[marked(&read)].contains("#3"), "{text}");
    assert!(
        marked(&read) < row_with(&read, "Moved to next week."),
        "{text}"
    );
}

/// Task #68: a task that leaves the list closes its text, the row in its place
/// is selected and the strip says so, before a key can act on that row.
#[test]
fn a_task_that_leaves_the_list_closes_its_text_and_says_so() {
    let mut be = harbor();
    let mut app = open(&mut be);
    drive(
        &mut be,
        &mut app,
        Script::new().ch('j').ch('j').key(NOW, Enter),
    );
    call(&mut be, "task.done", json!({ "ref": 3 }));
    drive_ticking(&mut be, &mut app);
    let after = rows(&app);
    let text = after.join("\n");
    assert!(!text.contains("airplane mode"), "{text}");
    assert!(after[marked(&after)].contains("#4"), "{text}");
    assert!(after[23].contains("#3 is no longer in this list"), "{text}");
}

/// Let one refresh tick pass: a key six seconds on, which does nothing.
fn drive_ticking(be: &mut Backend, app: &mut tui::dashboard::App) {
    app.auto_refresh_on();
    let mut keys = Script::new().event(
        Duration::from_secs(6),
        ratatui::crossterm::event::Event::FocusGained,
    );
    let mut term = ratatui::Terminal::new(Recording::new(80, 24)).unwrap();
    let ctx = plain();
    let end = dashboard_session(&mut term, &mut keys, be, &ctx, app, None, &mut None);
    assert!(end.is_err(), "the dashboard closed: {end:?}");
}

/// Task #180: `enter` asked the store for the number on the row, so when that
/// number had passed to another task the dashboard showed the other one.
#[test]
fn a_number_that_passed_to_another_task_does_not_open_that_task() {
    let mut be = with_a_successor();
    let mut app = open(&mut be);
    hand_two_to_another_task(&mut be);
    drive(&mut be, &mut app, Script::new().key(NOW, Enter));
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

/// Review of #180: the open task is read again by its UUID, also when its
/// number moved on and another task took the old one, and what is said when
/// it goes names the number it had last.
#[test]
fn a_refresh_follows_the_open_task_to_its_new_number() {
    let mut be = harbor();
    let mut app = open(&mut be);
    drive(
        &mut be,
        &mut app,
        "jj".chars().fold(Script::new(), Script::ch),
    );
    drive(&mut be, &mut app, Script::new().key(NOW, Enter));
    renumber(&mut be, 3, 50);
    call(
        &mut be,
        "store.import",
        json!({ "tasks": [{
            "id": "0197f000-0000-7000-8000-000000000003",
            "short_id": 3,
            "title": "wipe the disk",
        }] }),
    );
    call(
        &mut be,
        "annotation.add",
        json!({ "ref": 50, "body": "Moved to the night boat." }),
    );
    drive_ticking(&mut be, &mut app);
    let text = text_of(&app);
    assert!(text.contains("Moved to the night boat."), "{text}");
    call(&mut be, "task.done", json!({ "ref": 50 }));
    drive_ticking(&mut be, &mut app);
    let rows = rows(&app);
    assert!(
        rows[23].contains("#50 is no longer in this list"),
        "{}",
        rows.join("\n")
    );
}

/// Open #6, the task with the long note.
fn on_the_long_note(be: &mut Backend) -> tui::dashboard::App {
    let mut app = open(be);
    drive(
        be,
        &mut app,
        "jjjjj".chars().fold(Script::new(), Script::ch),
    );
    drive(be, &mut app, Script::new().key(NOW, Enter));
    assert!(text_of(&app).contains("> #6"), "{}", text_of(&app));
    app
}

/// Review of #68: a refresh that leaves the text as long as it was keeps the
/// reader on the line they were on.
#[test]
fn a_refresh_keeps_the_reader_on_their_line() {
    let mut be = harbor();
    let mut app = on_the_long_note(&mut be);
    drive(
        &mut be,
        &mut app,
        "jjj".chars().fold(Script::new(), Script::ch),
    );
    assert_eq!(app.detail_scroll(), 3);
    call(
        &mut be,
        "task.modify",
        json!({ "ref": 6, "set": { "estimate": "3h" } }),
    );
    drive_ticking(&mut be, &mut app);
    assert!(text_of(&app).contains("3h"), "{}", text_of(&app));
    assert_eq!(app.detail_scroll(), 3, "{}", text_of(&app));
}

/// Review of #68: a text that grew short under the reader takes them to what
/// is left, and when it grows long again they are not sent back down to a
/// line they left without a key.
#[test]
fn a_text_that_shrinks_and_grows_again_keeps_no_stale_place() {
    let mut be = harbor();
    let mut app = on_the_long_note(&mut be);
    drive(&mut be, &mut app, Script::new().ch('G'));
    assert!(text_of(&app).contains(LAST_WORDS), "{}", text_of(&app));
    let six = call(&mut be, "task.get", json!({ "ref": 6 }));
    let note = six["annotations"][0]["id"].clone();
    let move_to = |be: &mut Backend, from: i64, to: i64| {
        let at = json!({ "ref": from, "annotation_id": note, "to": to });
        call(be, "annotation.move", at);
    };
    move_to(&mut be, 6, 14);
    drive_ticking(&mut be, &mut app);
    move_to(&mut be, 14, 6);
    drive_ticking(&mut be, &mut app);
    let text = text_of(&app);
    assert!(!text.contains(LAST_WORDS), "{text}");
    assert_eq!(app.detail_scroll(), 0, "{text}");
}

/// The screen redrawn at `w`x`h`, as a resize does.
fn resize(app: &tui::dashboard::App, w: u16, h: u16) {
    let ctx = plain();
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(w, h)).unwrap();
    term.draw(|f| tui::dashboard::render(app, &ctx.theme, &ctx.caps, f))
        .unwrap();
}

/// Task #233: each resize placed the reader from where the last one had
/// rounded them to, so eight round trips took line 9 to line 1.
#[test]
fn resizing_back_and_forth_never_moves_the_reader() {
    for keys in ["", "jjj", "jjjjjjjj", "G", "Gk"] {
        let mut be = harbor();
        let mut app = on_the_long_note(&mut be);
        resize(&app, 120, 24);
        for c in keys.chars() {
            app.on_key(KeyCode::Char(c).into());
        }
        resize(&app, 120, 24);
        let at = app.detail_scroll();
        for trip in 1..=8 {
            resize(&app, 56, 16);
            resize(&app, 120, 24);
            assert_eq!(app.detail_scroll(), at, "{keys:?}, round trip {trip}");
        }
    }
}

/// Task #233: a refresh between two resizes that brings the same text does not
/// make the rounded line the reader's own.
#[test]
fn a_refresh_between_resizes_keeps_the_line_the_reader_chose() {
    let mut be = harbor();
    let mut app = on_the_long_note(&mut be);
    resize(&app, 120, 24);
    for _ in 0..8 {
        app.on_key(KeyCode::Char('j').into());
    }
    let at = app.detail_scroll();
    let six = call(&mut be, "task.get", json!({ "ref": 6 }));
    for _ in 0..8 {
        resize(&app, 56, 16);
        app.reread(six.clone());
        resize(&app, 56, 16);
        resize(&app, 120, 24);
    }
    assert_eq!(app.detail_scroll(), at);
}

/// Task #262: a refresh that brings another text of as many lines is a new
/// text too. Read whole in a wide window it has no place to go back to in a
/// narrow one.
#[test]
fn a_changed_text_of_the_same_length_keeps_no_stale_place() {
    let mut be = harbor();
    let mut app = on_the_long_note(&mut be);
    resize(&app, 56, 16);
    for _ in 0..4 {
        app.on_key(KeyCode::Char('j').into());
    }
    resize(&app, 160, 60);
    assert_eq!(app.detail_scroll(), 0, "the text does not fit");
    let set = json!({ "ref": 6, "set": { "estimate": "3h" } });
    call(&mut be, "task.modify", set);
    app.reread(call(&mut be, "task.get", json!({ "ref": 6 })));
    resize(&app, 160, 60);
    resize(&app, 56, 16);
    assert_eq!(app.detail_scroll(), 0);
}

/// Task #262: what the clock alone changes is not another text, or a running
/// task would lose the reader's line at every refresh.
#[test]
fn a_running_clock_does_not_move_the_reader() {
    let mut be = harbor();
    let mut app = on_the_long_note(&mut be);
    let mut six = call(&mut be, "task.get", json!({ "ref": 6 }));
    six["tracked"] = json!("PT1M");
    app.reread(six.clone());
    resize(&app, 120, 24);
    for _ in 0..8 {
        app.on_key(KeyCode::Char('j').into());
    }
    let at = app.detail_scroll();
    for minute in 2..=9 {
        resize(&app, 56, 16);
        six["tracked"] = json!(format!("PT{minute}M"));
        app.reread(six.clone());
        resize(&app, 56, 16);
        resize(&app, 120, 24);
    }
    assert_eq!(app.detail_scroll(), at);
}
