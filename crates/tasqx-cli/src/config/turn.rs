//! One writer of `config.toml` at a time (D380): a terminal and a daemon both
//! read the whole file and put it back.

use std::fs::{File, TryLockError};
use std::path::Path;
use std::time::{Duration, Instant};

use tasqx_core::ApiError;

/// A writer holds it for one read and one write.
const WAIT: Duration = Duration::from_secs(5);
const POLL: Duration = Duration::from_millis(5);

/// The turn to write, over when dropped, or when the process ends. The lock
/// file stays: whoever waits on a removed one would hold a lock that nobody
/// else sees. `None` where no such file can be made or locked: there the write
/// itself says what is wrong, or goes as it went before.
pub(super) fn take(dir: &Path) -> Result<Option<File>, ApiError> {
    let path = dir.join("config.toml.lock");
    // Not `append`: Windows locks no file that was opened for that alone.
    let mut open = File::options();
    let open = open.create(true).write(true).truncate(false).open(&path);
    let Ok(file) = open else {
        return Ok(None);
    };
    let began = Instant::now();
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(Some(file)),
            Err(TryLockError::Error(_)) => return Ok(None),
            Err(TryLockError::WouldBlock) if began.elapsed() < WAIT => std::thread::sleep(POLL),
            Err(TryLockError::WouldBlock) => return Err(busy(dir)),
        }
    }
}

fn busy(dir: &Path) -> ApiError {
    let path = dir.join("config.toml");
    let message = format!(
        "another tasqx is writing {} and does not finish, so nothing was changed. Try again",
        path.display()
    );
    ApiError::conflict(message)
}
