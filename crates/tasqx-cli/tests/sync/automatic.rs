//! Automatic sync (D366) through a real `tasqx daemon`, on scratch stores and a
//! scratch folder. Every wait of the daemon's is some hundred times shorter
//! here, so each test polls for what has to happen and none sleeps for it.

use std::ffi::OsStr;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::common;
use crate::tree::Tree;
use crate::world::{as_set_up_by, Machine, Older, World};

/// Far more than any of it takes, on a machine that does ten things at once.
const AT_MOST: Duration = Duration::from_secs(60);

/// Wait until `is_so`; `what` is what did not come.
fn until(what: &str, mut is_so: impl FnMut() -> bool) {
    let began = Instant::now();
    while !is_so() {
        assert!(began.elapsed() < AT_MOST, "never: {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A daemon of one machine, gone with every process it started when dropped.
struct Daemon {
    child: Child,
    socket: String,
}

impl Daemon {
    /// Without the connector's folder, as at a sign-in: it is found beside
    /// `tasqx`.
    fn start(m: &Machine) -> Daemon {
        Daemon::start_with(m, &[])
    }

    fn start_with(m: &Machine, env: &[(&str, &OsStr)]) -> Daemon {
        let socket = match cfg!(windows) {
            true => format!(
                "tasqx-auto-{}",
                m.dir.to_string_lossy().replace(['\\', ':'], "-")
            ),
            false => m.dir.join("d.sock").to_string_lossy().into_owned(),
        };
        let mut command = common::raw_bin(&m.config_dir, &m.dir.join("tasks.db"));
        command
            .env_remove("TASQX_NOW")
            .envs(env.iter().copied())
            .args(["daemon", "--socket", &socket, "--sync-faster", "300"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(std::fs::File::create(m.dir.join("daemon.log")).unwrap());
        let child = command.spawn().expect("spawn tasqx daemon");
        let daemon = Daemon { child, socket };
        until("the daemon answers", || {
            daemon.run(m, &["config", "store"]).2.is_empty()
        });
        daemon
    }

    /// Run a command through this daemon.
    fn run(&self, m: &Machine, args: &[&str]) -> (i32, String, String) {
        let mut command: Command = common::raw_bin(&m.config_dir, &m.dir.join("tasks.db"));
        command.env("NO_COLOR", "1").env("PATH", &m.world.path_var);
        command.args(["--socket", &self.socket]).args(args);
        let out = command.output().expect("run tasqx");
        let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
        (
            out.status.code().unwrap_or(-1),
            text(&out.stdout),
            text(&out.stderr),
        )
    }
}

/// Killed and not asked: each sync under way ends by itself, which is what
/// `a_daemon_that_is_killed_leaves_no_sync_behind` proves.
impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Wait until the daemon of `m` has looked again, `times` over: what was due
/// before the last of them has been done.
fn looks_again(m: &Machine, times: usize) {
    let looks = || {
        let log = std::fs::read_to_string(m.dir.join("daemon.log")).unwrap();
        log.matches("automatic sync has looked").count()
    };
    let before = looks();
    until("the daemon looks again", || looks() >= before + times);
}

fn set_up_and_on(m: &Machine) {
    m.set_up();
    m.ok(&["config", "set", "sync.automatic", "true"]);
}

fn automatic(m: &Machine) -> Value {
    m.json(&["sync", "--status"])["automatic"].clone()
}

fn has(m: &Machine, title: &str) -> bool {
    let tasks = m.export()["tasks"].clone();
    tasks
        .as_array()
        .unwrap()
        .iter()
        .any(|t| t["title"] == title)
}

fn head(world: &World) -> String {
    std::fs::read_to_string(world.remote().join("HEAD")).unwrap_or_default()
}

fn blobs(world: &World) -> usize {
    std::fs::read_dir(world.remote().join("snapshots")).map_or(0, Iterator::count)
}

/// No sync of `m` runs, which is when its lock is free.
fn nothing_syncs(m: &Machine) -> bool {
    let lock = std::fs::File::options()
        .write(true)
        .open(m.dir.join("tasks.db.sync.lock"));
    lock.is_ok_and(|lock| lock.try_lock().is_ok())
}

#[test]
fn two_computers_keep_each_other_up_to_date_and_come_to_rest() {
    let world = World::new("auto-two");
    let (a, b) = (world.machine("a"), world.machine("b"));
    a.ok(&["add", "From a"]);
    b.ok(&["add", "From b"]);
    set_up_and_on(&a);
    set_up_and_on(&b);
    let (_at_a, at_b) = (Daemon::start(&a), Daemon::start(&b));
    until("each has the task of the other", || {
        has(&a, "From b") && has(&b, "From a")
    });
    at_b.run(&b, &["add", "Later"]);
    until("a change arrives", || has(&a, "Later"));

    // Each looks at the remote twice more, and neither pushes.
    let looked = || [&a, &b].map(|m| automatic(m)["last"]["at"].clone());
    until("both are at rest", || {
        let before = head(&world);
        for _ in 0..2 {
            let last = looked();
            until("the next look of both", || {
                let now = looked();
                now[0] != last[0] && now[1] != last[1]
            });
        }
        head(&world) == before
    });
    let standing = automatic(&a);
    assert_eq!(standing["on"], true);
    assert_eq!(standing["last"]["did"]["pushed"], false, "{standing}");
    assert!(standing.get("failed").is_none(), "{standing}");
}

#[test]
fn nothing_happens_to_who_did_not_ask() {
    let world = World::new("auto-off");
    let a = world.machine("a");
    a.set_up();
    let daemon = Daemon::start(&a);
    daemon.run(&a, &["add", "Mine alone"]);
    looks_again(&a, 20);
    assert_eq!(blobs(&world), 0);
    assert!(!a.dir.join("tasks.db.sync.auto.json").exists());
    assert_eq!(automatic(&a)["on"], false);
    let (_, said, _) = daemon.run(&a, &["sync", "--status"]);
    assert!(said.contains("sync.automatic true"), "{said}");

    // And it needs no restart to be turned on.
    a.ok(&["config", "set", "sync.automatic", "true"]);
    until("the first copy", || blobs(&world) == 1);
    let (_, said, _) = daemon.run(&a, &["sync", "--status"]);
    assert!(!said.contains("Start `tasqx daemon`"), "{said}");
}

#[test]
fn a_script_is_not_asked() {
    let world = World::new("auto-script");
    let a = world.machine("a");
    let path = format!("path={}", world.remote().display());
    let (code, out, err) = a.run(&["sync", "setup", "dir", "--set", &path]);
    assert_eq!(code, 0, "{err}");
    assert!(!format!("{out}{err}").contains("by itself"), "{out}{err}");
    assert!(!a.config_file().exists());
}

/// Review round 1: cut off in its push, an automatic sync left the lock of the
/// folder behind, and that refused the sync it had made way for.
#[test]
fn a_sync_by_hand_waits_for_a_push_that_has_begun() {
    let world = World::new("auto-hand");
    let a = world.machine("a");
    set_up_and_on(&a);
    // The folder's own lock: whoever pushes waits for it, 30 seconds long.
    let lock = world.remote().join("lock");
    std::fs::write(&lock, "").unwrap();
    let _daemon = Daemon::start(&a);
    until("the automatic one waits to push", || blobs(&world) == 1);
    a.ok(&["add", "By hand"]);
    let said = a.dir.join("said.log");
    let mut by_hand = a.cmd(&["sync"]);
    by_hand.stderr(std::fs::File::create(&said).unwrap());
    let mut by_hand = by_hand.stdout(Stdio::null()).spawn().unwrap();
    until("it says that it waits", || {
        let said = std::fs::read_to_string(&said).unwrap();
        said.contains("This sync waits for it")
    });
    assert_eq!(head(&world), "", "nothing was cut off or sent");
    std::fs::remove_file(&lock).unwrap();
    assert!(by_hand.wait().unwrap().success());
    assert_eq!(blobs(&world), 2, "the one that had begun, and this one");
    let status = a.json(&["sync", "--status"]);
    assert_eq!(status["version"], head(&world).trim(), "{status}");
}

/// Review round 1: the process that the daemon started looked at the setting
/// never, so one that was under way went on and sent.
#[test]
fn a_running_sync_ends_when_it_is_turned_off() {
    let world = World::new("auto-turned-off");
    let a = world.machine("a");
    set_up_and_on(&a);
    a.ok(&["sync"]);
    a.ok(&["add", "New"]);
    a.ok(&["config", "set", "sync.automatic", "false"]);
    let before = head(&world);
    let sync = || {
        // The daemon holds the other end of stdin.
        let mut sync = a.cmd(&["sync", "--automatic"]);
        let mut sync = sync.stdin(Stdio::piped()).spawn().unwrap();
        let daemon = sync.stdin.take();
        let ended = sync.wait().unwrap();
        drop(daemon);
        ended
    };
    assert!(!sync().success());
    assert_eq!(head(&world), before, "nothing was sent");
    assert_eq!(automatic(&a)["failed"], Value::Null, "nothing is wrong");
    a.ok(&["config", "set", "sync.automatic", "true"]);
    assert!(sync().success());
    assert_ne!(head(&world), before);
}

/// Review round 1: up to 0.19.0 the stores in one folder shared the settings of a
/// connector, so the setup of one sent the tasks of the other to its own place.
#[test]
fn a_store_that_another_setup_moved_waits_for_a_person() {
    moved_by_another_setup("dir");
}

/// Review round 2: of a connector that tasqx does not know, only a setup can
/// tell that its settings changed.
#[test]
fn a_store_whose_own_connector_was_moved_waits_too() {
    moved_by_another_setup("own");
}

fn moved_by_another_setup(connector: &str) {
    let world = World::new(&format!("auto-moved-{connector}"));
    if connector != "dir" {
        world.install_as(connector);
    }
    let a = world.machine("a");
    let path = format!("path={}", world.remote().display());
    a.ok(&["sync", "setup", connector, "--set", &path]);
    a.ok(&["config", "set", "sync.automatic", "true"]);
    a.ok(&["sync"]);
    let elsewhere = world.root.join("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    let path = format!("path={}", elsewhere.display());
    let mut other = a.cmd(&["sync", "setup", connector, "--set", &path]);
    as_set_up_by(Older::V0_19, &a.dir.join("tasks.db"), connector);
    let beside = a.dir.join("other.db");
    let other = other.env("TASQX_DB", &beside).output();
    assert!(other.unwrap().status.success());
    as_set_up_by(Older::V0_19, &beside, connector);

    a.ok(&["add", "Private"]);
    let _daemon = Daemon::start_with(&a, &[("PATH", &world.path_var)]);
    until("it stops", || automatic(&a)["failed"].is_object());
    let failed = automatic(&a)["failed"].clone();
    assert_eq!(failed["for_a_person"], true, "{failed}");
    let why = failed["message"].as_str().unwrap();
    assert!(why.contains("cannot tell whether"), "{failed}");

    let before = head(&world);
    let path = format!("path={}", world.remote().display());
    a.ok(&["sync", "setup", connector, "--set", &path]);
    until("a setup gave it its own settings", || {
        head(&world) != before
    });
    assert!(!elsewhere.join("HEAD").exists(), "nothing went there");
}

/// A state file of 0.18.0 does not say where the store synced.
#[test]
fn a_store_that_was_set_up_before_this_waits_for_one_sync_by_hand() {
    let world = World::new("auto-older");
    let a = world.machine("a");
    a.set_up();
    a.ok(&["sync"]);
    as_set_up_by(Older::V0_18, &a.dir.join("tasks.db"), "dir");
    let said = a.ok(&["config", "set", "sync.automatic", "true"]);
    let words: Vec<&str> = said.split_whitespace().collect();
    assert!(words.join(" ").contains("Run `tasqx sync` once"), "{said}");
    a.ok(&["add", "New"]);
    let before = head(&world);
    let _daemon = Daemon::start(&a);
    until("it waits", || automatic(&a)["failed"].is_object());
    assert_eq!(automatic(&a)["failed"]["for_a_person"], true);
    assert_eq!(head(&world), before);
    a.ok(&["sync"]);
    a.ok(&["add", "Newer"]);
    let by_hand = head(&world);
    until("it goes on", || head(&world) != by_hand);
}

/// The daemon alone is killed, as the system does when memory runs out.
#[test]
fn a_daemon_that_is_killed_leaves_no_sync_behind() {
    let world = World::new("auto-killed");
    let a = world.machine("a");
    set_up_and_on(&a);
    let lock = world.remote().join("lock");
    std::fs::write(&lock, "").unwrap();
    let daemon = Daemon::start(&a);
    until("a sync waits to push", || blobs(&world) == 1);
    assert!(!nothing_syncs(&a));
    let below = Tree::under(&daemon.child);
    drop(daemon);
    let began = Instant::now();
    until("it is gone", || nothing_syncs(&a));
    below.wait_until_gone();
    assert!(began.elapsed() < Duration::from_secs(20), "it timed out");
    std::fs::remove_file(&lock).unwrap();
    assert_eq!(head(&world), "", "it did not go on");

    let _again = Daemon::start(&a);
    until("the next daemon goes on", || !head(&world).is_empty());
}

#[cfg(unix)]
#[test]
fn a_stuck_sync_does_not_hold_up_a_daemon_that_stops() {
    let world = World::new("auto-stops");
    let a = world.machine("a");
    set_up_and_on(&a);
    std::fs::write(world.remote().join("lock"), "").unwrap();
    let mut daemon = Daemon::start(&a);
    until("a sync waits to push", || blobs(&world) == 1);
    let process = libc::pid_t::try_from(daemon.child.id()).unwrap();
    // SAFETY: `kill` takes two numbers; nobody has waited for the child.
    unsafe { libc::kill(process, libc::SIGTERM) };
    let began = Instant::now();
    until("the daemon is gone", || {
        daemon.child.try_wait().unwrap().is_some()
    });
    assert!(
        began.elapsed() < Duration::from_secs(20),
        "it waited for it"
    );
    assert!(nothing_syncs(&a));
}

/// It is said once, where somebody looks, and it is tried again when the
/// setup changes.
#[test]
fn what_only_a_person_can_solve_waits_for_that_person() {
    let world = World::new("auto-person");
    let a = world.machine("a");
    a.set_up();
    a.ok(&["sync"]);
    let before = head(&world);
    let mut b = world.machine("b");
    b.passphrase = "quite another passphrase";
    set_up_and_on(&b);
    b.ok(&["add", "Not lost"]);
    let daemon = Daemon::start(&b);
    until("it fails", || automatic(&b)["failed"].is_object());
    // A failure that can go away is tried again after a second here, by the
    // first look after that.
    let failed_at = Instant::now();
    until("that second is over", || {
        failed_at.elapsed() > Duration::from_secs(2)
    });
    looks_again(&b, 5);
    let failed = automatic(&b)["failed"].clone();
    assert_eq!(failed["tries"], 1, "{failed}");
    assert_eq!(failed["for_a_person"], true, "{failed}");
    assert_eq!(head(&world), before, "nothing was pushed over it");

    let (code, out, err) = daemon.run(&b, &["list"]);
    assert_eq!(
        (code, err.as_str()),
        (0, ""),
        "no other command says so: {out}"
    );
    let (_, said, _) = daemon.run(&b, &["sync", "--status"]);
    assert!(said.contains("waits for you"), "{said}");
    assert_no_secret(&b.dir, b.passphrase);

    b.passphrase = a.passphrase;
    b.set_up();
    until("it goes on", || {
        automatic(&b)["failed"].is_null() && head(&world) != before
    });
    a.ok(&["sync"]);
    assert!(has(&a, "Not lost"));
}

/// The remote is where it was and nothing changed here, but the passphrase of
/// this computer no longer opens it.
#[test]
fn a_setup_with_a_wrong_passphrase_is_noticed_without_a_change() {
    let world = World::new("auto-shut");
    let mut a = world.machine("a");
    set_up_and_on(&a);
    a.ok(&["sync"]);
    a.passphrase = "quite another passphrase";
    a.set_up();
    let _daemon = Daemon::start(&a);
    until("it says so", || automatic(&a)["failed"].is_object());
    assert_eq!(automatic(&a)["failed"]["for_a_person"], true);
}

/// Only the key file holds the passphrase.
fn assert_no_secret(dir: &Path, passphrase: &str) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_file() && !path.to_string_lossy().ends_with(".sync.key") {
            let bytes = std::fs::read(&path).unwrap_or_default();
            let text = String::from_utf8_lossy(&bytes);
            assert!(!text.contains(passphrase), "in {}", path.display());
        }
    }
}

/// The remote is away for a while, as a network or a drive is.
#[test]
fn a_remote_that_comes_back_is_synced_again() {
    let world = World::new("auto-away");
    let a = world.machine("a");
    set_up_and_on(&a);
    let _daemon = Daemon::start(&a);
    until("the first copy", || automatic(&a)["last"].is_object());
    let away = world.root.join("away");
    // A push of its own can be in the folder at this moment.
    until("the folder can go", || {
        std::fs::rename(world.remote(), &away).is_ok()
    });
    a.ok(&["add", "Made meanwhile"]);
    until("it fails", || automatic(&a)["failed"].is_object());
    let before = std::fs::read(away.join("HEAD")).unwrap();
    let _ = std::fs::remove_dir_all(world.remote());
    std::fs::rename(&away, world.remote()).unwrap();
    until("it is well again", || automatic(&a)["failed"].is_null());
    until("the change is there", || {
        std::fs::read(world.remote().join("HEAD")).unwrap() != before
    });
}

/// Task #315: written after the sync had let go of its lock, how it ended could
/// land after a disconnect. The report is a pipe here, which holds the sync at
/// the moment that it touches the report.
#[cfg(unix)]
#[test]
fn how_a_sync_ended_is_written_before_it_lets_go_of_the_store() {
    let world = World::new("auto-report");
    let a = world.machine("a");
    set_up_and_on(&a);
    let key = std::fs::read(a.key_file()).unwrap();
    // One by hand that goes well, and an automatic one that does not.
    for (args, key) in [(&["sync"][..], Some(key)), (&["sync", "--automatic"], None)] {
        match key {
            Some(key) => std::fs::write(a.key_file(), key).unwrap(),
            None => std::fs::remove_file(a.key_file()).unwrap(),
        }
        let report = a.dir.join("tasks.db.sync.auto.json");
        let _ = std::fs::remove_file(&report);
        let made = Command::new("mkfifo").arg(&report).status().unwrap();
        assert!(made.success());
        let mut sync = a.cmd(args);
        let mut sync = sync.stdin(Stdio::piped()).spawn().unwrap();
        // `wait` closes it, and an automatic one then ends as with its daemon.
        let _daemon = sync.stdin.take();
        let mut pipe = None;
        until("the sync reads the report", || {
            pipe = open_once_it_is_read(&report);
            pipe.is_some()
        });
        assert!(!nothing_syncs(&a), "{args:?} had let go of the store");
        // With a failure, so that both write it anew: a file, which can be read.
        let earlier = br#"{"failed": {}}"#;
        std::io::Write::write_all(&mut pipe.take().unwrap(), earlier).unwrap();
        sync.wait().unwrap();
        let failed = args.len() == 2;
        assert_eq!(automatic(&a)["failed"].is_object(), failed, "{args:?}");
        std::fs::remove_file(&report).unwrap();
    }
}

/// The end of a pipe to write in, once somebody has opened the other.
#[cfg(unix)]
fn open_once_it_is_read(pipe: &Path) -> Option<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    let mut open = std::fs::File::options();
    open.write(true).custom_flags(libc::O_NONBLOCK);
    open.open(pipe).ok()
}

/// Task #315: a sync that the daemon starts leads a group, and one that gives
/// way ends its connector by that group. It killed itself with it, and could not
/// be told from one that the system killed.
#[cfg(unix)]
#[test]
fn a_sync_that_gives_way_says_so_and_takes_its_connector_along() {
    let world = World::new("auto-gives-way");
    world.install_as("own");
    let a = world.machine("a");
    let path = format!("path={}", world.remote().display());
    a.ok(&["sync", "setup", "own", "--set", &path]);
    a.ok(&["config", "set", "sync.automatic", "true"]);
    let pulls = world.root.join("pulls");
    hangs(&world.root.join("bin").join("tasqx-remote-own"), &pulls);

    let mut sync = a.cmd(&["sync", "--automatic"]);
    std::os::unix::process::CommandExt::process_group(&mut sync, 0);
    let mut sync = sync.stdin(Stdio::piped()).spawn().unwrap();
    let _daemon = sync.stdin.take();
    until("it pulls", || pulls.exists());
    let group = -libc::pid_t::try_from(sync.id()).unwrap();
    a.ok(&["config", "set", "sync.automatic", "false"]);
    let ended = sync.wait().unwrap();
    assert_eq!(ended.code(), Some(75), "{ended}");
    // SAFETY: `kill` takes two numbers; signal 0 only asks whether the group has
    // a process.
    until("its group is gone", || unsafe { libc::kill(group, 0) } != 0);
}

/// Make `connector` one that says in `pulls` that it was started, and stays. What
/// it waits for has no tie to its `tasqx` but the group. Another process writes
/// it: a file that this one has open for writing cannot be run.
#[cfg(unix)]
fn hangs(connector: &Path, pulls: &Path) {
    std::fs::remove_file(connector).unwrap();
    let text = format!("#!/bin/sh\nsleep 300 &\n: > '{}'\nwait\n", pulls.display());
    let mut write = Command::new("sh");
    write.args(["-c", "printf %s \"$1\" > \"$0\" && chmod +x \"$0\""]);
    let written = write.arg(connector).arg(text).status().unwrap();
    assert!(written.success());
}
