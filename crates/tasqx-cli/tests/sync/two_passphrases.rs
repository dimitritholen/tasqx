//! Computers that were set up apart, each with its own passphrase, and whose
//! cloud folders met later (D354).

use std::path::{Path, PathBuf};

use crate::join::files;
use crate::world::{Machine, World};

const NAMES: [(&str, &str); 3] = [
    ("a", "the first passphrase"),
    ("b", "the second passphrase"),
    ("c", "the third passphrase"),
];

/// The first `count` machines, each synced to a folder of its own.
fn apart(world: &World, count: usize) -> Vec<Machine<'_>> {
    let set_up = |(name, passphrase)| {
        let mut m = world.machine(name);
        m.passphrase = passphrase;
        m.ok(&["init", "home"]);
        set_up_in(&m, &folder(world, name));
        m.ok(&["add", &format!("of {name}")]);
        m.ok(&["sync"]);
        m
    };
    NAMES.into_iter().take(count).map(set_up).collect()
}

fn folder(world: &World, name: &str) -> PathBuf {
    world.root.join("cloud").join(name)
}

fn set_up_in(m: &Machine, folder: &Path) {
    let path = format!("path={}", folder.display());
    m.ok(&["sync", "setup", "dir", "--set", &path]);
}

/// What the cloud does when the folder of `name` arrives in that of `a`, whose
/// files keep their names.
fn meet(world: &World, name: &str) {
    let (from, to) = (folder(world, name), folder(world, "a"));
    for blob in std::fs::read_dir(from.join("snapshots")).unwrap().flatten() {
        let there = to.join("snapshots").join(blob.file_name());
        std::fs::copy(blob.path(), there).unwrap();
    }
    for file in ["HEAD", "history"] {
        let there = to.join(format!("{file}-{}", name.to_uppercase()));
        std::fs::copy(from.join(file), there).unwrap();
    }
}

/// The steps that the message gives, as it gives them.
fn follow_the_steps(machines: &mut [Machine], new: &Path) {
    for m in &mut *machines {
        m.passphrase = "the new passphrase";
        set_up_in(m, new);
        m.ok(&["sync"]);
    }
    for m in machines {
        m.ok(&["sync"]);
    }
}

/// What `m`, whose own copy is the file `mine` in `shared`, says there.
fn is_stopped(m: &Machine, mine: &str, shared: &Path) {
    let (code, out, err) = m.run(&["sync"]);
    assert_eq!(code, 2, "{out}{err}");
    assert!(err.contains("nothing was merged"), "{err}");
    assert!(err.contains(&shared.display().to_string()), "{err}");
    for file in ["HEAD", "HEAD-B", "HEAD-C"] {
        let stays_shut = file != mine && shared.join(file).exists();
        let named = err.contains(&format!("\"{file}\""));
        assert_eq!(named, stays_shut, "{mine}, {file}: {err}");
    }
    for step in ["\n  1. ", "\n  2. ", "\n  3. ", "\n  4. "] {
        assert!(err.contains(step), "a step is a line of its own: {err}");
    }
}

/// Also with a passphrase that opens nothing there, no sync writes in it.
fn a_new_folder_brings_all_tasks_together(count: usize) {
    let world = World::new(&format!("passphrases-{count}"));
    let mut machines = apart(&world, count);
    for (name, _) in &NAMES[1..count] {
        meet(&world, name);
    }
    let shared = folder(&world, "a");
    let mut stranger = world.machine("d");
    stranger.passphrase = "of nobody";
    stranger.ok(&["init", "home"]);
    // Before the copies arrived in it: a setup tries the passphrase on them.
    let aside = folder(&world, "aside");
    std::fs::rename(&shared, &aside).unwrap();
    for m in machines.iter().chain([&stranger]) {
        set_up_in(m, &shared);
    }
    std::fs::remove_dir(&shared).unwrap();
    std::fs::rename(&aside, &shared).unwrap();
    let before = files(&shared);
    for (m, mine) in machines.iter().zip(["HEAD", "HEAD-B", "HEAD-C"]) {
        is_stopped(m, mine, &shared);
    }
    assert_eq!(stranger.run(&["sync"]).0, 2);
    assert_eq!(files(&shared), before, "a sync wrote in it");

    follow_the_steps(&mut machines, &folder(&world, "new"));
    for m in &machines {
        let all = m.export().to_string();
        for (name, _) in &NAMES[..count] {
            assert!(all.contains(&format!("of {name}")), "no {name}: {all}");
        }
    }
    assert_eq!(files(&shared), before, "a step changed the old folder");
}

#[test]
fn two_passphrases_stop_every_sync_and_the_steps_bring_all_tasks_together() {
    a_new_folder_brings_all_tasks_together(2);
}

#[test]
fn three_passphrases_stop_every_sync_and_the_steps_bring_all_tasks_together() {
    a_new_folder_brings_all_tasks_together(3);
}

/// `b` was put back to an older state, so only its copy has the last change.
#[test]
fn a_change_that_only_a_copy_holds_is_still_in_the_old_folder() {
    let world = World::new("passphrases-only-copy");
    let mut machines = apart(&world, 2);
    let b = &machines[1];
    let store = b.dir.join("tasks.db");
    let older = std::fs::read(&store).unwrap();
    b.ok(&["annotate", "1", "only in the copy"]);
    b.ok(&["sync"]);
    std::fs::write(&store, older).unwrap();
    let head = std::fs::read_to_string(folder(&world, "b").join("HEAD")).unwrap();
    let last = PathBuf::from("snapshots").join(head.trim());
    let sealed = std::fs::read(folder(&world, "b").join(&last)).unwrap();
    meet(&world, "b");

    follow_the_steps(&mut machines, &folder(&world, "new"));
    for m in &machines {
        let all = m.export().to_string();
        assert!(all.contains("of a") && all.contains("of b"), "{all}");
        assert!(!all.contains("only in the copy"), "the store had it: {all}");
    }
    assert_eq!(
        std::fs::read(folder(&world, "a").join(last)).unwrap(),
        sealed
    );
    let still = std::fs::read_to_string(folder(&world, "a").join("HEAD-B")).unwrap();
    assert_eq!(still, head);
}
