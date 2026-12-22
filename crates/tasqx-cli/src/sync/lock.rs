//! A store's sync, setup and disconnect run one at a time, and so does
//! everything that changes a connector's settings beside it (D337).

use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use tasqx_core::{remote, ApiError, ErrorCode};

use super::connector::remote_error;
use super::io_error;
use super::journal;
use super::state::lock_path;

/// How long a sync, a setup or a disconnect waits for a lock before it is
/// refused.
pub(crate) const WAIT: Duration = Duration::from_secs(5);

/// How often a waiting one tries again.
const POLL: Duration = Duration::from_millis(50);

/// Who a sync is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum By {
    /// Somebody who started it and waits for it.
    Person,
    /// Nobody: the daemon started it (D366). It takes a lock only when it is
    /// free, and lets go of it for a person.
    Itself,
}

/// The operating system's exclusive lock on a lock file, released when
/// dropped, or by the system when the process ends, however it ends.
///
/// There are two, always taken in this order: the store's
/// (`<store>.sync.lock`), then the connector's (`remotes/<name>.lock`). The
/// files themselves are never removed: a process waiting on one would then
/// hold a lock on a file nobody else opens any more, beside one that the next
/// process creates and locks too.
pub(crate) struct SyncLock {
    _file: File,
}

impl SyncLock {
    /// The store's lock, held for the whole of a sync, a setup or a
    /// disconnect. Once it is held, a setup that was stopped halfway is put
    /// back from its journal, so whatever runs next starts from a whole
    /// connection. Refused, it is a retryable `conflict` ending in `refused`.
    pub(crate) fn store(store: &Path, refused: &str) -> Result<SyncLock, ApiError> {
        SyncLock::store_by(By::Person, store, refused)
    }

    pub(super) fn store_by(by: By, store: &Path, refused: &str) -> Result<SyncLock, ApiError> {
        let lock = take(&lock_path(store), by.waits(), "this store's sync", refused)?;
        journal::recover(store, refused)?;
        Ok(lock)
    }

    /// The lock on the settings the connector `name` keeps in `remotes/<name>`
    /// beside the store, which every store in that directory syncing through
    /// `name` shares (#229). Taken with the store's held, never before it. Once
    /// it is held, those settings are put back when a setup of any of these
    /// stores was stopped halfway (D351).
    pub(crate) fn connector(store: &Path, name: &str, refused: &str) -> Result<SyncLock, ApiError> {
        SyncLock::connector_by(By::Person, store, name, refused)
    }

    pub(super) fn connector_by(
        by: By,
        store: &Path,
        name: &str,
        refused: &str,
    ) -> Result<SyncLock, ApiError> {
        let path = connector_lock_path(store, name)?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(io_error(format!("cannot create {}", parent.display())))?;
        }
        let what = format!("a store that shares the `{name}` connector's settings with this one");
        let lock = take(&path, by.waits(), &what, refused)?;
        journal::put_back_shared(store, name, refused)?;
        Ok(lock)
    }
}

impl By {
    fn waits(self) -> Duration {
        match self {
            By::Person => WAIT,
            By::Itself => Duration::ZERO,
        }
    }
}

fn connector_lock_path(store: &Path, name: &str) -> Result<PathBuf, ApiError> {
    let dir = remote::state_dir(store, name).map_err(remote_error)?;
    Ok(dir.with_file_name(format!("{name}.lock")))
}

/// Where somebody who waits for the lock at `lock` says so (D366).
fn turn_of(lock: &Path) -> PathBuf {
    lock.with_extension("turn")
}

/// Where to look for somebody who waits for a lock of this sync.
pub(super) fn turns(store: &Path, name: &str) -> Result<Vec<PathBuf>, ApiError> {
    let locks = [lock_path(store), connector_lock_path(store, name)?];
    Ok(locks.iter().map(|lock| turn_of(lock)).collect())
}

/// Whether somebody waits at `turn`: they share a lock on it for as long as
/// they do, which the system lets go of when they are gone.
pub(super) fn somebody_waits(turn: &Path) -> bool {
    let file = File::options().write(true).open(turn);
    file.is_ok_and(|file| matches!(file.try_lock(), Err(TryLockError::WouldBlock)))
}

/// Say at `turn` that somebody waits, once. It is told to an automatic sync
/// alone, so what fails here only makes the wait longer.
fn say_so(turn: &Path, said: &mut Option<File>) {
    if said.is_none() {
        let options = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(turn);
        *said = options.ok().filter(|file| file.try_lock_shared().is_ok());
    }
}

