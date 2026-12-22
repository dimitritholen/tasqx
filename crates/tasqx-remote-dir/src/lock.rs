//! `lock`, the file that is in the folder while a push swaps HEAD.

use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// A lock older than this belongs to a push that died holding it.
pub(super) const STALE: Duration = Duration::from_secs(150);

/// How long a push waits for another one's lock before giving up.
const WAIT: Duration = Duration::from_secs(30);

/// How long a push goes on when the folder refuses the lock file. On Windows a
/// file that another push has just deleted is there for a moment longer, and
/// creating it then is "Access is denied", the same as in a folder that takes no
/// file (task #280).
const DENIED_WAIT: Duration = Duration::from_secs(1);

/// How often a waiting push tries again.
const POLL: Duration = Duration::from_millis(20);

/// The push lock; removed when dropped.
#[derive(Debug)]
pub(super) struct Lock(PathBuf);

impl Lock {
    pub(super) fn acquire(root: &Path) -> Result<Self, String> {
        Self::take(root.join("lock"), || std::thread::sleep(POLL))
    }

    /// Take the lock at `path`, with a `pause` between two attempts.
    fn take(path: PathBuf, mut pause: impl FnMut()) -> Result<Self, String> {
        let started = Instant::now();
        let mut denied_since = None;
        loop {
            let error = match std::fs::File::create_new(&path) {
                Ok(mut f) => {
                    let _ = writeln!(f, "{}", std::process::id());
                    return Ok(Self(path));
                }
                Err(e) => e,
            };
            if error.kind() != ErrorKind::PermissionDenied {
                denied_since = None;
            }
            match error.kind() {
                ErrorKind::AlreadyExists if is_stale(&path) => {
                    let _ = std::fs::remove_file(&path);
                    continue;
                }
                ErrorKind::AlreadyExists if started.elapsed() < WAIT => {}
                ErrorKind::AlreadyExists => {
                    return Err(format!(
                        "another push holds {}; try again shortly",
                        path.display()
                    ))
                }
                ErrorKind::PermissionDenied
                    if cfg!(windows)
                        && denied_since.get_or_insert_with(Instant::now).elapsed()
                            < DENIED_WAIT => {}
                _ => return Err(format!("cannot create {}: {error}", path.display())),
            }
            pause();
        }
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Whether the lock at `path` is older than [`STALE`]. A lock that vanished
/// while we looked is not stale: the next attempt will just take it.
fn is_stale(path: &Path) -> bool {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok())
        .is_some_and(|age| age > STALE)
}

#[cfg(test)]
#[path = "lock/tests.rs"]
mod tests;
