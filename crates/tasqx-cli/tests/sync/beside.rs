//! Task #229: two stores in one directory. What one does with its sync changes
//! nothing about the sync of the other.

use std::path::PathBuf;

use crate::world::{as_set_up_by, Machine, Older, World};

/// The stores `a.db` and `b.db` in one directory, each to sync with a folder of
/// its own.
struct Beside<'w> {
    m: Machine<'w>,
}

impl<'w> Beside<'w> {
    fn new(world: &'w World) -> Beside<'w> {
        let of = Beside {
            m: world.machine("m"),
        };
        for store in ["a", "b"] {
            of.ok(store, &["init", store]);
            of.ok(store, &["add", &format!("Task of {store}")]);
        }
        of
    }

    /// The files of the store `name`: `ending` is that of one beside it.
    fn file(&self, name: &str, ending: &str) -> PathBuf {
        self.m.dir.join(format!("{name}.db{ending}"))
    }

    fn run(&self, store: &str, args: &[&str]) -> (i32, String, String) {
        let mut cmd = self.m.cmd(args);
        let out = cmd.env("TASQX_DB", self.file(store, "")).output().unwrap();
        let text = |bytes| String::from_utf8_lossy(bytes).into_owned();
        let code = out.status.code().unwrap_or(-1);
        (code, text(&out.stdout), text(&out.stderr))
    }

    fn ok(&self, store: &str, args: &[&str]) -> String {
        let (code, out, err) = self.run(store, args);
        assert_eq!(code, 0, "{store}: tasqx {args:?} failed:\n{out}\n{err}");
        out
    }

    /// The folder that `place` names.
    fn place(&self, place: &str) -> PathBuf {
        let folder = self.m.world.root.join(place);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    fn set_up(&self, store: &str, connector: &str, place: &str) {
        let path = format!("path={}", self.place(place).display());
        self.ok(store, &["sync", "setup", connector, "--set", &path]);
    }

    /// The same by an older tasqx, and one sync by it.
    fn set_up_by(&self, older: Older, store: &str, connector: &str, place: &str) {
        self.set_up(store, connector, place);
        self.ok(store, &["sync"]);
        as_set_up_by(older, &self.file(store, ""), connector);
    }

    /// Sync `store` with something new: it has to change `place` and no other of
    /// `places`.
    fn goes_to(&self, store: &str, place: &str, others: &[&str]) {
        self.ok(store, &["add", &format!("Another one of {store}")]);
        let of = |places: &[&str]| places.iter().map(|p| self.head(p)).collect::<Vec<_>>();
        let (before, theirs) = (self.head(place), of(others));
        self.ok(store, &["sync"]);
        assert_ne!(self.head(place), before, "{store} went to {place}");
        assert_eq!(of(others), theirs, "{store} went nowhere else");
    }

    /// A sync of `store` stops, says what to do and sends nothing.
    fn is_refused(&self, store: &str, places: &[&str]) {
        let of = || places.iter().map(|p| self.head(p)).collect::<Vec<_>>();
        let before = of();
        let (code, _, err) = self.run(store, &["sync"]);
        assert_eq!(code, 2, "{err}");
        assert!(err.contains("Run `tasqx sync setup`"), "{err}");
        assert_eq!(of(), before);
    }

    fn head(&self, place: &str) -> Option<String> {
        std::fs::read_to_string(self.place(place).join("HEAD")).ok()
    }

    /// What the store `store` lists.
    fn titles(&self, store: &str) -> String {
        self.ok(store, &["list"])
    }
}

/// `own` stands for any connector that somebody wrote.
const CONNECTORS: [&str; 2] = ["dir", "own"];

#[test]
fn a_setup_of_one_store_does_not_move_the_other() {
    for connector in CONNECTORS {
        let world = World::new(&format!("beside-{connector}"));
        world.install_as("own");
        let two = Beside::new(&world);
        two.set_up("a", connector, "place-a");
        two.ok("a", &["sync"]);
        two.set_up("b", connector, "place-b");
        two.ok("b", &["sync"]);
        two.goes_to("a", "place-a", &["place-b"]);
        two.goes_to("b", "place-b", &["place-a"]);
        assert!(!two.titles("a").contains("of b"));
        assert!(!two.titles("b").contains("of a"));
    }
}

/// The upgrade asks for nothing, and the setup of a store that comes later
/// changes nothing either.
fn goes_on_where_it_was(older: Older, connector: &str) {
    let world = World::new(&format!("beside-{connector}-{}", older as u8));
    world.install_as("own");
    let two = Beside::new(&world);
    two.set_up_by(older, "a", connector, "place-a");
    let config = two.m.dir.join("remotes").join(connector);
    let config = config.join("config.json");
    let settings = std::fs::read(&config).unwrap();

    two.set_up("b", connector, "place-b");
    two.ok("b", &["sync"]);
    two.goes_to("a", "place-a", &["place-b"]);
    two.goes_to("a", "place-a", &["place-b"]);
    assert_eq!(std::fs::read(&config).unwrap(), settings);
}

#[test]
fn a_folder_store_of_0_18_0_goes_on_where_it_was() {
    goes_on_where_it_was(Older::V0_18, "dir");
}

#[test]
fn a_folder_store_of_0_19_0_goes_on_where_it_was() {
    goes_on_where_it_was(Older::V0_19, "dir");
}

#[test]
fn a_custom_store_of_0_18_0_goes_on_where_it_was() {
    goes_on_where_it_was(Older::V0_18, "own");
}

#[test]
fn a_custom_store_of_0_19_0_goes_on_where_it_was() {
    goes_on_where_it_was(Older::V0_19, "own");
}

/// Of the two only `b` was set up last, and 0.19.0 kept where each one went.
#[test]
fn the_older_store_that_another_one_moved_stops_and_the_other_goes_on() {
    for connector in CONNECTORS {
        let world = World::new(&format!("beside-moved-{connector}"));
        world.install_as("own");
        let two = Beside::new(&world);
        two.set_up_by(Older::V0_19, "a", connector, "place-a");
        two.set_up_by(Older::V0_19, "b", connector, "place-b");
        two.is_refused("a", &["place-a", "place-b"]);
        two.goes_to("b", "place-b", &["place-a"]);
        two.set_up("a", connector, "place-a");
        two.goes_to("a", "place-a", &["place-b"]);
        two.goes_to("b", "place-b", &["place-a"]);
        assert!(!two.titles("a").contains("of b"));
    }
}

/// Nobody can tell whose the settings are. The setup of one does not make them
/// those of the other.
#[test]
fn two_stores_of_0_18_0_each_wait_for_a_setup() {
    let world = World::new("beside-both");
    let two = Beside::new(&world);
    two.set_up_by(Older::V0_18, "a", "dir", "place-a");
    two.set_up_by(Older::V0_18, "b", "dir", "place-b");
    let places = ["place-a", "place-b"];
    two.is_refused("a", &places);
    two.is_refused("b", &places);
    two.set_up("b", "dir", "place-b");
    two.goes_to("b", "place-b", &["place-a"]);
    two.is_refused("a", &places);
    two.set_up("a", "dir", "place-a");
    two.goes_to("a", "place-a", &["place-b"]);
}
