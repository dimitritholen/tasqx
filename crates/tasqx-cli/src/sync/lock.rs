//! One store's sync, setup and disconnect run one at a time (D337).

use std::fs::{File, TryLockError};
use std::path::Path;
use std::time::{Duration, Instant};

use tasqx_core::{ApiError, ErrorCode};

use super::io_error;
use super::state::lock_path;

/// How long a sync, a setup or a disconnect waits for another one of the same
/// store to end before it is refused.
pub(crate) const WAIT: Duration = Duration::from_secs(5);

/// How often a waiting one tries again.
const POLL: Duration = Duration::from_millis(50);

/// The operating system's exclusive lock on `<store>.sync.lock`, held for the
/// whole of a sync, a setup or a disconnect of that store and released when
/// dropped, or by the system when the process ends, however it ends.
///
/// The file itself is never removed: a process waiting on it would then hold
/// a lock on a file nobody else opens any more, beside one that the next
/// process creates and locks too.
pub(crate) struct SyncLock {
    _file: File,
}

impl SyncLock {
    /// Take the lock, waiting up to [`WAIT`]. Refused, it is a retryable
    /// `conflict` whose message ends in `refused`: what was not done.
    pub(crate) fn take(store: &Path, refused: &str) -> Result<SyncLock, ApiError> {
        SyncLock::take_within(store, WAIT, refused)
    }

    fn take_within(store: &Path, wait: Duration, refused: &str) -> Result<SyncLock, ApiError> {
        let path = lock_path(store);
        let file = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&path)
            .map_err(io_error(format!("cannot open {}", path.display())))?;
        let started = Instant::now();
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(SyncLock { _file: file }),
                Err(TryLockError::WouldBlock) if started.elapsed() < wait => {
                    std::thread::sleep(POLL);
                }
                Err(TryLockError::WouldBlock) => return Err(busy(wait, refused)),
                Err(TryLockError::Error(e)) => {
                    return Err(io_error(format!("cannot lock {}", path.display()))(e))
                }
            }
        }
    }
}

fn busy(wait: Duration, refused: &str) -> ApiError {
    ApiError::new(
        ErrorCode::Conflict,
        format!(
            "sync: another tasqx is syncing, setting up or disconnecting this store's sync and \
             did not finish within {} seconds, so {refused}; try again once it has",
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
        let first = SyncLock::take(&store, "nothing was synced").unwrap();
        let started = Instant::now();
        let wait = Duration::from_millis(200);
        let e = SyncLock::take_within(&store, wait, "nothing was set up").err();
        let e = e.expect("held");
        assert!(started.elapsed() >= wait, "it waited");
        assert_eq!(e.code, ErrorCode::Conflict);
        assert!(e.is_retryable());
        assert!(e
            .message
            .ends_with("so nothing was set up; try again once it has"));
        drop(first);
        SyncLock::take_within(&store, Duration::ZERO, "nothing was set up").unwrap();
        assert!(lock_path(&store).is_file(), "the file stays");
    }
}
