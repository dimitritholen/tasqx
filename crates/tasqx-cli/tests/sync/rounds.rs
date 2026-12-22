//! A sync that merges more than one snapshot, or that has to be run again:
//! what it says is decided from the store at the end (D355, review of PR 508).

use std::path::PathBuf;

use serde_json::{json, Value};

use super::{add_copy, copy_of};
use crate::held::HeldSync;
use crate::world::{Machine, World};

/// `machine` on a folder of its own, synced, and that folder.
fn push_alone(world: &World, machine: &Machine) -> PathBuf {
    let name = machine.dir.file_name().unwrap().to_string_lossy();
    let folder = world.root.join(format!("{name}-remote"));
    std::fs::create_dir_all(&folder).unwrap();
    set_up_at(machine, &folder);
    machine.ok(&["sync"]);
    folder
}

fn set_up_at(machine: &Machine, folder: &std::path::Path) {
    let path = format!("path={}", folder.display());
    machine.ok(&["sync", "setup", "dir", "--set", &path]);
}

/// A machine that has "water" as #1, to be finished by copies of it.
fn seed(world: &World) -> Machine<'_> {
    let seed = world.machine("seed");
    seed.ok(&["init", "home"]);
    seed.ok(&["add", "water", "due:today", "every:day"]);
    seed
}

/// `(from, to)` of each entry under `key` whose task or note is `name`.
fn moves(answer: &Value, key: &str, name: &str) -> Vec<(i64, i64)> {
    let all = answer[key].as_array().into_iter().flatten();
    all.filter(|m| m["title"] == name || m["text"] == name)
        .map(|m| (m["from"].as_i64().unwrap(), m["to"].as_i64().unwrap()))
        .collect()
}

fn id_at(machine: &Machine, number: &str) -> Value {
    machine.json(&["show", number])["id"].clone()
}

/// Major 1: this machine's #2 is folded into the older #3, something else takes
/// #2, and then the same task comes back on another day and gets #5.
#[test]
fn a_task_that_was_folded_and_came_back_has_one_destination() {
    let world = World::new("rounds-back");
    let seed = seed(&world);
    let [a, b, c] = ["a", "b", "c"].map(|name| copy_of(&world, &seed, name));
    a.ok(&["add", "unrelated a"]);
    a.ok(&["done", "1"]);
    b.ok(&["done", "1"]);
    let d = copy_of(&world, &b, "d");
    d.ok(&["modify", "2", "due:2099-12-27"]);
    c.ok(&["add", "unrelated c"]);
    let own = id_at(&b, "2");
    let folder = push_alone(&world, &a);
    add_copy(&push_alone(&world, &c), &folder, "HEAD 2");
    add_copy(&push_alone(&world, &d), &folder, "HEAD 3");
    set_up_at(&b, &folder);

    let out = b.json(&["sync"]);
    assert_eq!(out["snapshots_merged"], 3, "{out}");
    assert_eq!(out.get("deduplicated"), None, "it is here: {out}");
    assert_eq!(moves(&out, "renumbered", "water"), [(2, 5)], "{out}");
    assert_eq!(id_at(&b, "5"), own);
    assert_eq!(b.json(&["show", "2"])["title"], "unrelated c");
}

/// Major 2: the first copy's #3 went into a task that was #3 here for a moment
/// and is #8 in the end.
#[test]
fn a_number_that_was_right_for_a_moment_is_named_when_it_is_not_at_the_end() {
    let world = World::new("rounds-moment");
    let seed = seed(&world);
    let [a, b, c, d] = ["a", "b", "c", "d"].map(|name| copy_of(&world, &seed, name));
    for (machine, before) in [(&a, 2), (&b, 0), (&d, 1)] {
        for i in 0..before {
            machine.ok(&["add", &format!("independent {i}")]);
        }
        machine.ok(&["done", "1"]);
    }
    c.ok(&["add", "local"]);
    let folder = push_alone(&world, &b);
    add_copy(&push_alone(&world, &d), &folder, "HEAD 2");
    add_copy(&push_alone(&world, &a), &folder, "HEAD 3");
    set_up_at(&c, &folder);

    let out = c.json(&["sync"]);
    let mut water = moves(&out, "renumbered", "water");
    water.sort_unstable();
    assert_eq!(water, [(2, 8), (3, 8), (4, 8)], "{out}");
    assert_eq!(c.json(&["show", "8"])["title"], "water");
}

