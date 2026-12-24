//! What a sync by hand and an automatic one tell each other beside a lock
//! (D366): that somebody waits for it, and that its holder cannot be stopped
//! halfway. Each is a lock on a file of its own, which the system lets go of
//! when the process that said so is gone.

use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};

fn turn_of(lock: &Path) -> PathBuf {
    lock.with_extension("turn")
}

fn busy_of(lock: &Path) -> PathBuf {
    lock.with_extension("busy")
}

fn open(path: &Path) -> Option<File> {
    let mut options = File::options();
    options.create(true).truncate(false).write(true);
    options.open(path).ok()
}

/// Whether another one has `file` locked in a way that shuts `mine` out.
fn is_held(path: &Path, mine: fn(&File) -> Result<(), TryLockError>) -> bool {
    let file = File::options().write(true).open(path);
    file.is_ok_and(|file| matches!(mine(&file), Err(TryLockError::WouldBlock)))
}

/// Whether somebody waits for `lock`.
pub(super) fn somebody_waits(lock: &Path) -> bool {
    is_held(&turn_of(lock), File::try_lock)
}

/// Say that somebody waits for `lock`, once and for as long as `said` lives. It
/// is told to an automatic sync alone, so what fails here only makes the wait
/// longer.
pub(super) fn say_so(lock: &Path, said: &mut Option<File>) {
    if said.is_none() {
        *said = open(&turn_of(lock)).filter(|file| file.try_lock_shared().is_ok());
    }
}

/// Whether the holder of `lock` cannot be stopped halfway now.
pub(super) fn is_busy(lock: &Path) -> bool {
    is_held(&busy_of(lock), File::try_lock_shared)
}

/// Say that the holder of `locks`, who calls this, is busy until the answer is
/// dropped. Another one can be looking at this moment, so it waits for that.
pub(super) fn say_busy(locks: &[PathBuf]) -> Vec<File> {
    let files = locks.iter().filter_map(|lock| open(&busy_of(lock)));
    files.filter(|file| file.lock().is_ok()).collect()
}

fn runs_of(lock: &Path) -> PathBuf {
    lock.with_extension("running")
}

/// Say that a sync runs under `lock`, which the caller holds, until the answer is
/// dropped. A setup and a disconnect hold that lock too, and are no sync (D379).
pub(super) fn say_it_runs(lock: &Path) -> Option<File> {
    open(&runs_of(lock)).filter(|file| file.lock().is_ok())
}

/// Whether a sync runs under `lock`. It takes nothing that a sync waits for.
pub(super) fn is_running(lock: &Path) -> bool {
    is_held(&runs_of(lock), File::try_lock_shared)
}
