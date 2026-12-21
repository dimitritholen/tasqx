//! The notes browser's loop over a real store: what `x` and its answer remove.

use super::*;
use crate::tui::testing::{Recording, Script};
use ratatui::crossterm::event::KeyCode;
use std::time::Duration;

/// Review round 1: under the floor the browser shows only the warning, and
/// `a` there archived the note under the hidden cursor. Every key but the
/// way out does nothing until the window is big enough again.
#[test]
fn under_the_floor_a_hidden_a_archives_nothing() {
    let mut be = Backend::Local(tasqx_core::Engine::open_in_memory().expect("store"));
    be.call("note.add", &json!({ "body": "keep me" })).unwrap();
    let ctx = Ctx::new(crate::theme::load("nord", None), crate::theme::Caps::PLAIN);
    let mut term = ratatui::Terminal::new(Recording::new(39, 11)).unwrap();
    let mut input = Script::new().ch('a').ch('q');
    notes_on(&mut term, &mut input, &mut be, &ctx, Filter::default())
        .expect("terminal")
        .expect("store");
    let open = be.call("note.list", &json!({ "status": "open" })).unwrap();
    assert_eq!(
        open["notes"].as_array().map(Vec::len),
        Some(1),
        "a hidden a archived the note"
    );
    assert_eq!(input.remaining(), 0);
}

/// A store with three notes, and the numbers of the notes it holds.
fn three() -> Backend {
    let mut be = Backend::Local(tasqx_core::Engine::open_in_memory().expect("store"));
    seed(&mut be);
    be
}

fn seed(be: &mut Backend) {
    for body in ["first", "second", "third"] {
        be.call("note.add", &json!({ "body": body })).unwrap();
    }
}