/// Two machines, the second about to sync: the first's task 2 gets another
/// number there. With `folds` its note 1 does too, and its #3 goes into the
/// second's older copy, which each sync does again until one gets to push.
fn to_retry<'w>(world: &'w World, folds: bool) -> Machine<'w> {
    let (a, b) = (world.machine("a"), world.machine("b"));
    a.set_up();
    b.set_up();
    a.ok(&["init", "home"]);
    a.ok(&["add", "water", "due:today", "every:day"]);
    a.ok(&["sync"]);
    b.ok(&["sync"]);
    a.ok(&["add", "unrelated"]);
    if folds {
        b.ok(&["done", "1"]);
        a.ok(&["done", "1"]);
        a.ok(&["note", "Call the dentist"]);
        b.ok(&["note", "Buy milk"]);
    } else {
        b.ok(&["add", "mine"]);
    }
    a.ok(&["sync"]);
    b
}

/// The status without the day of the last sync and its version.
fn numbers_of(machine: &Machine) -> Value {
    let mut status = machine.json(&["sync", "--status"]);
    for own in ["synced_at", "version", "renumbered_at"] {
        status.as_object_mut().unwrap().remove(own);
    }
    status
}

/// Major 3: the run that did not finish promised that the status names them.
#[test]
fn a_retry_keeps_what_a_failed_or_killed_run_recorded() {
    for kill in [false, true] {
        let world = World::new(&format!("rounds-retry-{kill}"));
        let b = to_retry(&world, true);
        let held = HeldSync::start(&b, &world.remote());
        if kill {
            held.kill();
        } else {
            let (code, err) = held.fail();
            assert_ne!(code, Some(0), "{err}");
            assert!(err.contains("`tasqx sync --status` names them"), "{err}");
        }
        let promised = numbers_of(&b);
        let note = moves(&promised, "notes_renumbered", "Call the dentist");
        assert_eq!(note, [(1, 2)], "{promised}");
        assert_eq!(moves(&promised, "renumbered", "unrelated"), [(2, 4)]);
        let fold = &promised["deduplicated"][0];
        assert_eq!((&fold["dropped"], &fold["kept"]), (&3.into(), &2.into()));

        let again = b.json(&["sync"]);
        for key in ["renumbered", "notes_renumbered", "deduplicated"] {
            assert_eq!(again.get(key), None, "known by now: {again}");
        }
        assert_eq!(numbers_of(&b), promised, "killed: {kill}");
    }
}

/// The same for tasks alone (D349), when the retry changes a number of its own.
/// A sync that finished closes the record, and the next change replaces it.
#[test]
fn a_retry_adds_to_the_record_and_a_finished_sync_closes_it() {
    let world = World::new("rounds-open");
    let b = to_retry(&world, false);
    HeldSync::start(&b, &world.remote()).kill();
    let c = world.machine("c");
    c.ok(&["init", "home"]);
    c.ok(&["add", "from c"]);
    add_copy(&push_alone(&world, &c), &world.remote(), "HEAD 2");

    let retry = b.json(&["sync"]);
    assert_eq!(moves(&retry, "renumbered", "from c").len(), 1, "{retry}");
    assert_eq!(moves(&retry, "renumbered", "unrelated"), [], "{retry}");
    let both = b.json(&["sync", "--status"]);
    assert_eq!(both["renumbered"].as_array().unwrap().len(), 2, "{both}");

    let e = world.machine("e");
    e.ok(&["init", "home"]);
    e.ok(&["add", "from e"]);
    add_copy(&push_alone(&world, &e), &world.remote(), "HEAD 2");
    b.ok(&["sync"]);
    let last = b.json(&["sync", "--status"]);
    assert_eq!(last["renumbered"].as_array().unwrap().len(), 1, "{last}");
    assert_eq!(moves(&last, "renumbered", "from e").len(), 1, "{last}");
}

