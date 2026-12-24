//! A store's sync, setup and disconnect run one at a time (D337), and so does
//! what uses the settings that several stores share (D374).

use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use tasqx_core::{ApiError, ErrorCode};

use super::io_error;
use super::journal;
use super::kept_in::KeptIn;
use super::state::{lock_path, State};
use super::turns;

/// How long a sync, a setup or a disconnect waits for a lock before it is
/// refused.
pub(crate) const WAIT: Duration = Duration::from_secs(5);

/// How long a sync by hand waits for an automatic one that is sending (D366).
/// Cut off there it could leave the lock of the folder behind, which refuses
/// every push for 150 seconds. A push of some megabytes takes seconds, and one
/// that waits for the push of another computer 30.
const WAIT_FOR_A_PUSH: Duration = Duration::from_secs(120);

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
/// The store's (`<store>.sync.lock`) is all that a store with settings of its
/// own needs. One that is still in the folder that stores share takes that of
/// the connector there (`remotes/<name>.lock`) too, always after its own. The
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
        SyncLock::store_within(Waits::of(WAIT), store, refused)
    }

    /// The same for a sync.
    pub(super) fn store_by(by: By, store: &Path, refused: &str) -> Result<SyncLock, ApiError> {
        SyncLock::store_within(by.waits(), store, refused)
    }

    fn store_within(waits: Waits, store: &Path, refused: &str) -> Result<SyncLock, ApiError> {
        let lock = take(&lock_path(store), waits, "this store's sync", refused)?;
        journal::recover(store, refused)?;
        Ok(lock)
    }

    /// The lock that `state`, the one of `store`, needs besides that of the store.
    pub(crate) fn shared(
        store: &Path,
        state: &State,
        refused: &str,
    ) -> Result<Option<SyncLock>, ApiError> {
        SyncLock::shared_within(Waits::of(WAIT), store, state, refused)
    }

    /// The same for a sync.
    pub(super) fn shared_by(
        by: By,
        store: &Path,
        state: &State,
        refused: &str,
    ) -> Result<Option<SyncLock>, ApiError> {
        SyncLock::shared_within(by.waits(), store, state, refused)
    }

    fn shared_within(
        waits: Waits,
        store: &Path,
        state: &State,
        refused: &str,
    ) -> Result<Option<SyncLock>, ApiError> {
        match state.kept_in {
            KeptIn::Own => Ok(None),
            KeptIn::Shared => {
                SyncLock::connector_within(waits, store, &state.connector, refused).map(Some)
            }
        }
    }

    /// The lock on the settings the connector `name` keeps in `remotes/<name>`
    /// beside the store, which the stores in that directory shared up to 0.19.0
    /// (#229). Taken with the store's held, never before it. Once it is held, those settings are put back when a setup of any of these
    /// stores was stopped halfway (D351).
    pub(super) fn connector(store: &Path, name: &str, refused: &str) -> Result<SyncLock, ApiError> {
        SyncLock::connector_within(Waits::of(WAIT), store, name, refused)
    }

    fn connector_within(
        waits: Waits,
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
        let lock = take(&path, waits, &what, refused)?;
        journal::put_back_shared(store, name, refused)?;
        Ok(lock)
    }
}

/// How long to wait for a lock.
#[derive(Debug, Clone, Copy)]
struct Waits {
    any: Duration,
    /// For an automatic sync that says it cannot stop halfway, when that is
    /// longer.
    busy: Option<Duration>,
}

impl Waits {
    const fn of(any: Duration) -> Waits {
        Waits { any, busy: None }
    }
}

impl By {
    fn waits(self) -> Waits {
        match self {
            By::Person => Waits {
                any: WAIT,
                busy: Some(WAIT_FOR_A_PUSH),
            },
            By::Itself => Waits::of(Duration::ZERO),
        }
    }
}

fn connector_lock_path(store: &Path, name: &str) -> Result<PathBuf, ApiError> {
    Ok(KeptIn::Shared.dir(store, name)?.with_extension("lock"))
}

/// The locks of a sync of `store`, which has `state`.
pub(super) fn locks(store: &Path, state: &State) -> Result<Vec<PathBuf>, ApiError> {
    let mut locks = vec![lock_path(store)];
    if state.kept_in == KeptIn::Shared {
        locks.push(connector_lock_path(store, &state.connector)?);
    }
    Ok(locks)
}

/// Lock `path`, waiting for whoever holds it; `what` names the holder in the
/// refusal.
fn take(path: &Path, waits: Waits, what: &str, refused: &str) -> Result<SyncLock, ApiError> {
    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)
        .map_err(io_error(format!("cannot open {}", path.display())))?;
    let mut patience = Patience::new(waits);
    let mut turn = None;
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(SyncLock { _file: file }),
            Err(TryLockError::WouldBlock) => {}
            Err(TryLockError::Error(e)) => {
                return Err(io_error(format!("cannot lock {}", path.display()))(e))
            }
        }
        if let Some(wait) = patience.ran_out(turns::is_busy(path)) {
            return Err(refusal(wait, what, refused));
        }
        turns::say_so(path, &mut turn);
        std::thread::sleep(POLL);
    }
}

/// How much longer somebody waits for a lock. As long as its holder is busy,
/// that is the longer wait, once for all who are; from when it is not, the
/// usual one again, as the next holder can be a sync by hand.
struct Patience {
    waits: Waits,
    /// Since when, and for how long.
    now: (Instant, Duration),
    /// When a holder was first busy.
    busy_since: Option<Instant>,
}

impl Patience {
    fn new(waits: Waits) -> Patience {
        Patience {
            waits,
            now: (Instant::now(), waits.any),
            busy_since: None,
        }
    }

    /// The wait that is over, when one is.
    fn ran_out(&mut self, is_busy: bool) -> Option<Duration> {
        let longer = self.waits.busy.filter(|_| is_busy);
        if let Some(longer) = longer {
            if self.busy_since.is_none() {
                tell_of_the_wait(longer);
            }
            let since = *self.busy_since.get_or_insert_with(Instant::now);
            self.now = (since, longer);
        } else if self.busy_since.is_some_and(|since| since == self.now.0) {
            self.now = (Instant::now(), self.waits.any);
        }
        let (since, wait) = self.now;
        (since.elapsed() >= wait).then_some(wait)
    }
}

fn tell_of_the_wait(longer: Duration) {
    eprintln!(
        "tasqx: an automatic sync is sending or merging and cannot stop halfway. This sync waits \
         for it, at most {} seconds.",
        longer.as_secs()
    );
}

fn refusal(wait: Duration, what: &str, refused: &str) -> ApiError {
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
mod tests;
