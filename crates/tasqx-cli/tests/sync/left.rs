//! D374, review round 1: a store leaves the folder that an older tasqx shared
//! between stores, or tries to. Whoever comes after it must not take the settings
//! there for its own. The older setups are written by hand here, so that nothing
//! in the preparation depends on where this tasqx keeps its settings.

use std::path::{Path, PathBuf};

use serde_json::json;

use crate::world::{Machine, World, PASSPHRASE};

/// `own` stands for any connector that somebody wrote.
const CONNECTORS: [&str; 2] = ["dir", "own"];

/// One store in a directory that can hold others.
struct Store {
    path: PathBuf,
}

impl Store {
    fn new(m: &Machine, name: &str) -> Store {
        let store = Store {
            path: m.dir.join(format!("{name}.db")),
        };
        store.ok(m, &["init", name]);
        store.ok(m, &["add", &format!("Task of {name}")]);
        store
    }

    fn file(&self, ending: &str) -> PathBuf {
        let name = self.path.file_name().unwrap().to_string_lossy();
        self.path.with_file_name(format!("{name}{ending}"))
    }

    fn run(&self, m: &Machine, args: &[&str]) -> (i32, String, String) {
        let out = m.cmd(args).env("TASQX_DB", &self.path).output().unwrap();
        let text = |bytes| String::from_utf8_lossy(bytes).into_owned();
        let code = out.status.code().unwrap_or(-1);
        (code, text(&out.stdout), text(&out.stderr))
    }

    fn ok(&self, m: &Machine, args: &[&str]) -> String {
        let (code, out, err) = self.run(m, args);
        assert_eq!(code, 0, "tasqx {args:?} failed:\n{out}\n{err}");
        out
    }

    /// What `sync setup` of 0.18.0 writes, in its order.
    fn set_up_by_0_18(&self, connector: &str, place: &Path) {
        std::fs::create_dir_all(place).unwrap();
        let settings = self.path.with_file_name("remotes").join(connector);
        std::fs::create_dir_all(&settings).unwrap();
        let config = json!({ "path": place }).to_string();
        std::fs::write(settings.join("config.json"), config).unwrap();
        std::fs::write(self.file(".sync.key"), PASSPHRASE).unwrap();
        let state = json!({ "connector": connector, "version": null, "synced_at": null });
        std::fs::write(self.file(".sync.json"), state.to_string()).unwrap();
    }

    /// Its task is in `place` too, as after a sync.
    fn is_in(&self, m: &Machine, connector: &str, place: &Path) {
        self.set_up_by_0_18(connector, place);
        self.ok(m, &["sync"]);
        let id = self.path.with_file_name("remotes").join(connector);
        let _ = std::fs::remove_file(id.with_extension("setup"));
        self.set_up_by_0_18(connector, place);
    }

    fn set_up(&self, m: &Machine, connector: &str, place: &Path) -> (i32, String, String) {
        let path = format!("path={}", place.display());
        self.run(m, &["sync", "setup", connector, "--set", &path])
    }

    fn move_to(&self, path: PathBuf, endings: &[&str]) -> Store {
        let to = Store { path };
        for ending in endings {
            std::fs::rename(self.file(ending), to.file(ending)).unwrap();
        }
        to
    }

    /// A sync stops with exit 2, `place` stays as it is and no task comes in.
    fn stops(&self, m: &Machine, place: &Path) -> String {
        let (before, tasks) = (head(place), self.ok(m, &["list"]));
        let (code, out, err) = self.run(m, &["sync"]);
        assert_eq!(code, 2, "{out}{err}");
        assert_eq!(head(place), before, "it was sent to {}", place.display());
        assert_eq!(self.ok(m, &["list"]), tasks);
        err
    }
}

fn head(place: &Path) -> Option<String> {
    std::fs::read_to_string(place.join("HEAD")).ok()
}

/// All that 0.18.0 kept beside a store.
const OF_0_18: [&str; 3] = ["", ".sync.json", ".sync.key"];

/// Finding 1: `b` was alone when it got settings of its own, and `a` comes from
/// another directory later.
#[test]
fn an_older_store_that_is_moved_in_does_not_get_the_settings_that_another_left() {
    for connector in CONNECTORS {
        let world = World::new(&format!("left-moved-in-{connector}"));
        world.install_as("own");
        let (here, there) = (world.machine("here"), world.machine("there"));
        let place = world.root.join("place-b");
        let b = Store::new(&here, "b");
        b.is_in(&here, connector, &place);
        let (code, out, err) = b.set_up(&here, connector, &place);
        assert_eq!(code, 0, "{out}{err}");

        let a = Store::new(&there, "a");
        a.set_up_by_0_18(connector, &world.root.join("place-a"));
        let a = a.move_to(here.dir.join("a.db"), &OF_0_18);
        a.stops(&here, &place);
    }
}

/// Finding 2: a sync stopped, and the setup that it asked for could not remove
/// its record, which another program held open. It is put back with the time of
/// now, which is later than that of the settings.
///
/// A busy machine can let a setup finish before the scanner looks. That one says
/// nothing, so it is done over.
#[cfg(windows)]
#[test]
fn a_setup_that_fails_at_its_last_step_does_not_make_the_settings_its_own() {
    assert!(
        (1..=20).any(fails_at_its_last_step),
        "no setup had its record held"
    );
}