/// Lock `path`, waiting up to `wait` for whoever holds it; `what` names the
/// holder in the refusal.
fn take(path: &Path, wait: Duration, what: &str, refused: &str) -> Result<SyncLock, ApiError> {
    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)
        .map_err(io_error(format!("cannot open {}", path.display())))?;
    let started = Instant::now();
    let mut turn = None;
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(SyncLock { _file: file }),
            Err(TryLockError::WouldBlock) if started.elapsed() < wait => {
                say_so(&turn_of(path), &mut turn);
                std::thread::sleep(POLL);
            }
            Err(TryLockError::WouldBlock) => return Err(busy(wait, what, refused)),
            Err(TryLockError::Error(e)) => {
                return Err(io_error(format!("cannot lock {}", path.display()))(e))
            }
        }
    }
}

fn busy(wait: Duration, what: &str, refused: &str) -> ApiError {
    ApiError::new(
        ErrorCode::Conflict,
        format!(
            "sync: another tasqx is syncing, setting up or disconnecting {what} and did not \
             finish within {} seconds, so {refused}; try again once it has",
            wait.as_secs()
        ),
        Some(serde_json::json!({ "retryable": true })),
    )
}

#[cfg(test)]
mod tests {
    use super::super::tests::scratch;
    use super::*;

    #[test]
    fn a_second_holder_waits_then_is_refused_and_gets_it_once_the_first_lets_go() {
        let store = scratch("lock").join("tasks.db");
        let first = SyncLock::store(&store, "nothing was synced").unwrap();
        let started = Instant::now();
        let wait = Duration::from_millis(200);
        let e = take(&lock_path(&store), wait, "x", "nothing was set up").err();
        let e = e.expect("held");
        assert!(started.elapsed() >= wait, "it waited");
        assert_eq!(e.code, ErrorCode::Conflict);
        assert!(e.is_retryable());
        assert!(e
            .message
            .ends_with("so nothing was set up; try again once it has"));
        drop(first);
        // Not at once: a child that another test starts right now has a copy of
        // every open file until it runs its program, and so of the lock (#269).
        take(&lock_path(&store), WAIT, "x", "nothing was set up").unwrap();
        assert!(lock_path(&store).is_file(), "the file stays");
    }

    /// D366: how an automatic sync hears that a person waits for its lock.
    #[test]
    fn whoever_waits_says_so_until_it_has_the_lock_or_gives_up() {
        let store = scratch("lock-turn").join("tasks.db");
        let turn = turn_of(&lock_path(&store));
        assert_eq!(turn, store.with_file_name("tasks.db.sync.turn"));
        let held = SyncLock::store_by(By::Itself, &store, "x").unwrap();
        assert!(SyncLock::store_by(By::Itself, &store, "x").is_err());
        assert!(!turn.exists(), "one that does not wait says nothing");
        let waiting = {
            let store = store.clone();
            std::thread::spawn(move || SyncLock::store(&store, "nothing was synced"))
        };
        let started = Instant::now();
        while !somebody_waits(&turn) {
            assert!(started.elapsed() < WAIT, "nobody said so");
            std::thread::sleep(Duration::from_millis(10));
        }
        drop(held);
        let _theirs = waiting.join().unwrap().expect("it is their turn");
        assert!(!somebody_waits(&turn), "nobody waits any more");
    }

    /// Review round 1: with `WAIT` at zero every other test still passed.
    #[test]
    fn a_lock_let_go_within_the_wait_is_taken_and_not_refused() {
        let store = scratch("lock-wait").join("tasks.db");
        let first = SyncLock::store(&store, "nothing was synced").unwrap();
        let letting_go = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(500));
            drop(first);
        });
        SyncLock::store(&store, "nothing was set up").expect("it waits for the holder");
        letting_go.join().unwrap();
    }

    #[test]
    fn the_connector_lock_sits_beside_its_folder_and_is_one_for_two_stores() {
        let dir = scratch("lock-connector");
        let a = SyncLock::connector(&dir.join("a.db"), "dir", "nothing was set up").unwrap();
        assert!(dir.join("remotes").join("dir.lock").is_file());
        let path = dir.join("remotes").join("dir.lock");
        let e = take(&path, Duration::ZERO, "x", "nothing was set up").err();
        assert_eq!(e.expect("one lock for both").code, ErrorCode::Conflict);
        drop(a);
    }
}
