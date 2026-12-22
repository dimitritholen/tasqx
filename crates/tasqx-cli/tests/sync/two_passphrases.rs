//! Two computers that were set up apart, each with its own passphrase, and
//! whose cloud folders met later (D354).

use std::path::Path;

use crate::world::{Machine, World};

/// Machine `name`, which synced to a folder of its own.
fn apart<'w>(world: &'w World, name: &str, passphrase: &'static str) -> Machine<'w> {
    let mut m = world.machine(name);
    m.passphrase = passphrase;
    m.ok(&["init", "home"]);
    m.ok(&["sync", "setup", "dir", "--set", &path_of(world, name)]);
    m.ok(&["add", &format!("of {name}")]);
    m.ok(&["sync"]);
    m
}

fn path_of(world: &World, name: &str) -> String {
    format!("path={}", world.root.join("cloud").join(name).display())
}

/// What the cloud does when `from` arrives in `to`, whose files keep their names.
fn meet(from: &Path, to: &Path) {
    for blob in std::fs::read_dir(from.join("snapshots")).unwrap().flatten() {
        let there = to.join("snapshots").join(blob.file_name());
        std::fs::copy(blob.path(), there).unwrap();
    }
    for name in ["HEAD", "history"] {
        std::fs::copy(from.join(name), to.join(format!("{name}-LAPTOP"))).unwrap();
    }
}

#[test]
fn two_passphrases_in_one_folder_stop_every_sync_and_the_way_out_loses_no_task() {
    let world = World::new("two-passphrases");
    let a = apart(&world, "a", "the first passphrase");
    let mut b = apart(&world, "b", "the second passphrase");
    let cloud = world.root.join("cloud");
    let shared = cloud.join("a");
    meet(&cloud.join("b"), &shared);

    let stops = |m: &Machine| {
        let (code, out, err) = m.run(&["sync"]);
        assert_eq!(code, 2, "{out}{err}");
        assert!(err.contains("nothing was merged"), "{err}");
        assert!(err.contains("Move \"HEAD-LAPTOP\" out of"), "{err}");
        assert!(err.contains("cloud"), "names the folder: {err}");
        for step in ["\n  1. ", "\n  2. ", "\n  3. ", "\n  4. "] {
            assert!(err.contains(step), "each step is a line of its own: {err}");
        }
    };
    stops(&a);
    // The way out of before: b gets the passphrase of a, and stops as well.
    b.passphrase = a.passphrase;
    b.ok(&["sync", "setup", "dir", "--set", &path_of(&world, "a")]);
    stops(&b);

    let aside = world.root.join("HEAD-LAPTOP");
    std::fs::rename(shared.join("HEAD-LAPTOP"), aside).unwrap();
    for m in [&b, &a, &b] {
        m.ok(&["sync"]);
    }
    for m in [&a, &b] {
        let all = m.export().to_string();
        assert!(all.contains("of a") && all.contains("of b"), "{all}");
    }
}
