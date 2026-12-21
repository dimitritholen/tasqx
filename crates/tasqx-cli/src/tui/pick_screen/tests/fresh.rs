//! Review of tasks #69 and #180: what `pick` offers, refuses and reports goes
//! by the freshest answer it has for the task, and by the task's UUID.

use ratatui::crossterm::event::KeyCode::{Enter, Esc};
use serde_json::json;

use super::super::{open_pick, pick_loop};
use crate::backend::Backend;
use crate::tui;
use crate::tui::testing::harbor::{call, harbor, plain, rows_of};
use crate::tui::testing::{Recording, Script};

const NOW: std::time::Duration = std::time::Duration::ZERO;

/// `pick` over the harbor queue with the ferry task, #3, selected.
fn on_the_ferry(be: &mut Backend) -> tui::pick::App {
    let mut app = open_pick(be, &plain(), &[], None, crate::clock::now()).unwrap();
    let find = "ferry".chars().fold(Script::new().ch('/'), Script::ch);
    // #5 matches first.
    drive(be, &mut app, find.key(NOW, Enter).ch('j'));
    assert_eq!(app.selected().unwrap().short_id, 3);
    app
}

/// Run `keys` until the script ends, and give the rows at 80x24.
fn drive(be: &mut Backend, app: &mut tui::pick::App, mut keys: Script) -> Vec<String> {
    let mut term = ratatui::Terminal::new(Recording::new(80, 24)).unwrap();
    let end = pick_loop(&mut term, &mut keys, be, app);
    assert!(end.is_err(), "the screen closed: {end:?}");
    let mut shown = ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
    shown.draw(|f| tui::pick::render(app, f)).unwrap();
    rows_of(shown.backend().buffer())
}

fn status(be: &mut Backend, n: i64) -> String {
    call(be, "task.get", json!({ "ref": n }))["status"]
        .as_str()
        .unwrap()
        .to_string()
}

/// What another process does to the store while `pick` is open.
type Change = fn(&mut Backend);

/// Done or claimed by another holder after the list was read: the text read
/// on `enter` says so, the strip does not offer `s`, and `s` says why and
/// stays, the running task untouched.
#[test]
fn a_task_that_can_no_longer_start_is_not_offered_once_read() {
    let elsewhere: [(&str, Change); 2] = [
        ("is done", |be| {
            call(be, "task.done", json!({ "ref": 3 }));
        }),
        ("is claimed by elsewhere", |be| {
            call(be, "task.claim", json!({ "ref": 3, "actor": "elsewhere" }));
        }),
    ];
    for (said, change) in elsewhere {
        let mut be = harbor();
        call(&mut be, "task.start", json!({ "ref": 1 }));
        let mut app = on_the_ferry(&mut be);
        change(&mut be);
        let read = drive(&mut be, &mut app, Script::new().key(NOW, Enter));
        let text = read.join("\n");
        assert!(!read[23].contains("s start"), "{text}");
        let after = drive(&mut be, &mut app, Script::new().ch('s'));
        let text = after.join("\n");
        assert!(after[23].contains(&format!("#3 {said}")), "{text}");
        assert_eq!(status(&mut be, 1), "active", "{text}");
    }
}

/// Done while the text was open: `s` reads the task before it writes, puts
/// that answer on the screen and starts nothing.
#[test]
fn a_task_done_while_it_was_open_is_refused_on_the_screen() {
    let mut be = harbor();
    call(&mut be, "task.start", json!({ "ref": 1 }));
    let mut app = on_the_ferry(&mut be);
    let read = drive(&mut be, &mut app, Script::new().key(NOW, Enter));
    assert!(read[23].contains("s start"), "{}", read.join("\n"));
    call(&mut be, "task.done", json!({ "ref": 3 }));
    let after = drive(&mut be, &mut app, Script::new().ch('s'));
    let text = after.join("\n");
    assert!(after[23].contains("#3 is done"), "{text}");
    assert!(text.contains("Done  /  harbor"), "{text}");
    assert_eq!(status(&mut be, 1), "active", "{text}");
}

/// Review round 2: `s` decides on the read it makes before the write, not
/// on the answer the text was drawn from. A task done or claimed elsewhere
/// and then undone or released while the text is open starts.
#[test]
fn a_task_that_can_start_again_starts_on_s() {
    let elsewhere: [(Change, Change); 2] = [
        (
            |be| {
                call(be, "task.done", json!({ "ref": 3 }));
            },
            |be| {
                call(be, "event.revert", json!({}));
            },
        ),
        (
            |be| {
                call(be, "task.claim", json!({ "ref": 3, "actor": "elsewhere" }));
            },
            |be| {
                call(
                    be,
                    "task.release",
                    json!({ "ref": 3, "actor": "elsewhere" }),
                );
            },
        ),
    ];
    for (away, back) in elsewhere {
        let mut be = harbor();
        call(&mut be, "task.start", json!({ "ref": 1 }));
        let mut app = on_the_ferry(&mut be);
        away(&mut be);
        let read = drive(&mut be, &mut app, Script::new().key(NOW, Enter));
        assert!(!read[23].contains("s start"), "{}", read.join("\n"));
        back(&mut be);
        assert_eq!(status(&mut be, 3), "pending");
        let mut term = ratatui::Terminal::new(Recording::new(80, 24)).unwrap();
        let mut keys = Script::new().ch('s');
        let chosen = pick_loop(&mut term, &mut keys, &mut be, &mut app).unwrap();
        assert_eq!(chosen.map(|c| c.short_id), Some(3));
    }
}

/// Review round 2: once `s` has found a task that cannot start, the strip
/// stops offering it, also after the cursor left the row and came back, and
/// after the text was closed.
#[test]
fn a_refused_start_is_not_offered_again() {
    let mut be = harbor();
    let mut app = on_the_ferry(&mut be);
    call(&mut be, "task.done", json!({ "ref": 3 }));
    let refused = drive(&mut be, &mut app, Script::new().ch('s'));
    assert!(refused[23].contains("#3 is done"), "{}", refused.join("\n"));
    let back = drive(&mut be, &mut app, Script::new().ch('k').ch('j'));
    assert!(!back[23].contains("s start"), "{}", back.join("\n"));
    let closed = drive(
        &mut be,
        &mut app,
        Script::new().key(NOW, Enter).key(NOW, Esc),
    );
    assert!(!closed[23].contains("s start"), "{}", closed.join("\n"));
}

/// Review round 2: a reader at the end of a text that `s` reads again, and
/// that grew meanwhile, is still at its end.
#[test]
fn a_text_read_again_by_s_keeps_the_reader_at_its_end() {
    let mut be = harbor();
    let mut app = open_pick(&mut be, &plain(), &[], None, crate::clock::now()).unwrap();
    let find = "departure boards"
        .chars()
        .fold(Script::new().ch('/'), Script::ch);
    let at_end = drive(
        &mut be,
        &mut app,
        find.key(NOW, Enter).key(NOW, Enter).ch('G'),
    );
    assert!(at_end.join("\n").contains("rev "), "{}", at_end.join("\n"));
    let long = "The night boat keeps its own fares. ".repeat(40);
    call(&mut be, "annotation.add", json!({ "ref": 6, "body": long }));
    call(&mut be, "task.done", json!({ "ref": 6 }));
    let after = drive(&mut be, &mut app, Script::new().ch('s'));
    let text = after.join("\n");
    assert!(after[23].contains("#6 is done"), "{text}");
    assert!(text.contains("rev "), "{text}");
}
