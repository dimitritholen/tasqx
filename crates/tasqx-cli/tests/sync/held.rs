//! Task #178: sync, setup and disconnect of one store never overlap, a setup
//! that fails leaves the previous connection as it was, and a connection to
//! another folder starts without the previous one's version. A sync is held in
//! its push by the folder remote's own lock, in a process of its own.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::Value;

#[cfg(windows)]
use crate::tree::Tree;
use crate::world::{Machine, World};

/// How many snapshot blobs the folder remote holds.
fn blobs(remote: &Path) -> usize {
    std::fs::read_dir(remote.join("snapshots")).map_or(0, Iterator::count)
}

/// The folder `m`'s `dir` connector points at, from its own settings.
fn connector_folder(m: &Machine) -> String {
    let file = m.settings_of("dir").join("config.json");
    let config: Value = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
    config["path"].as_str().expect("a path").to_string()
}

/// `sync setup dir` pointed at `folder`.
fn set_up_at(m: &Machine, folder: &Path) -> (i32, String, String) {
    std::fs::create_dir_all(folder).unwrap();
    let path = format!("path={}", folder.display());
    m.run(&["sync", "setup", "dir", "--set", &path])
}

/// Start `cmd`, a tasqx that [`kill_with_connector`] can end.
pub(crate) fn spawn(cmd: &mut Command) -> Child {
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(cmd, 0);
    cmd.spawn().expect("spawn tasqx")
}