/// Whether the scanner held the record of the setup, and then all else is right.
#[cfg(windows)]
fn fails_at_its_last_step(attempt: u32) -> bool {
    let world = World::new(&format!("left-last-step-{attempt}"));
    let m = world.machine("m");
    let (place_a, place_b) = (world.root.join("place-a"), world.root.join("place-b"));
    let (a, b) = (Store::new(&m, "a"), Store::new(&m, "b"));
    b.is_in(&m, "dir", &place_b);
    a.set_up_by_0_18("dir", &place_a);
    std::thread::sleep(std::time::Duration::from_millis(50));
    b.set_up_by_0_18("dir", &place_b);
    std::fs::remove_file(b.file(".sync.json")).unwrap();
    std::fs::remove_file(b.file(".sync.key")).unwrap();
    a.stops(&m, &place_b);

    let scanner = Scanner::of(a.file(".sync.setup"));
    let (code, out, err) = a.set_up(&m, "dir", &place_a);
    if !scanner.held_it() {
        return false;
    }
    assert_eq!(code, 1, "{out}{err}");
    assert!(err.contains("tries again"), "{err}");
    a.stops(&m, &place_b);
    true
}

/// Another program that opens a file once it is there, and keeps it from being
/// removed.
#[cfg(windows)]
struct Scanner {
    done: std::sync::mpsc::Sender<()>,
    held: std::thread::JoinHandle<bool>,
}

#[cfg(windows)]
impl Scanner {
    /// It looks already when this returns.
    fn of(path: PathBuf) -> Scanner {
        use std::os::windows::fs::OpenOptionsExt;
        const READ_AND_WRITE: u32 = 3;
        let (done, is_done) = std::sync::mpsc::channel();
        let (looks, it_looks) = std::sync::mpsc::channel();
        let held = std::thread::spawn(move || {
            let mut open = std::fs::File::options();
            open.read(true).share_mode(READ_AND_WRITE);
            looks.send(()).unwrap();
            while is_done.try_recv().is_err() {
                if let Ok(_file) = open.open(&path) {
                    let _ = is_done.recv();
                    return true;
                }
            }
            false
        });
        it_looks.recv().unwrap();
        Scanner { done, held }
    }

    /// The setup is over: let go of the file, if it ever had it.
    fn held_it(self) -> bool {
        self.done.send(()).unwrap();
        self.held.join().unwrap()
    }
}

/// A setup that fails takes nothing from a store that was always alone.
#[test]
fn an_older_store_that_is_alone_goes_on_after_a_setup_that_failed() {
    for connector in CONNECTORS {
        let world = World::new(&format!("left-failed-{connector}"));
        world.install_as("own");
        let m = world.machine("m");
        let place = world.root.join("place");
        let a = Store::new(&m, "a");
        a.is_in(&m, connector, &place);
        let file = world.root.join("a file");
        std::fs::write(&file, "").unwrap();
        for _ in 0..2 {
            let (code, _, err) = a.set_up(&m, connector, &file.join("in it"));
            assert_ne!(code, 0, "{err}");
        }
        let before = head(&place);
        a.ok(&m, &["add", "One more"]);
        a.ok(&m, &["sync"]);
        assert_ne!(head(&place), before);
        let (code, out, err) = a.set_up(&m, connector, &place);
        assert_eq!(code, 0, "{out}{err}");
        a.ok(&m, &["sync"]);
    }
}

/// Finding 4: what to do is in the words of tasqx, which has no `configure`.
#[test]
fn a_renamed_store_without_its_settings_says_what_to_take_along() {
    for connector in CONNECTORS {
        let world = World::new(&format!("left-renamed-{connector}"));
        world.install_as("own");
        let m = world.machine("m");
        let place = world.remote();
        let a = Store::new(&m, "a");
        let (code, out, err) = a.set_up(&m, connector, &place);
        assert_eq!(code, 0, "{out}{err}");
        a.ok(&m, &["sync"]);

        let c = a.move_to(m.dir.join("c.db"), &OF_0_18);
        let said = c.stops(&m, &place);
        assert!(said.contains("c.db.sync.remotes"), "{said}");
        assert!(said.contains("`tasqx sync setup`"), "{said}");
        assert!(!said.contains("configure"), "{said}");
        a.move_to(m.dir.join("c.db"), &[".sync.remotes"]);
        c.ok(&m, &["sync"]);
    }
}

/// The same for a store of 0.18.0. The folder it had can hold the settings of
/// another store, so nobody is told to bring that.
#[test]
fn an_older_store_that_was_moved_without_its_settings_asks_for_a_setup() {
    for connector in CONNECTORS {
        let world = World::new(&format!("left-behind-{connector}"));
        world.install_as("own");
        let (here, there) = (world.machine("here"), world.machine("there"));
        let place = world.remote();
        let a = Store::new(&there, "a");
        a.set_up_by_0_18(connector, &place);
        let a = a.move_to(here.dir.join("a.db"), &OF_0_18);
        let said = a.stops(&here, &place);
        assert!(said.contains("`tasqx sync setup`"), "{said}");
        assert!(!said.contains("configure"), "{said}");
        a.stops(&here, &place);
    }
}
