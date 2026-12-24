//! D374, review round 2: a task file gets the name of an earlier one, whose
//! connector settings are still there. They are not those of its own setup, and
//! a sync with them would mix the tasks of the two.

use std::path::{Path, PathBuf};
use std::process::Stdio;

use crate::world::{Machine, World};

/// `own` stands for any connector that somebody wrote.
const CONNECTORS: [&str; 2] = ["dir", "own"];

const TASKS: &str = "tasks.db";
const WORK: &str = "work.db";
const REMOTES: &str = ".sync.remotes";

/// What a rename took along up to 0.19.0.
const THREE: [&str; 3] = ["", ".sync.json", ".sync.key"];

/// `tasks.db` syncs with place A and `work.db` with place B, in one directory.
struct Two<'w> {
    m: Machine<'w>,
    connector: &'static str,
}

impl<'w> Two<'w> {
    fn new(world: &'w World, connector: &'static str) -> Two<'w> {
        world.install_as("own");
        let two = Two {
            m: world.machine("m"),
            connector,
        };
        two.start(TASKS, "A", crate::world::PASSPHRASE);
        two.ok(TASKS, &["config", "set", "sync.automatic", "true"]);
        two
    }

    fn start(&self, name: &str, place: &str, passphrase: &str) {
        let folder = self.place(place);
        std::fs::create_dir_all(&folder).unwrap();
        self.ok(name, &["init", "home"]);
        self.ok(name, &["add", &format!("Task of {name}")]);
        let path = format!("path={}", folder.display());
        let mut setup = self
            .m
            .cmd(&["sync", "setup", self.connector, "--set", &path]);
        setup.env("TASQX_SYNC_PASSPHRASE", passphrase);
        let out = setup.env("TASQX_DB", self.file(name, "")).output().unwrap();
        assert!(out.status.success(), "{out:?}");
        self.ok(name, &["sync"]);
    }

    fn set_up_again(&self, name: &str, place: &str) {
        let path = format!("path={}", self.place(place).display());
        self.ok(name, &["sync", "setup", self.connector, "--set", &path]);
    }

    fn place(&self, place: &str) -> PathBuf {
        self.m.world.root.join(place)
    }

    fn file(&self, name: &str, ending: &str) -> PathBuf {
        self.m.dir.join(format!("{name}{ending}"))
    }

    fn run(&self, name: &str, args: &[&str]) -> (i32, String) {
        let mut cmd = self.m.cmd(args);
        let cmd = cmd.env("TASQX_DB", self.file(name, ""));
        cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = cmd.stdin(Stdio::piped()).spawn().unwrap();
        // As the daemon does: an automatic sync ends when its stdin does.
        let held = child.stdin.take();
        let out = child.wait_with_output().unwrap();
        drop(held);
        let text = [out.stdout, out.stderr].concat();
        let code = out.status.code().unwrap_or(-1);
        (code, String::from_utf8_lossy(&text).into_owned())
    }

    fn ok(&self, name: &str, args: &[&str]) -> String {
        let (code, said) = self.run(name, args);
        assert_eq!(code, 0, "{name}: tasqx {args:?}: {said}");
        said
    }

    /// As `d` in `config edit` does, and then the task file goes.
    fn disconnect_and_remove(&self, name: &str) {
        for ending in THREE {
            std::fs::remove_file(self.file(name, ending)).unwrap();
        }
    }

    fn rename(&self, from: &str, to: &str, endings: &[&str]) {
        for ending in endings {
            std::fs::rename(self.file(from, ending), self.file(to, ending)).unwrap();
        }
    }

    /// Both places, each file with its bytes.
    fn places(&self) -> Vec<std::collections::BTreeMap<PathBuf, Vec<u8>>> {
        let of = |place| crate::join::files(&self.place(place));
        ["A", "B"].map(of).into()
    }

    /// A sync, by hand and by itself, stops and changes nothing anywhere.
    fn stops(&self, name: &str) {
        self.ok(name, &["add", "One more"]);
        let (places, tasks) = (self.places(), self.ok(name, &["list"]));
        for args in [["sync"].as_slice(), &["sync", "--automatic"]] {
            let (code, said) = self.run(name, args);
            assert_eq!(code, 2, "{args:?}: {said}");
            assert!(said.contains("another task file"), "{said}");
            assert!(said.contains("an earlier setup"), "{said}");
            assert!(said.contains("`tasqx sync setup`"), "{said}");
            assert_eq!(self.places(), places, "{args:?}");
            assert_eq!(self.ok(name, &["list"]), tasks);
        }
    }

    fn goes_on_with(&self, name: &str, place: &str) {
        let head = |place: &str| std::fs::read(self.place(place).join("HEAD")).unwrap();
        let other = if place == "A" { "B" } else { "A" };
        let before = (head(place), head(other));
        self.ok(name, &["add", "Another one"]);
        self.ok(name, &["sync"]);
        assert_ne!(head(place), before.0, "{name} syncs with {place}");
        assert_eq!(head(other), before.1);
    }
}