/// Kill a tasqx and the connector it runs, and return when both are gone. On
/// macOS nothing ties a connector to its tasqx (D337): one that is left would go
/// on with its push, and then remove the lock that the next test step has put
/// there. Windows and Linux end it with tasqx, Windows a moment later (task #509).
pub(crate) fn kill_with_connector(mut child: Child) {
    #[cfg(windows)]
    let below = Tree::under(&child);
    // The group is the child's own, and the connector is in it. Nobody has
    // waited for the child yet, so its number is not another process's.
    #[cfg(unix)]
    let group = -libc::pid_t::try_from(child.id()).unwrap();
    // SAFETY: `kill` takes two numbers and touches no memory of ours.
    #[cfg(unix)]
    unsafe {
        libc::kill(group, libc::SIGKILL);
    }
    let _ = child.kill();
    child.wait().expect("tasqx is gone");
    #[cfg(windows)]
    below.wait_until_gone();
    #[cfg(unix)]
    {
        let started = Instant::now();
        // SAFETY: as above; signal 0 only asks whether the group has a process.
        while unsafe { libc::kill(group, 0) } == 0 {
            let waited = started.elapsed();
            assert!(waited < Duration::from_secs(30), "a connector is left");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

/// A `tasqx sync` in a process of its own, held in its push: the remote's
/// lock is taken first, and the sync waits for it once its blob is up.
pub(crate) struct HeldSync {
    child: Child,
    lock: PathBuf,
}

impl HeldSync {
    pub(crate) fn start(m: &Machine, remote: &Path) -> HeldSync {
        let lock = remote.join("lock");
        std::fs::write(&lock, "").unwrap();
        let before = blobs(remote);
        let mut cmd = m.cmd(&["sync"]);
        let child = spawn(cmd.stdout(Stdio::piped()).stderr(Stdio::piped()));
        let started = Instant::now();
        while blobs(remote) == before {
            assert!(
                started.elapsed() < Duration::from_secs(30),
                "the sync never reached its push"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        HeldSync { child, lock }
    }

    /// End it there, as a closed laptop or `kill` does, and free the remote.
    pub(crate) fn kill(self) {
        kill_with_connector(self.child);
        std::fs::remove_file(&self.lock).unwrap();
    }

    /// Let the push go on to a remote it cannot read, and how the sync ended.
    pub(crate) fn fail(self) -> (Option<i32>, String) {
        let head = self.lock.with_file_name("HEAD");
        let aside = self.lock.with_file_name("aside");
        std::fs::rename(&head, &aside).unwrap();
        std::fs::create_dir(&head).unwrap();
        let ended = self.release();
        std::fs::remove_dir(&head).unwrap();
        std::fs::rename(&aside, &head).unwrap();
        ended
    }

    /// Let the push go on, and how the sync ended.
    pub(crate) fn release(self) -> (Option<i32>, String) {
        std::fs::remove_file(&self.lock).unwrap();
        let out = self.child.wait_with_output().unwrap();
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stderr).into(),
        )
    }
}

/// A machine set up on the world's folder and synced once, with one change
/// since, so its next sync pushes.
fn synced_machine(world: &World) -> Machine<'_> {
    let a = world.machine("a");
    a.set_up();
    a.ok(&["init", "home"]);
    a.ok(&["sync"]);
    a.ok(&["add", "Water the plants"]);
    a
}

/// Task #297: the connector of a killed sync pushed when the lock was gone.
#[test]
fn a_killed_sync_leaves_no_connector_that_goes_on() {
    let world = World::new("held-killed");
    let a = synced_machine(&world);
    let head = world.remote().join("HEAD");
    let before = std::fs::read(&head).unwrap();
    HeldSync::start(&a, &world.remote()).kill();
    // A connector that waits for the lock looks again every 20 ms.
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(std::fs::read(&head).unwrap(), before, "it pushed");
}

#[test]
fn a_setup_while_a_sync_runs_in_another_process_is_refused_and_changes_nothing() {
    let world = World::new("held-setup");
    let a = synced_machine(&world);
    let state = std::fs::read(a.state_file()).unwrap();
    let held = HeldSync::start(&a, &world.remote());

    let (code, _, err) = set_up_at(&a, &world.root.join("elsewhere"));
    assert_eq!(code, 5, "refused as a conflict: {err}");
    assert!(err.contains("nothing was set up"), "{err}");
    assert_eq!(connector_folder(&a), world.remote().display().to_string());
    assert_eq!(std::fs::read(a.state_file()).unwrap(), state);

    let (code, err) = held.release();
    assert_eq!(code, Some(0), "the held sync finishes: {err}");
    let head = std::fs::read_to_string(world.remote().join("HEAD")).unwrap();
    let status = a.json(&["sync", "--status"]);
    assert_eq!(status["version"], head.trim(), "{status}");
}

#[test]
fn a_setup_over_a_corrupt_state_leaves_the_connector_where_it_was() {
    let world = World::new("corrupt-setup");
    let a = synced_machine(&world);
    std::fs::write(a.state_file(), "{ not json").unwrap();

    let (code, _, err) = set_up_at(&a, &world.root.join("elsewhere"));
    assert_ne!(code, 0, "{err}");
    assert!(err.contains("tasks.db.sync.json"), "{err}");
    assert_eq!(connector_folder(&a), world.remote().display().to_string());
}

#[test]
fn a_setup_that_cannot_write_the_key_leaves_the_previous_connection_working() {
    let world = World::new("locked-key");
    let a = synced_machine(&world);
    let state = std::fs::read(a.state_file()).unwrap();
    let Some(hold) = Hold::new(&a.key_file()) else {
        eprintln!("skipped: this user can replace a file nothing should let it replace");
        return;
    };

    let (code, _, err) = set_up_at(&a, &world.root.join("elsewhere"));
    drop(hold);
    assert_ne!(code, 0, "{err}");
    assert!(err.contains("tasks.db.sync.key"), "{err}");
    assert_eq!(connector_folder(&a), world.remote().display().to_string());
    assert_eq!(std::fs::read(a.state_file()).unwrap(), state);
    let synced = a.json(&["sync"]);
    assert_eq!(
        synced["pushed"], true,
        "the old connection still syncs: {synced}"
    );
}

/// Review round 1: a state write that fails after the key was replaced left
/// the new passphrase under the old connection, and its next sync could not
/// open the old folder's snapshot.
#[test]
fn a_setup_that_cannot_write_the_state_puts_the_passphrase_back() {
    let world = World::new("locked-state");
    let mut a = synced_machine(&world);
    let (state, key) = (
        std::fs::read(a.state_file()).unwrap(),
        std::fs::read(a.key_file()).unwrap(),
    );
    let Some(hold) = Hold::new(&a.state_file()) else {
        eprintln!("skipped: this user can replace a file nothing should let it replace");
        return;
    };

    a.passphrase = "another passphrase altogether";
    let (code, _, err) = set_up_at(&a, &world.root.join("elsewhere"));
    drop(hold);
    assert_ne!(code, 0, "{err}");
    assert!(err.contains("tasks.db.sync.json"), "{err}");
    assert_eq!(
        std::fs::read(a.key_file()).unwrap(),
        key,
        "the old passphrase"
    );
    assert_eq!(std::fs::read(a.state_file()).unwrap(), state);
    assert_eq!(connector_folder(&a), world.remote().display().to_string());
    let synced = a.json(&["sync"]);
    assert_eq!(
        synced["pushed"], true,
        "the old connection still syncs: {synced}"
    );
}

#[test]
fn connecting_to_another_folder_starts_without_the_last_sync() {
    let world = World::new("reconnect");
    let a = synced_machine(&world);
    let synced = a.json(&["sync", "--status"]);
    assert!(synced["version"].is_string(), "{synced}");

    let (code, _, err) = set_up_at(&a, &world.remote());
    assert_eq!(code, 0, "{err}");
    let same = a.json(&["sync", "--status"]);
    assert_eq!(
        same["version"], synced["version"],
        "the same folder keeps it"
    );

    let (code, _, err) = set_up_at(&a, &world.root.join("elsewhere"));
    assert_eq!(code, 0, "{err}");
    let fresh = a.json(&["sync", "--status"]);
    assert_eq!(fresh["version"], Value::Null, "{fresh}");
    assert_eq!(fresh["synced_at"], Value::Null, "{fresh}");
}

/// `sync setup dir` at `folder`, killed while its record is on disk.
fn kill_a_setup_at(m: &Machine, folder: &Path) {
    let record = m.dir.join("tasks.db.sync.setup");
    let path = format!("path={}", folder.display());
    for _ in 0..50 {
        let mut cmd = m.cmd(&["sync", "setup", "dir", "--set", &path]);
        let cmd = cmd.stdout(Stdio::null()).stderr(Stdio::null());
        let mut child = spawn(cmd);
        while !record.exists() && child.try_wait().unwrap().is_none() {
            std::thread::sleep(Duration::from_millis(1));
        }
        kill_with_connector(child);
        if record.exists() {
            return;
        }
        // It may have finished, and the next one would then rightly be put back
        // to `folder`.
        m.set_up();
    }
    panic!("every setup ended before it could be killed");
}

/// Task #249: the first store's next command puts back what its killed setup had
/// found, and touches nothing of a setup that a store beside it finished since.
#[test]
fn a_killed_setup_leaves_a_later_setup_of_a_store_beside_it_alone() {
    let world = World::new("killed-beside");
    let a = synced_machine(&world);
    let folder = |name: &str| {
        let folder = world.root.join(name);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    };
    kill_a_setup_at(&a, &folder("killed"));

    let of_b = folder("of-b");
    let path = format!("path={}", of_b.display());
    let mut b = a.cmd(&["sync", "setup", "dir", "--set", &path]);
    let out = b.env("TASQX_DB", a.dir.join("b.db")).output().unwrap();
    assert!(out.status.success(), "{out:?}");
    assert!(a.dir.join("b.db.sync.json").is_file(), "a second store");
    let config = a.dir.join("b.db.sync.remotes/dir/config.json");
    let settings_of_b = std::fs::read(&config).unwrap();

    a.ok(&["sync"]);
    assert_eq!(connector_folder(&a), world.remote().display().to_string());
    assert_eq!(std::fs::read(&config).unwrap(), settings_of_b);
    assert!(!a.dir.join("tasks.db.sync.setup").exists());
}

/// A file held so it can be read and not replaced, as an editor or a virus
/// scanner holds one on Windows. On Unix it becomes a link to a file in a
/// read-only directory, since a write lands on the file behind a link. `None`
/// when this user can write there anyway (root).
#[cfg(windows)]
pub(crate) struct Hold {
    _file: std::fs::File,
}

#[cfg(windows)]
impl Hold {
    pub(crate) fn new(path: &Path) -> Option<Hold> {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_SHARE_READ: u32 = 1;
        let file = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(path)
            .unwrap();
        Some(Hold { _file: file })
    }
}

#[cfg(unix)]
pub(crate) struct Hold {
    path: PathBuf,
    dir: PathBuf,
}

#[cfg(unix)]
impl Hold {
    pub(crate) fn new(path: &Path) -> Option<Hold> {
        use std::os::unix::fs::PermissionsExt;
        let dir = path.with_file_name("held");
        std::fs::create_dir(&dir).unwrap();
        std::fs::rename(path, dir.join("file")).unwrap();
        std::os::unix::fs::symlink(dir.join("file"), path).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555)).unwrap();
        let hold = Hold {
            path: path.to_path_buf(),
            dir,
        };
        std::fs::write(hold.dir.join("probe"), "")
            .is_err()
            .then_some(hold)
    }
}

#[cfg(unix)]
impl Drop for Hold {
    fn drop(&mut self) {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&self.dir, std::fs::Permissions::from_mode(0o755));
        let _ = std::fs::remove_file(&self.path);
        let _ = std::fs::rename(self.dir.join("file"), &self.path);
    }
}
