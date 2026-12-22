//! `tasqx sync` names the quick-capture notes that got another number on this
//! machine (task #251): two scratch stores that each made a note 1.

use serde_json::{json, Value};

use crate::held::{HeldSync, Hold};
use crate::world::{Machine, World};

/// Two set-up machines with one note each, both note 1, the first of them
/// already on the remote.
fn both_have_note_one<'w>(world: &'w World) -> (Machine<'w>, Machine<'w>) {
    let (a, b) = (world.machine("a"), world.machine("b"));
    for (machine, text) in [(&a, "Call the dentist\nbefore noon"), (&b, "Buy milk")] {
        machine.set_up();
        machine.ok(&["note", text]);
    }
    a.ok(&["sync"]);
    (a, b)
}

const NOTE: &str =
    "note: renumbered: note #1 is taken here, so note \"Call the dentist\" is now note #2";

#[test]
fn sync_names_a_note_that_got_another_number_and_the_status_keeps_it() {
    let world = World::new("notes-text");
    let (_a, b) = both_have_note_one(&world);
    let out = b.ok(&["sync"]);
    assert_eq!(out.lines().skip(1).collect::<Vec<_>>(), [NOTE], "{out}");
    let quiet = b.ok(&["sync"]);
    assert_eq!(quiet.lines().count(), 1, "said once: {quiet}");

    let status = b.ok(&["sync", "--status"]);
    let when = "note: the last sync that changed numbers here: today";
    assert_eq!(status.lines().skip(1).collect::<Vec<_>>(), [when, NOTE]);
    let file = std::fs::read_to_string(b.state_file()).unwrap();
    assert!(!file.contains("dentist"), "text outside the store: {file}");
}

#[test]
fn json_holds_the_note_with_both_numbers_and_its_first_words() {
    let world = World::new("notes-json");
    let (_a, b) = both_have_note_one(&world);
    let out = b.json(&["sync"]);
    let id = b.json(&["note", "2"])["id"].clone();
    let moved = json!([{"id": id, "from": 1, "to": 2, "text": "Call the dentist"}]);
    assert_eq!(out["notes_renumbered"], moved, "{out}");
    assert_eq!(out.get("renumbered"), None, "no task moved: {out}");
    let status = b.json(&["sync", "--status"]);
    assert_eq!(status["notes_renumbered"], moved, "{status}");
}

#[test]
fn notes_that_keep_their_numbers_are_not_mentioned() {
    let world = World::new("notes-none");
    let (a, b) = (world.machine("a"), world.machine("b"));
    a.set_up();
    b.set_up();
    a.ok(&["note", "Buy milk"]);
    a.ok(&["sync"]);
    let out = b.json(&["sync"]);
    assert_eq!(out.get("notes_renumbered"), None, "{out}");
    assert_eq!(b.ok(&["sync", "--status"]).lines().count(), 1);
}

/// The merge is in the store before the push, so the next sync finds the note
/// known and would never say its number.
#[test]
fn a_sync_killed_during_its_push_has_kept_the_note() {
    let world = World::new("notes-killed");
    let (_a, b) = both_have_note_one(&world);
    HeldSync::start(&b, &world.remote()).kill();
    assert_eq!(b.ok(&["sync"]).lines().count(), 1, "known by now");
    assert!(b.ok(&["sync", "--status"]).contains(NOTE));
}

#[test]
fn a_note_that_cannot_be_recorded_is_named_by_the_error() {
    let world = World::new("notes-held");
    let (_a, b) = both_have_note_one(&world);
    let Some(hold) = Hold::new(&b.state_file()) else {
        eprintln!("skipped: this user can replace a file nothing should let it replace");
        return;
    };
    let (code, out, err) = b.run(&["sync"]);
    drop(hold);
    assert_eq!(code, 1, "{out}{err}");
    let says = "What was merged changed 1 number here, which could not be kept";
    assert!(err.contains(says), "{err}");
    assert!(err.contains(NOTE.trim_start_matches("note: ")), "{err}");
}

/// The state file of a sync that moved a task alone is what it always was.
#[test]
fn a_task_alone_adds_no_key_for_notes() {
    let world = World::new("notes-task-only");
    let (a, b) = (world.machine("a"), world.machine("b"));
    for machine in [&a, &b] {
        machine.set_up();
        machine.ok(&["init", "home"]);
        machine.ok(&["add", "mine"]);
        machine.ok(&["sync"]);
    }
    let file = std::fs::read(b.state_file()).unwrap();
    let state: Value = serde_json::from_slice(&file).unwrap();
    assert!(state["renumbered"].is_array(), "{state}");
    assert_eq!(state.get("notes_renumbered"), None, "{state}");
}
