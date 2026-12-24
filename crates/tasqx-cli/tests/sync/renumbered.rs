//! `tasqx sync` names the tasks that got another number on this machine
//! (task #220): two scratch stores that each made a task 1, 2, 3 before they
//! ever met, and the folder connector between them.

use std::path::Path;

use serde_json::{json, Value};

use crate::held::{HeldSync, Hold};
use crate::world::{Machine, World, DUE};

mod folded;
mod notes;
mod rounds;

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
    assert_eq!(b.status_lines().last().map(String::as_str), Some(more));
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

/// Task #258: the title of a task that came from another machine reaches this
/// terminal through `sync --json`, with its control characters escaped.
#[test]
fn json_escapes_the_control_characters_in_a_title_from_elsewhere() {
    let world = World::new("renumbered-c1");
    let (a, b) = (world.machine("a"), world.machine("b"));
    let title = "clear \u{9b}2J \u{7f} it";
    for (machine, title) in [(&a, title), (&b, "ours")] {
        machine.set_up();
        machine.ok(&["add", title]);
    }
    a.ok(&["sync"]);
    let text = b.ok(&["--json", "sync"]);
    assert!(!text.contains(['\u{9b}', '\u{7f}']), "{text:?}");
    assert!(text.contains("clear \\u009b2J \\u007f it"), "{text}");
    let out: Value = serde_json::from_str(&text).expect("JSON");
    assert_eq!(out["renumbered"][0]["title"], title, "{out}");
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

    let when = "note: the last sync that gave tasks another number here: today";
    assert_eq!(
        b.status_lines()[1..],
        [when.to_string(), note(1, "theirs 1", 2)]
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
    assert_eq!(b.status_lines().len(), 1);
    let keys = |v: Value| -> Vec<String> { v.as_object().unwrap().keys().cloned().collect() };
    assert_eq!(
        keys(state(&b)),
        [
            "event",
            "own_connector",
            "settings",
            "setup",
            "synced_at",
            "version"
        ]
    );
    let status = keys(b.json(&["sync", "--status"]));
    let always = [
        "automatic",
        "connector",
        "encrypted",
        "place",
        "problem",
        "set_up",
        "synced_at",
        "version",
    ];
    assert_eq!(status, always);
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

/// The numbers and titles `sync --status --json` names, in its order.
fn kept(machine: &Machine) -> Vec<(i64, i64, String)> {
    let status = machine.json(&["sync", "--status"]);
    let moved = status["renumbered"].as_array().cloned().unwrap_or_default();
    let of = |m: &Value| {
        let title = m["title"].as_str().unwrap_or("no title").to_string();
        (
            m["from"].as_i64().unwrap(),
            m["to"].as_i64().unwrap(),
            title,
        )
    };
    moved.iter().map(of).collect()
}

/// Review round 1: other users of the computer can read the state file, and
/// not always the store. So it holds no title, and the status says the one
/// the task has now.
#[test]
fn the_state_file_holds_no_title_and_the_status_says_the_current_one() {
    let world = World::new("renumbered-private");
    let (_a, b) = both_numbered_from_one(&world, 1);
    b.ok(&["sync"]);
    let file = std::fs::read_to_string(b.state_file()).unwrap();
    assert!(
        !file.contains("theirs"),
        "a title outside the store: {file}"
    );

    b.ok(&["modify", "2", "Call the dentist"]);
    assert_eq!(kept(&b), [(1, 2, "Call the dentist".to_string())]);
    let text = b.ok(&["sync", "--status"]);
    assert!(text.contains(&note(1, "Call the dentist", 2)), "{text}");

    // An id this store does not have names no task, and with none left there
    // is nothing to say.
    let mut gone = state(&b);
    gone["renumbered"][0]["id"] = json!("01900000-0000-7000-8000-000000000000");
    std::fs::write(b.state_file(), gone.to_string()).unwrap();
    let status = b.json(&["sync", "--status"]);
    assert_eq!(status.get("renumbered"), None, "{status}");
    assert_eq!(status.get("renumbered_at"), None, "{status}");
    assert_eq!(b.status_lines().len(), 1);
}

/// Review round 1: the merge is in the store before the push, so a sync that
/// is killed while its push waits has kept what it renumbered.
#[test]
fn a_sync_killed_during_its_push_has_kept_the_new_numbers() {
    let world = World::new("renumbered-killed");
    let (a, b) = both_numbered_from_one(&world, 1);
    b.ok(&["sync"]);
    assert_eq!(kept(&b), [(1, 2, "theirs 1".to_string())]);

    // Another folder, and in it a third machine's own task 1.
    let elsewhere = world.root.join("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    let path = format!("path={}", elsewhere.display());
    let c = world.machine("c");
    c.ok(&["sync", "setup", "dir", "--set", &path]);
    c.ok(&["init", "home"]);
    c.ok(&["add", "from c"]);
    c.ok(&["sync"]);
    b.ok(&["sync", "setup", "dir", "--set", &path]);

    HeldSync::start(&b, &elsewhere).kill();
    assert_eq!(kept(&b), [(1, 3, "from c".to_string())]);
    let again = b.json(&["sync"]);
    assert_eq!(again.get("renumbered"), None, "known by now: {again}");
    assert_eq!(kept(&b), [(1, 3, "from c".to_string())]);
    drop(a);
}

/// Review round 1: a state file nothing can replace keeps no record, so the
/// sync names every task there and then, past the ten it prints otherwise.
#[test]
fn a_record_that_cannot_be_written_is_printed_whole_with_the_reason() {
    for json in [false, true] {
        let world = World::new(&format!("renumbered-held-{json}"));
        let (_a, b) = both_numbered_from_one(&world, 12);
        let head = || std::fs::read_to_string(world.remote().join("HEAD")).unwrap();
        let before = head();
        let Some(hold) = Hold::new(&b.state_file()) else {
            eprintln!("skipped: this user can replace a file nothing should let it replace");
            return;
        };
        let args: &[&str] = if json { &["--json", "sync"] } else { &["sync"] };
        let (code, out, err) = b.run(args);
        drop(hold);
        assert_eq!(code, 1, "{out}{err}");
        assert_ne!(head(), before, "the sync itself went on to its push");
        if json {
            let body: Value = serde_json::from_str(&out).expect("--json prints JSON");
            let error = &body["error"];
            let moved = error["data"]["renumbered"].as_array().expect("the list");
            assert_eq!(moved.len(), 12, "{body}");
            assert_eq!(moved[11]["title"], "theirs 12", "{body}");
            let why = error["message"].as_str().unwrap();
            assert!(why.contains("cannot write"), "{body}");
            assert!(!why.contains("theirs"), "the rows are said once: {why}");
            assert!(moved.iter().all(|m| m["kept"] == false), "{body}");
        } else {
            assert!(err.contains("could not be kept"), "{err}");
            assert!(err.contains("cannot write"), "{err}");
            for i in 1..=12 {
                let line = note(i, &format!("theirs {i}"), 12 + i);
                let line = line.trim_start_matches("note: ");
                assert!(err.lines().any(|l| l == line), "{line:?} not in {err}");
            }
        }
        assert_eq!(kept(&b), [], "nothing was kept, as it said");
    }
}

/// Give `folder` what `from` holds, as `head`: `HEAD 2` is the copy a sync
/// client leaves beside `HEAD` when two machines pushed while apart.
fn add_copy(from: &Path, folder: &Path, head: &str) {
    std::fs::copy(from.join("HEAD"), folder.join(head)).unwrap();
    for blob in std::fs::read_dir(from.join("snapshots")).unwrap() {
        let blob = blob.unwrap();
        let to = folder.join("snapshots").join(blob.file_name());
        std::fs::copy(blob.path(), to).unwrap();
    }
}

/// Review round 1: the first of two snapshots renumbers a task and the second
/// is refused, so no export follows. What is kept still has a title to say.
#[test]
fn a_failure_between_two_merges_keeps_a_task_the_status_can_name() {
    let world = World::new("renumbered-between");
    let [a, b, c] = ["a", "b", "c"].map(|name| world.machine(name));
    let apart = world.root.join("apart");
    std::fs::create_dir_all(&apart).unwrap();
    a.set_up();
    a.ok(&["init", "home"]);
    a.ok(&["add", "one"]);
    a.ok(&["add", "two"]);
    a.ok(&["sync"]);
    let path = format!("path={}", apart.display());
    for m in [&b, &c] {
        m.set_up();
        m.ok(&["sync"]);
    }
    c.ok(&["sync", "setup", "dir", "--set", &path]);
    c.ok(&["dep", "2", "1"]);
    c.ok(&["sync"]);
    a.ok(&["dep", "1", "2"]);
    a.ok(&["add", "theirs"]);
    a.ok(&["sync"]);
    add_copy(&apart, &world.remote(), "HEAD 2");
    b.ok(&["add", "ours"]);

    let (code, _, err) = b.run(&["sync"]);
    assert_ne!(code, 0, "the two snapshots make a cycle");
    assert!(err.contains("`tasqx sync --status` names"), "{err}");
    assert_eq!(kept(&b), [(3, 4, "theirs".to_string())]);

    std::fs::remove_file(world.remote().join("HEAD 2")).unwrap();
    b.ok(&["sync"]);
    assert_eq!(kept(&b), [(3, 4, "theirs".to_string())]);
}

/// Review round 2: the first move is kept, and the state file is locked before
/// the second attempt makes another. The error calls only that one lost.
#[test]
fn a_later_write_that_fails_calls_only_its_own_moves_lost() {
    let world = World::new("renumbered-late");
    let (_a, b) = both_numbered_from_one(&world, 1);
    let apart = world.root.join("apart");
    std::fs::create_dir_all(&apart).unwrap();
    let c = world.machine("c");
    let path = format!("path={}", apart.display());
    c.ok(&["sync", "setup", "dir", "--set", &path]);
    c.ok(&["init", "home"]);
    c.ok(&["add", "from c"]);
    c.ok(&["sync"]);

    let held = HeldSync::start(&b, &world.remote());
    assert_eq!(kept(&b), [(1, 2, "theirs 1".to_string())]);
    let Some(hold) = Hold::new(&b.state_file()) else {
        eprintln!("skipped: this user can replace a file nothing should let it replace");
        return;
    };
    add_copy(&apart, &world.remote(), "HEAD");
    let (code, err) = held.release();
    drop(hold);
    assert_eq!(code, Some(1), "{err}");
    assert!(err.contains("gave 2 tasks another number here"), "{err}");
    assert!(err.contains("names 1 of them"), "{err}");
    assert!(err.contains("1 could not be kept"), "{err}");
    assert!(err.contains("task \"from c\" is now #3"), "{err}");
    assert!(!err.contains("theirs 1"), "that one is kept: {err}");
    assert_eq!(kept(&b), [(1, 2, "theirs 1".to_string())]);
}

/// `machine`'s store as it is now, as another machine's.
fn copy_of<'w>(world: &'w World, machine: &Machine, name: &str) -> Machine<'w> {
    let copy = world.machine(name);
    for suffix in ["", "-wal", "-shm"] {
        let file = format!("tasks.db{suffix}");
        if machine.dir.join(&file).exists() {
            std::fs::copy(machine.dir.join(&file), copy.dir.join(&file)).unwrap();
        }
    }
    copy
}

/// The numbers of the tasks with this title, from the lowest.
fn numbers(machine: &Machine, title: &str) -> Vec<i64> {
    let export = machine.export();
    let tasks = export["tasks"].as_array().unwrap().iter();
    let named = tasks.filter(|t| t["title"] == title);
    let mut numbers: Vec<_> = named.map(|t| t["short_id"].as_i64().unwrap()).collect();
    numbers.sort_unstable();
    numbers
}

/// The first snapshot renumbers an occurrence, and the second folds it into an
/// older copy of itself. It is named once, with the number it came with and
/// the one that copy has (D355).
#[test]
fn a_task_renumbered_and_then_folded_is_named_with_its_last_number() {
    let world = World::new("renumbered-folded");
    let set_up = |m: &Machine, dir: &Path| {
        std::fs::create_dir_all(dir).unwrap();
        let path = format!("path={}", dir.display());
        m.ok(&["sync", "setup", "dir", "--set", &path]);
    };
    let (seeds, apart) = (world.root.join("seeds"), world.root.join("apart"));
    let seed = world.machine("seed");
    set_up(&seed, &seeds);
    seed.ok(&["init", "home"]);
    seed.ok(&["add", "seed"]);
    seed.ok(&["sync"]);

    let b = world.machine("b");
    b.ok(&["init", "home"]);
    b.ok(&["add", "water", DUE, "every:day"]);
    b.ok(&["add", "sweep", DUE, "every:day"]);
    let a = copy_of(&world, &b, "a");
    set_up(&b, &seeds);
    b.ok(&["sync"]);
    assert_eq!(kept(&b), [(1, 3, "seed".to_string())]);
    let c = copy_of(&world, &b, "c");

    // C mints water's next occurrence as #5, and A, later, the same as #3.
    c.ok(&["done", "2"]);
    c.ok(&["undo"]);
    c.ok(&["done", "1"]);
    a.ok(&["done", "1"]);
    set_up(&a, &world.remote());
    a.ok(&["sync"]);
    set_up(&c, &apart);
    c.ok(&["sync"]);
    add_copy(&apart, &world.remote(), "HEAD 2");
    set_up(&b, &world.remote());

    let out = b.json(&["sync"]);
    assert_eq!(out["snapshots_merged"], 2, "{out}");
    assert_eq!(out.get("deduplicated"), None, "said as one move: {out}");
    assert_eq!(numbers(&b, "water"), [1, 5], "the later copy was folded");
    assert_eq!(kept(&b), [(3, 5, "water".to_string())]);
}
