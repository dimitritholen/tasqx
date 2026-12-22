//! `tasqx sync` says which copy of a repeating task was folded into which
//! (task #252, D191): two machines that each finished the same one.

use serde_json::Value;

use crate::held::{HeldSync, Hold};
use crate::world::{Machine, World};

/// Two machines that both hold "water" as #1 and have both finished it, so
/// each made its own #2. `first` finished it first, so its copy is the older
/// one, and has synced.
fn both_finished<'w>(world: &'w World) -> (Machine<'w>, Machine<'w>) {
    let (first, second) = (world.machine("first"), world.machine("second"));
    first.set_up();
    second.set_up();
    first.ok(&["init", "home"]);
    first.ok(&["add", "water", "due:today", "every:day"]);
    first.ok(&["sync"]);
    second.ok(&["sync"]);
    first.ok(&["done", "1"]);
    second.ok(&["done", "1"]);
    first.ok(&["sync"]);
    (first, second)
}

const RENUMBERED: &str = "note: renumbered: #2 was taken here, so task \"water\" is now #3";
const FOLDED: &str = "note: occurrence #2 duplicated #3 (both spawned from #1); kept #3";

#[test]
fn sync_names_the_number_that_is_gone_and_the_status_keeps_it() {
    let world = World::new("folded-text");
    let (_first, second) = both_finished(&world);
    let out = second.ok(&["sync"]);
    let notes: Vec<_> = out.lines().skip(1).collect();
    assert_eq!(notes, [RENUMBERED, FOLDED], "{out}");
    let (code, _, _) = second.run(&["show", "2"]);
    assert_ne!(code, 0, "no task has that number");

    assert_eq!(second.ok(&["sync"]).lines().count(), 1, "said once");
    let status = second.ok(&["sync", "--status"]);
    let when = "note: the last sync that changed numbers here: today";
    let lines: Vec<_> = status.lines().skip(1).collect();
    assert_eq!(lines, [when, RENUMBERED, FOLDED]);
}

#[test]
fn json_holds_the_fold_as_import_answers_it() {
    let world = World::new("folded-json");
    let (_first, second) = both_finished(&world);
    let out = second.json(&["sync"]);
    let folds = out["deduplicated"].as_array().expect("the folds");
    let [fold] = folds.as_slice() else {
        panic!("{out}");
    };
    let of = |key: &str| fold[key].as_i64().unwrap();
    assert_eq!((of("dropped"), of("kept"), of("spawned_from")), (2, 3, 1));
    let kept = second.json(&["show", "3"]);
    assert_eq!(fold["kept_id"], kept["id"], "{fold}");
}

/// The other machine's copy came in as #2, was given #3 and went into this
/// machine's own #2: that is still #2 on both, so there is nothing to say.
#[test]
fn a_copy_that_ends_on_the_number_it_had_is_not_mentioned() {
    let world = World::new("folded-same");
    let (first, second) = both_finished(&world);
    // The older copy stays on its own machine, the younger comes to it.
    std::fs::remove_file(world.remote().join("HEAD")).unwrap();
    std::fs::remove_dir_all(world.remote().join("snapshots")).unwrap();
    let _ = std::fs::remove_file(world.remote().join("history"));
    second.ok(&["sync"]);
    let out = first.ok(&["sync"]);
    assert_eq!(out.lines().count(), 1, "{out}");
    let state: Value = serde_json::from_slice(&std::fs::read(first.state_file()).unwrap()).unwrap();
    assert_eq!(state.get("renumbered_at"), None, "{state}");
    assert_eq!(first.json(&["show", "2"])["title"], "water");
}

#[test]
fn a_sync_killed_during_its_push_has_kept_the_fold() {
    let world = World::new("folded-killed");
    let (_first, second) = both_finished(&world);
    HeldSync::start(&second, &world.remote()).kill();
    assert_eq!(second.ok(&["sync"]).lines().count(), 1, "known by now");
    assert!(second.ok(&["sync", "--status"]).contains(FOLDED));
}

/// The state file cannot be written, so the error is the only place that says
/// it: whole, with the number that was kept.
#[test]
fn a_fold_that_cannot_be_recorded_is_named_by_the_error() {
    for json in [false, true] {
        let world = World::new(&format!("folded-held-{json}"));
        let (_first, second) = both_finished(&world);
        let Some(hold) = Hold::new(&second.state_file()) else {
            eprintln!("skipped: this user can replace a file nothing should let it replace");
            return;
        };
        let args: &[&str] = if json { &["--json", "sync"] } else { &["sync"] };
        let (code, out, err) = second.run(args);
        drop(hold);
        assert_eq!(code, 1, "{out}{err}");
        if json {
            let body: Value = serde_json::from_str(&out).expect("--json prints JSON");
            let fold = &body["error"]["data"]["deduplicated"][0];
            assert_eq!((&fold["dropped"], &fold["kept"]), (&2.into(), &3.into()));
            assert_eq!(fold["recorded"], false, "{body}");
        } else {
            assert!(err.contains("changed 2 numbers here, which could"), "{err}");
            assert!(err.contains(FOLDED.trim_start_matches("note: ")), "{err}");
        }
    }
}
