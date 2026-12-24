//! Where one attempt of a sync works, and what a stopped one leaves there: the
//! store as it is before it is sealed.

use std::path::{Path, PathBuf};

use tasqx_core::ApiError;

use super::io_error;
use super::run_loop::MAX_ATTEMPTS;

/// A directory for one attempt, private to this user, gone when dropped.
pub(super) struct WorkDir(PathBuf);

impl WorkDir {
    pub(super) fn new(root: &Path, attempt: u32) -> Result<WorkDir, ApiError> {
        let dir = root.join(dir_name(std::process::id(), attempt));
        // Never into a directory somebody else made: a leftover of our own
        // (a crashed run under a recycled pid) is cleared first, and then the
        // create is non-recursive, so it fails rather than adopt one.
        let _ = std::fs::remove_dir_all(&dir);
        let mut builder = std::fs::DirBuilder::new();
        builder.recursive(false);
        // On Windows a directory under the user's temp dir is already
        // private to them, so only Unix narrows the mode.
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder
            .create(&dir)
            .map_err(io_error(format!("cannot create {}", dir.display())))?;
        Ok(WorkDir(dir))
    }

    pub(super) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for WorkDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn dir_name(process: u32, attempt: u32) -> String {
    format!("tasqx-sync-{process}-{attempt}")
}

/// How many looks a setup without a person takes at most, each in a directory
/// that is numbered after those of the attempts (`trial.rs`).
const LOOKS: u32 = 1;

/// Remove what a sync, or a setup for the daemon, in `process` left when it was
/// stopped.
pub(super) fn sweep(process: u32) {
    for attempt in 1..=MAX_ATTEMPTS + LOOKS {
        let _ = std::fs::remove_dir_all(std::env::temp_dir().join(dir_name(process, attempt)));
    }
}