fn for_each_connector(tag: &str, test: impl Fn(&Two)) {
    for connector in CONNECTORS {
        let world = World::new(&format!("renamed-{tag}-{connector}"));
        let two = Two::new(&world, connector);
        test(&two);
    }
}

/// Also what `ren` leaves, which refuses to rename the folder.
#[test]
fn a_store_does_not_take_the_folder_that_a_disconnected_one_left() {
    for_each_connector("disconnected", |two| {
        two.start(WORK, "B", crate::world::PASSPHRASE);
        two.disconnect_and_remove(TASKS);
        two.rename(WORK, TASKS, &THREE);
        two.stops(TASKS);
        // Its own folder makes it go on.
        std::fs::remove_dir_all(two.file(TASKS, REMOTES)).unwrap();
        two.rename(WORK, TASKS, &[REMOTES]);
        two.goes_on_with(TASKS, "B");
    });
}

#[test]
fn a_store_does_not_take_the_folder_that_a_renamed_one_left() {
    for_each_connector("both", |two| {
        two.start(WORK, "B", crate::world::PASSPHRASE);
        two.rename(TASKS, "old.db", &THREE);
        two.rename(WORK, TASKS, &THREE);
        two.stops(TASKS);
        // So does a setup. Its last sync was not with the place of that folder,
        // also when the setup chooses that one.
        two.set_up_again(TASKS, "A");
        let state = std::fs::read(two.file(TASKS, ".sync.json")).unwrap();
        let state: serde_json::Value = serde_json::from_slice(&state).unwrap();
        assert!(state["version"].is_null(), "{state}");
        two.set_up_again(TASKS, "B");
        two.goes_on_with(TASKS, "B");
    });
}

/// `mv` and `Move-Item` say nothing when the folder has to go where one is, and
/// put it inside that one.
#[test]
fn a_store_whose_folder_went_into_the_old_one_stops() {
    for_each_connector("nested", |two| {
        two.start(WORK, "B", crate::world::PASSPHRASE);
        two.disconnect_and_remove(TASKS);
        two.rename(WORK, TASKS, &THREE);
        let inside = Path::new(TASKS).with_extension("db.sync.remotes");
        let inside = two.m.dir.join(inside).join("work.db.sync.remotes");
        std::fs::rename(two.file(WORK, REMOTES), inside).unwrap();
        two.stops(TASKS);
    });
}

/// It stopped before too, but only when there was a copy to open.
#[test]
fn a_store_with_another_passphrase_does_not_fill_the_place_of_an_earlier_one() {
    for_each_connector("passphrase", |two| {
        two.start(WORK, "B", "quite another passphrase than the first");
        two.disconnect_and_remove(TASKS);
        two.rename(WORK, TASKS, &THREE);
        std::fs::remove_dir_all(two.place("A")).unwrap();
        std::fs::create_dir_all(two.place("A")).unwrap();
        two.stops(TASKS);
    });
}

#[test]
fn a_store_that_takes_its_folder_along_goes_on() {
    for_each_connector("along", |two| {
        two.start(WORK, "B", crate::world::PASSPHRASE);
        let all = ["", ".sync.json", ".sync.key", REMOTES];
        two.rename(TASKS, "old.db", &all);
        two.rename(WORK, TASKS, &all);
        two.goes_on_with(TASKS, "B");
        two.goes_on_with("old.db", "A");
        // A disconnect leaves the folder, and the setup after it takes that.
        for ending in [".sync.json", ".sync.key"] {
            std::fs::remove_file(two.file(TASKS, ending)).unwrap();
        }
        two.set_up_again(TASKS, "B");
        two.goes_on_with(TASKS, "B");
        // One that fails puts back what makes the two belong together.
        let in_a_file = format!("path={}", two.file(TASKS, "/in it").display());
        let args = ["sync", "setup", two.connector, "--set", &in_a_file];
        assert_ne!(two.run(TASKS, &args).0, 0);
        two.goes_on_with(TASKS, "B");
    });
}
