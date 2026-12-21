//! Task #178: sync, setup and disconnect of one store never overlap, a setup
//! that fails leaves the previous connection as it was, and a connection to
//! another folder starts without the previous one's version. A sync is held in
//! its push by the folder remote's own lock, in a process of its own.

use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::world::{Machine, World};

/// How many snapshot blobs the folder remote holds.
fn blobs(remote: &Path) -> usize {
    std::fs::read_dir(remote.join("snapshots")).map_or(0, Iterator::count)
}

/// The folder `m`'s `dir` connector points at, from its own settings.
fn connector_folder(m: &Machine) -> String {
    let file = m.dir.join("remotes").join("dir").join("config.json");
    let config: Value = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
    config["path"].as_str().expect("a path").to_string()
}

/// `sync setup dir` pointed at `folder`.
fn set_up_at(m: &Machine, folder: &Path) -> (i32, String, String) {
    std::fs::create_dir_all(folder).unwrap();
    let path = format!("path={}", folder.display());
    m.run(&["sync", "setup", "dir", "--set", &path])
}

/// A `tasqx sync` in a process of its own, held in its push: the remote's
/// lock is taken first, and the sync waits for it once its blob is up.
struct HeldSync {
    child: Child,
    lock: PathBuf,
}

impl HeldSync {
    fn start(m: &Machine, remote: &Path) -> HeldSync {
        let lock = remote.join("lock");
        std::fs::write(&lock, "").unwrap();
        let before = blobs(remote);
        let mut cmd = m.cmd(&["sync"]);
        let child = cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
        let child = child.spawn().expect("spawn tasqx sync");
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

    /// Let the push go on, and how the sync ended.
    fn release(self) -> (Option<i32>, String) {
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
    let (state, key) = (std::fs::read(a.state_file()).unwrap(), a.key_file());
    let Some(hold) = KeyHold::new(&key) else {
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

/// The key file held so it can be read and not replaced, as an editor or a
/// virus scanner holds a file on Windows. On Unix the key becomes a link to a
/// file in a read-only directory, since a write lands on the file behind a
/// link. `None` when this user can write there anyway (root).
#[cfg(windows)]
struct KeyHold {
    _file: std::fs::File,
}

#[cfg(windows)]
impl KeyHold {
    fn new(key: &Path) -> Option<KeyHold> {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_SHARE_READ: u32 = 1;
        let file = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(key)
            .unwrap();
        Some(KeyHold { _file: file })
    }
}

#[cfg(unix)]
struct KeyHold {
    key: PathBuf,
    dir: PathBuf,
}

#[cfg(unix)]
impl KeyHold {
    fn new(key: &Path) -> Option<KeyHold> {
        use std::os::unix::fs::PermissionsExt;
        let dir = key.with_file_name("held");
        std::fs::create_dir(&dir).unwrap();
        std::fs::rename(key, dir.join("key")).unwrap();
        std::os::unix::fs::symlink(dir.join("key"), key).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555)).unwrap();
        let hold = KeyHold {
            key: key.to_path_buf(),
            dir,
        };
        std::fs::write(hold.dir.join("probe"), "")
            .is_err()
            .then_some(hold)
    }
}

#[cfg(unix)]
impl Drop for KeyHold {
    fn drop(&mut self) {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&self.dir, std::fs::Permissions::from_mode(0o755));
        let _ = std::fs::remove_file(&self.key);
        let _ = std::fs::rename(self.dir.join("key"), &self.key);
    }
}
