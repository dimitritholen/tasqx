//! A real `tasqx daemon` on a scratch store, and what a test looks at to know
//! what it did. Every wait of the daemon's own sync is some hundred times shorter.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use crate::common;
use crate::tree::Tree;
use crate::world::{Machine, World, CONNECTOR};

/// Far more than any of it takes, on a machine that does ten things at once.
pub(crate) const AT_MOST: Duration = Duration::from_secs(60);

/// Wait until `is_so`; `what` is what did not come.
pub(crate) fn until(what: &str, mut is_so: impl FnMut() -> bool) {
    until_ok(what, || is_so().then_some(()).ok_or_else(String::new));
}

/// The same for what can say why it is not so yet.
fn until_ok(what: &str, mut is_so: impl FnMut() -> Result<(), String>) {
    let began = Instant::now();
    while let Err(why) = is_so() {
        assert!(began.elapsed() < AT_MOST, "never: {what} {why}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A daemon of one machine, gone with every process it started when dropped. A
/// test that failed then prints what it wrote.
pub(crate) struct Daemon {
    pub(crate) child: Child,
    pub(crate) socket: String,
    log: PathBuf,
}

impl Daemon {
    /// Without a connector on the `PATH`, as at a sign-in: it is found beside
    /// `tasqx`.
    pub(crate) fn start(m: &Machine) -> Daemon {
        Daemon::start_with(m, &[])
    }

    pub(crate) fn start_with(m: &Machine, env: &[(&str, &OsStr)]) -> Daemon {
        let socket = match cfg!(windows) {
            true => format!(
                "tasqx-auto-{}",
                m.dir.to_string_lossy().replace(['\\', ':'], "-")
            ),
            false => m.dir.join("d.sock").to_string_lossy().into_owned(),
        };
        let log = m.dir.join("daemon.log");
        let inherited = std::env::var_os("PATH").unwrap_or_default();
        let mut command = common::raw_bin(&m.config_dir, &m.dir.join("tasks.db"));
        command
            .env_remove("TASQX_NOW")
            .env("PATH", without_connectors(&inherited))
            .envs(env.iter().copied())
            .args(["daemon", "--socket", &socket, "--sync-faster", "300"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(std::fs::File::create(&log).unwrap());
        let child = command.spawn().expect("spawn tasqx daemon");
        let mut daemon = Daemon { child, socket, log };
        until_ok("the daemon answers", || {
            let ended = daemon.child.try_wait().unwrap();
            assert!(ended.is_none(), "the daemon ended: {ended:?}");
            let (_, _, err) = daemon.run(m, &["config", "store"]);
            err.is_empty().then_some(()).ok_or(err)
        });
        daemon
    }

    /// Run a command through this daemon.
    pub(crate) fn run(&self, m: &Machine, args: &[&str]) -> (i32, String, String) {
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

/// `path` without each folder that holds a connector. One that is installed goes
/// before the one beside `tasqx`, and the tests are about that one.
fn without_connectors(path: &OsStr) -> OsString {
    let is_one = |name: OsString| name.to_string_lossy().starts_with("tasqx-remote-");
    let has_none = |dir: &std::path::PathBuf| {
        let entries = std::fs::read_dir(dir);
        !entries.is_ok_and(|all| all.flatten().any(|entry| is_one(entry.file_name())))
    };
    std::env::join_paths(std::env::split_paths(path).filter(has_none)).expect("join PATH")
}

#[test]
fn an_installed_connector_is_not_on_the_path_of_a_daemon() {
    let scratch = tasqx_scratch::dir("rig-path");
    let dirs = ["tools", "installed", "not-there"].map(|name| scratch.join(name));
    for dir in &dirs[..2] {
        std::fs::create_dir(dir).unwrap();
    }
    let connector = format!("{CONNECTOR}{}", std::env::consts::EXE_SUFFIX);
    std::fs::write(dirs[1].join(connector), "").unwrap();
    let path = without_connectors(&std::env::join_paths(&dirs).unwrap());
    let left: Vec<_> = std::env::split_paths(&path).collect();
    assert_eq!(left, [dirs[0].clone(), dirs[2].clone()]);
}

/// Killed and not asked: each sync under way ends by itself, which is what
/// `a_daemon_that_is_killed_leaves_no_sync_behind` proves.
impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        if std::thread::panicking() {
            let log = std::fs::read_to_string(&self.log).unwrap_or_default();
            let looks = |line: &&str| !line.ends_with("automatic sync has looked");
            let said: Vec<_> = log.lines().filter(looks).collect();
            eprintln!("{}:\n{}", self.log.display(), said.join("\n"));
        }
    }
}

/// Wait until the daemon of `m` has looked again, `times` over: what was due
/// before the last of them has been done.
pub(crate) fn looks_again(m: &Machine, times: usize) {
    let looks = || {
        let log = std::fs::read_to_string(m.dir.join("daemon.log")).unwrap();
        log.matches("automatic sync has looked").count()
    };
    let before = looks();
    until("the daemon looks again", || looks() >= before + times);
}

pub(crate) fn has(m: &Machine, title: &str) -> bool {
    let tasks = m.export()["tasks"].clone();
    tasks
        .as_array()
        .unwrap()
        .iter()
        .any(|t| t["title"] == title)
}

pub(crate) fn head(world: &World) -> String {
    std::fs::read_to_string(world.remote().join("HEAD")).unwrap_or_default()
}

pub(crate) fn blobs(world: &World) -> usize {
    std::fs::read_dir(world.remote().join("snapshots")).map_or(0, Iterator::count)
}

/// No sync of `m` runs, which is when its lock is free.
pub(crate) fn nothing_syncs(m: &Machine) -> bool {
    let lock = std::fs::File::options()
        .write(true)
        .open(m.dir.join("tasks.db.sync.lock"));
    lock.is_ok_and(|lock| lock.try_lock().is_ok())
}

/// Only the key file holds the passphrase.
pub(crate) fn assert_no_secret(dir: &Path, passphrase: &str) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_file() && !path.to_string_lossy().ends_with(".sync.key") {
            let bytes = std::fs::read(&path).unwrap_or_default();
            let text = String::from_utf8_lossy(&bytes);
            assert!(!text.contains(passphrase), "in {}", path.display());
        }
    }
}

/// What is under a daemon whose sync waits to push: that sync, and its connector.
pub(crate) fn under_a_sync(daemon: &Daemon) -> Tree {
    let below = Tree::under(&daemon.child);
    assert!(below.len() >= 2, "it knows of {} processes", below.len());
    below
}

/// Make `connector` one that says in `pulls` that it was started, and stays. What
/// it waits for has no tie to its `tasqx` but the group. Another process writes
/// it: a file that this one has open for writing cannot be run.
#[cfg(unix)]
pub(crate) fn hangs(connector: &Path, pulls: &Path) {
    std::fs::remove_file(connector).unwrap();
    let text = format!("#!/bin/sh\nsleep 300 &\n: > '{}'\nwait\n", pulls.display());
    let mut write = Command::new("sh");
    write.args(["-c", "printf %s \"$1\" > \"$0\" && chmod +x \"$0\""]);
    let written = write.arg(connector).arg(text).status().unwrap();
    assert!(written.success());
}