/// Review round 2, major 1: the first snapshot's copy is given #3 here and goes
/// into #4. That #3 was this sync's own, but the last snapshot has the same
/// task as #3, so on that machine somebody can have noted it.
#[test]
fn a_number_given_here_that_another_machine_has_too_is_named() {
    let world = World::new("rounds-known");
    let seed = seed(&world);
    let [a, b, c, d] = ["a", "b", "c", "d"].map(|name| copy_of(&world, &seed, name));
    c.ok(&["done", "1"]);
    a.ok(&["done", "1"]);
    let a_folder = push_alone(&world, &a);
    d.ok(&["add", "local d"]);
    set_up_at(&d, &a_folder);
    d.ok(&["sync"]);
    assert_eq!(id_at(&d, "3"), id_at(&a, "2"));
    // The folder as A left it, and D's own beside it.
    std::fs::remove_dir_all(&a_folder).unwrap();
    let folder = push_alone(&world, &a);
    add_copy(&push_alone(&world, &c), &folder, "HEAD 2");
    add_copy(&push_alone(&world, &d), &folder, "HEAD 3");
    b.ok(&["add", "local b"]);
    set_up_at(&b, &folder);

    let out = b.json(&["sync"]);
    assert_eq!(out["snapshots_merged"], 3, "{out}");
    assert_eq!(moves(&out, "renumbered", "water"), [(2, 4)], "{out}");
    let fold = &out["deduplicated"][0];
    let named = (&fold["dropped"], &fold["kept"]);
    assert_eq!(named, (&3.into(), &4.into()), "{out}");
    assert_eq!(b.json(&["show", "4"])["title"], "water");
}

/// Major 2: the dependency that a fold dropped was on #3. That task went into
/// #6 later, and something else has #3 now.
#[test]
fn a_dropped_dependency_is_named_by_the_number_its_task_has() {
    let world = World::new("rounds-dependency");
    let seed = seed(&world);
    seed.ok(&["add", "brush", "due:today", "every:day"]);
    let [b, d, e] = ["b", "d", "e"].map(|name| copy_of(&world, &seed, name));
    d.ok(&["done", "2"]);
    b.ok(&["done", "2"]);
    let a = copy_of(&world, &b, "a");
    a.ok(&["done", "1"]);
    b.ok(&["done", "1"]);
    a.ok(&["dep", "3", "4"]);
    b.ok(&["dep", "4", "3"]);
    e.ok(&["add", "unrelated"]);
    let folder = push_alone(&world, &a);
    add_copy(&push_alone(&world, &d), &folder, "HEAD 2");
    add_copy(&push_alone(&world, &e), &folder, "HEAD 3");
    set_up_at(&b, &folder);

    let out = b.json(&["sync"]);
    assert_eq!(b.json(&["show", "3"])["title"], "unrelated");
    assert_eq!(b.json(&["show", "6"])["title"], "brush");
    let folds = out["deduplicated"].as_array().unwrap();
    let water = folds.iter().find(|f| f["dropped"] == 4).expect("the fold");
    assert_eq!(water["dropped_dependencies"], json!([6]), "{out}");
    let status = b.ok(&["sync", "--status"]);
    assert!(status.contains("dependency on #6"), "{status}");
}

/// Each retry gives the replayed copy a new number and folds it again. That is
/// nothing new to say, so the day stays, and the file does not grow.
#[test]
fn retries_that_say_nothing_new_keep_the_day_and_the_size_of_the_record() {
    let world = World::new("rounds-replay");
    let b = to_retry(&world, true);
    b.ok(&["add", "takes #3"]);
    let state =
        || -> Value { serde_json::from_slice(&std::fs::read(b.state_file()).unwrap()).unwrap() };
    HeldSync::start(&b, &world.remote()).kill();
    let (first, said) = (state(), b.json(&["sync", "--status"]));
    for i in 0..2 {
        b.ok(&["add", &format!("work {i}")]);
        HeldSync::start(&b, &world.remote()).kill();
        let folds = |state: &Value| state["deduplicated"].as_array().unwrap().len();
        assert_eq!(folds(&state()), folds(&first), "{}", state());
        assert_eq!(b.json(&["sync", "--status"]), said);
    }
}