fn left(be: &mut Backend) -> Vec<i64> {
    let page = be.call("note.list", &json!({ "status": "all" })).unwrap();
    let mut ids: Vec<i64> = page["notes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n["short_id"].as_i64().unwrap())
        .collect();
    ids.sort_unstable();
    ids
}

/// The browser over `be`, and the keys pressed on it.
fn press(be: &mut Backend, input: &mut dyn tui::Input) {
    let ctx = Ctx::new(crate::theme::load("nord", None), crate::theme::Caps::PLAIN);
    let mut term = ratatui::Terminal::new(Recording::new(80, 24)).unwrap();
    notes_on(&mut term, input, be, &ctx, Filter::default())
        .expect("terminal")
        .expect("store");
}

/// Long enough for a person to have read the question.
const READ: Duration = Duration::from_millis(400);

/// Task #75, against a store: `x` and then a plain `y` take exactly the
/// note shown, from the inbox and from the reader, which goes back to the
/// list.
#[test]
fn x_then_y_removes_exactly_the_note_shown() {
    for open in [false, true] {
        let mut input = Script::new().ch('j');
        if open {
            input = input.key(Duration::ZERO, KeyCode::Enter);
        }
        let mut input = input.ch('x').key(READ, KeyCode::Char('y')).ch('q');
        let mut be = three();
        press(&mut be, &mut input);
        assert_eq!(left(&mut be), [1, 3]);
        assert_eq!(input.remaining(), 0);
    }
}

/// Every other key keeps the note, and a second `y` finds no question.
#[test]
fn any_other_answer_removes_nothing() {
    let ch = KeyCode::Char;
    for no in [
        ch('n'),
        ch('Y'),
        ch('x'),
        ch('j'),
        ch('q'),
        ch('a'),
        KeyCode::Esc,
        KeyCode::Enter,
        KeyCode::Down,
    ] {
        let mut be = three();
        let input = Script::new().ch('j').ch('x').key(READ, no);
        press(&mut be, &mut input.ch('y').ch('q'));
        assert_eq!(left(&mut be), [1, 2, 3], "{no:?}");
    }
}

/// Text that arrives as keys, pasted or typed ahead, holds no answer: what
/// came before the question was on screen is dropped. One write of `xyxy`
/// used to remove two notes.
#[test]
fn a_burst_of_keys_answers_no_question() {
    let mut be = three();
    let burst = Script::new().ch('x').ch('y').ch('x').ch('y');
    // Slower than a paste, but nobody reads a question in this time.
    let burst = burst.key(Duration::from_millis(30), KeyCode::Char('y'));
    let mut input = burst
        .key(READ, KeyCode::Char('n'))
        .key(READ, KeyCode::Char('q'));
    press(&mut be, &mut input);
    assert_eq!(left(&mut be), [1, 2, 3]);
    assert_eq!(input.remaining(), 0);
}

/// `y` pressed at each of `waits` (ms) after the event before it, never let
/// go; with `made_up`, by a terminal that reports a release behind every press.
fn hold(mut script: Script, waits: &[u64], made_up: bool) -> Script {
    let y = KeyCode::Char('y');
    for &wait in waits {
        script = script.key(Duration::from_millis(wait), y);
        if made_up {
            script = script.up(Duration::ZERO, y);
        }
    }
    script
}

/// The notes left after `input`, which declines whatever is still asked.
fn after(input: Script) -> Vec<i64> {
    let mut be = three();
    let mut input = input
        .key(READ, KeyCode::Char('n'))
        .key(READ, KeyCode::Char('q'));
    press(&mut be, &mut input);
    assert_eq!(input.remaining(), 0);
    left(&mut be)
}

const EVERY: [(&str, bool, bool); 3] = [
    ("Windows", true, false),
    ("releases made up", false, true),
    ("no releases", false, false),
];

fn on(windows: bool) -> Script {
    let mut script = Script::new();
    script.windows_console = windows;
    script
}

/// Second review, blocker: a held `y` repeats into the question as one press
/// after another. It removes nothing until it was let go, whether it was down
/// before `x` or went down before the question could be read.
#[test]
fn a_held_y_removes_nothing() {
    for gap in [40, 170, 360, 550] {
        // Only where releases are reported: a keyboard repeats the last key
        // pressed, so elsewhere no `y` comes behind `x` without a finger.
        let held = hold(on(true), &[0, 500, 33], false).ch('x');
        let held = hold(held, &[gap, gap, gap], false);
        assert_eq!(after(held), [1, 2, 3], "before x, {gap} ms");
        for (what, windows, made_up) in EVERY {
            let late = hold(on(windows).ch('x'), &[0, 250, gap, gap], made_up);
            assert_eq!(after(late), [1, 2, 3], "before the frame, {what}, {gap} ms");
        }
    }
}

/// A `y` of the reader's own still removes: the first one, and on every kind
/// of terminal one that follows a held one after it was let go.
#[test]
fn a_deliberate_y_removes_the_note() {
    for (what, windows, made_up) in EVERY {
        for wait in [50, 320] {
            let first = hold(on(windows).ch('x'), &[wait], made_up);
            assert_eq!(after(first), [1, 2], "{what}, {wait} ms");
        }
    }
    let held = |windows, made_up| hold(on(windows).ch('x'), &[0, 500, 33], made_up);
    let y = KeyCode::Char('y');
    let again = held(true, false).up(Duration::from_millis(60), y);
    assert_eq!(after(hold(again, &[80], false)), [1, 2], "let go");
    // Nothing says it was let go here, so a pause does (D320).
    for made_up in [false, true] {
        let again = hold(held(false, made_up), &[700], made_up);
        assert_eq!(after(again), [1, 2], "after a pause, made up: {made_up}");
    }
}

/// The question stays under a held `y`, and says why it is not answered.
#[test]
fn a_refused_y_says_to_let_go_of_it() {
    let mut be = three();
    let ctx = Ctx::new(crate::theme::load("nord", None), crate::theme::Caps::PLAIN);
    let mut term = ratatui::Terminal::new(Recording::new(80, 24)).unwrap();
    let notes = read_notes(&mut be, None).unwrap();
    let mut app = tui::notes::App::new(notes, Filter::default(), false);
    let mut held = hold(on(true).ch('x'), &[0, 500], false);
    // Left by the end of the script, so what the last key did stands.
    notes_loop(&mut term, &mut held, &mut be, &ctx, &mut app, None).expect_err("it closed");
    assert!(app.is_asking());
    let frame = tui::list::draw(80, 24, |th, caps, f| tui::notes::render(&app, th, caps, f));
    let want = ["Remove note #3 for good?", tui::keys::STILL_HELD].map(String::from);
    assert!(tui::shows(&frame, &want));
}

/// Holding `x` asks once: its repeats do not decline their own question.
#[test]
fn a_held_x_asks_once() {
    let mut held = on(true);
    // An even number: were each one taken, the last would close it.
    for _ in 0..4 {
        held = held.key(Duration::from_millis(400), KeyCode::Char('x'));
    }
    assert_eq!(after(held.tap(READ, KeyCode::Char('y'))), [1, 2]);
}

/// Keys with something done to the store just before the last but one: by
/// then the question is on screen, and that key is the `y`.
struct Meanwhile<F: FnMut()> {
    keys: Script,
    act: Option<F>,
}

impl<F: FnMut()> tui::Input for Meanwhile<F> {
    fn next(
        &mut self,
        timeout: Option<Duration>,
    ) -> std::io::Result<Option<ratatui::crossterm::event::Event>> {
        if timeout.is_none() && self.keys.remaining() == 2 {
            if let Some(mut act) = self.act.take() {
                act();
            }
        }
        self.keys.next(timeout)
    }

    fn now(&self) -> std::time::Instant {
        self.keys.now()
    }
}

/// Another client changes the note while its question is on screen: an
/// edit, and an import that brings other words under the same `_rev`,
/// which no revision check can see. The words the reader saw are not
/// there any more, so nothing is removed.
#[test]
fn a_note_whose_words_changed_under_the_question_is_not_removed() {
    for import in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tasks.db");
        let open = || Backend::Local(tasqx_core::Engine::open(path.to_str().unwrap()).unwrap());
        let mut be = open();
        seed(&mut be);
        let mut other = open();
        let act = || {
            if import {
                let mut all = other.call("store.export", &json!({})).unwrap();
                let notes = all["notes"].as_array_mut().unwrap();
                let second = notes.iter_mut().find(|n| n["short_id"] == 2).unwrap();
                second["body"] = json!("other words, same rev");
                other.call("store.import", &all).unwrap();
            } else {
                let edit = json!({ "id": 2, "body": "edited" });
                other.call("note.update", &edit).unwrap();
            }
        };
        let keys = Script::new().ch('j').ch('x').key(READ, KeyCode::Char('y'));
        let mut input = Meanwhile {
            keys: keys.ch('q'),
            act: Some(act),
        };
        press(&mut be, &mut input);
        assert!(input.act.is_none(), "the store never changed");
        assert_eq!(left(&mut be), [1, 2, 3], "import: {import}");
        let held = be.call("note.get", &json!({ "id": 2 })).unwrap();
        assert_ne!(held["body"], "second");
    }
}
