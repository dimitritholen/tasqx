//! `tasqx sync` names the tasks that got another number on this machine
//! (task #220): two scratch stores that each made a task 1, 2, 3 before they
//! ever met, and the folder connector between them.

use serde_json::{json, Value};

use crate::world::{Machine, World};

/// Two set-up machines with `n` tasks each, all numbered from 1, the first of
/// them already on the remote.
fn both_numbered_from_one<'w>(world: &'w World, n: usize) -> (Machine<'w>, Machine<'w>) {
    let (a, b) = (world.machine("a"), world.machine("b"));
    for (machine, whose) in [(&a, "theirs"), (&b, "ours")] {
        machine.set_up();
        machine.ok(&["init", "home"]);
        for i in 1..=n {
            machine.ok(&["add", &format!("{whose} {i}")]);
        }
    }
    a.ok(&["sync"]);
    (a, b)
}

fn state(machine: &Machine) -> Value {
    serde_json::from_slice(&std::fs::read(machine.state_file()).expect("state")).expect("JSON")
}

/// The words `import --merge` uses, with the title: old number, new number.
fn note(from: usize, title: &str, to: usize) -> String {
    format!("note: renumbered: #{from} is taken here, so task \"{title}\" is now #{to}")
}

#[test]
fn sync_names_each_task_that_got_another_number_here() {
    let world = World::new("renumbered");
    let (a, b) = both_numbered_from_one(&world, 2);

    let out = b.ok(&["sync"]);
    let lines: Vec<&str> = out.lines().collect();
    assert!(lines[0].starts_with("synced   2 new tasks"), "{out}");
    assert_eq!(
        lines[1..],
        [note(1, "theirs 1", 3), note(2, "theirs 2", 4)],
        "{out}"
    );

    // What it says is what this store now holds.
    let export = b.export();
    let number = |title: &str| {
        let tasks = export["tasks"].as_array().unwrap();
        tasks.iter().find(|t| t["title"] == title).unwrap()["short_id"].clone()
    };
    assert_eq!(number("ours 1"), 1);
    assert_eq!(number("theirs 1"), 3);

    // The numbers a machine gave out itself stay, so A hears of B's only.
    let back = a.json(&["sync"]);
    let moved = back["renumbered"].as_array().expect("renumbered");
    assert!(
        moved
            .iter()
            .all(|m| m["title"].as_str().unwrap().starts_with("ours")),
        "{back}"
    );
}

#[test]
fn many_renumbered_tasks_print_ten_rows_and_where_the_rest_are() {
    let world = World::new("renumbered-many");
    let (_a, b) = both_numbered_from_one(&world, 12);
    let out = b.ok(&["sync"]);
    let lines: Vec<&str> = out.lines().collect();
    let more = "note: and 2 more: `tasqx sync --status --json` lists them all";
    assert_eq!(lines.len(), 12, "the sync, ten rows and the rest: {out}");
    assert_eq!(lines[10], note(10, "theirs 10", 22), "{out}");
    assert_eq!(lines[11], more, "{out}");

    let status = b.json(&["sync", "--status"]);
    assert_eq!(status["renumbered"].as_array().unwrap().len(), 12);
    assert_eq!(b.ok(&["sync", "--status"]).lines().last(), Some(more));
}

#[test]
fn json_holds_every_renumbered_task() {
    let world = World::new("renumbered-json");
    let (_a, b) = both_numbered_from_one(&world, 12);
    let out = b.json(&["sync"]);
    let moved = out["renumbered"].as_array().expect("renumbered");
    assert_eq!(moved.len(), 12, "{out}");
    assert_eq!(moved[11]["from"], 12);
    assert_eq!(moved[11]["to"], 24);
    assert_eq!(moved[11]["title"], "theirs 12");
    assert!(moved[11]["id"].is_string(), "{out}");
}

/// Task #240 syncs with nobody watching, so the last renumbering outlives the
/// syncs after it that renumber nothing.
#[test]
fn status_keeps_the_last_renumbering_until_the_next_one() {
    let world = World::new("renumbered-status");
    let (_a, b) = both_numbered_from_one(&world, 1);
    b.ok(&["sync"]);
    let quiet = b.ok(&["sync"]);
    assert!(!quiet.contains("renumbered"), "said once: {quiet}");

    let text = b.ok(&["sync", "--status"]);
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(
        lines[1..],
        [
            "note: the last sync that gave tasks another number here: today",
            &note(1, "theirs 1", 2),
        ],
        "{text}"
    );
    let status = b.json(&["sync", "--status"]);
    assert_eq!(status["renumbered"][0]["to"], 2, "{status}");
    assert!(status["renumbered_at"].is_string(), "{status}");

    // Set up again with the same folder, the numbers here are still the same.
    b.set_up();
    assert_eq!(b.json(&["sync", "--status"]), status);
}

#[test]
fn nothing_renumbered_prints_and_records_what_it_did_before() {
    let world = World::new("renumbered-none");
    let (a, b) = (world.machine("a"), world.machine("b"));
    a.set_up();
    b.set_up();
    a.ok(&["init", "home"]);
    a.ok(&["add", "theirs"]);
    a.ok(&["sync"]);

    let out = b.ok(&["sync"]);
    let version = state(&b)["version"].as_str().unwrap()[..8].to_string();
    // No project of its own yet: B holds exactly what the remote holds.
    let expected = format!("synced   1 new task   remote already at {version}\n");
    assert_eq!(out, expected);
    let status = b.ok(&["sync", "--status"]);
    assert_eq!(status.lines().count(), 1, "{status}");
    let keys = |v: Value| -> Vec<String> { v.as_object().unwrap().keys().cloned().collect() };
    assert_eq!(keys(state(&b)), ["connector", "synced_at", "version"]);
    let status = keys(b.json(&["sync", "--status"]));
    let before = ["connector", "encrypted", "set_up", "synced_at", "version"];
    assert_eq!(status, before);
    assert_eq!(b.json(&["sync"]).get("renumbered"), None);
}

/// A state file with something else under the key is still a valid state: the
/// connection must not be lost over a record nobody needs to sync.
#[test]
fn a_renumbering_that_cannot_be_read_is_none() {
    let world = World::new("renumbered-odd");
    let a = world.machine("a");
    a.set_up();
    let mut odd = state(&a);
    odd["renumbered"] = json!("nonsense");
    std::fs::write(a.state_file(), odd.to_string()).unwrap();
    assert_eq!(a.json(&["sync", "--status"]).get("renumbered"), None);
}
