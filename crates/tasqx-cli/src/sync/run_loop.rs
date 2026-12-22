//! The loop of pull, merge, export and push, and its attempts.

use std::path::{Path, PathBuf};

use serde_json::Value;
use tasqx_core::remote::{self, Connector, PushOutcome, Snapshot};
use tasqx_core::ApiError;

use crate::backend::Backend;

use super::io_error;
use super::renumbered::Record;
use super::seal::SyncKey;
use super::snapshots::{export, merge, pull_snapshots, push_snapshot, same_store};
use super::state::State;

/// Attempts before a sync that keeps losing the race gives up.
pub(super) const MAX_ATTEMPTS: u32 = 3;

/// What a sync needs from a remote. [`Connector`] is the real one; the tests
/// drive the loop through a fake that misbehaves on cue.
pub(super) trait Remote {
    fn pull(&self, out_dir: &Path) -> Result<Vec<Snapshot>, remote::Error>;
    fn push(&self, in_path: &Path, expected: Option<&str>) -> Result<PushOutcome, remote::Error>;
    /// Where the snapshots are, when that is a folder.
    fn folder(&self) -> Option<&Path> {
        None
    }
}

/// The remote of a store: its connector, and the folder of `dir`.
pub(super) struct Connected {
    pub(super) connector: Connector,
    pub(super) folder: Option<PathBuf>,
}

impl Remote for Connected {
    fn pull(&self, out_dir: &Path) -> Result<Vec<Snapshot>, remote::Error> {
        self.connector.pull(out_dir)
    }

    fn push(&self, in_path: &Path, expected: Option<&str>) -> Result<PushOutcome, remote::Error> {
        self.connector.push(in_path, expected)
    }

    fn folder(&self) -> Option<&Path> {
        self.folder.as_deref()
    }
}

/// A directory for one attempt, private to this user, gone when dropped.
pub(super) struct WorkDir(PathBuf);

impl WorkDir {
    pub(super) fn new(root: &Path, attempt: u32) -> Result<WorkDir, ApiError> {
        let dir = root.join(format!("tasqx-sync-{}-{attempt}", std::process::id()));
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

/// What the merges of one sync reported, summed over every attempt. The caller
/// holds it, because the merges stay when the sync fails after them.
#[derive(Debug)]
pub(super) struct Tally {
    pub(super) snapshots: u64,
    pub(super) tasks_new: u64,
    pub(super) tasks_updated: u64,
    pub(super) renumbered: Record,
}

impl Tally {
    /// Nothing merged yet, for the store that `before` is the state of.
    pub(super) fn new(store: &Path, before: State) -> Tally {
        Tally {
            snapshots: 0,
            tasks_new: 0,
            tasks_updated: 0,
            renumbered: Record::new(store, before),
        }
    }

    /// Count one `store.import` result: a task the store did not hold is new;
    /// one it held is updated when the merge took a field or tracked time from
    /// the snapshot (D189's `from_payload`, `tracked_delta_seconds`).
    fn add(&mut self, be: &mut Backend, result: &Value) {
        let merged = result
            .get("merged")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or_default();
        let imported = result.get("imported").and_then(Value::as_u64).unwrap_or(0);
        self.snapshots += 1;
        self.tasks_new += imported.saturating_sub(merged.len() as u64);
        self.tasks_updated += merged
            .iter()
            .filter(|m| {
                m.get("from_payload")
                    .and_then(Value::as_array)
                    .is_some_and(|a| !a.is_empty())
                    || m.get("tracked_delta_seconds")
                        .and_then(Value::as_i64)
                        .is_some_and(|d| d != 0)
            })
            .count() as u64;
        self.renumbered.add(be, result);
    }
}

/// How one sync ended.
#[derive(Debug)]
pub(super) struct Synced {
    pub(super) version: String,
    pub(super) pushed: bool,
    pub(super) attempts: u32,
}

/// The loop: pull, merge every snapshot, export, push; again on conflict.
/// The comparison that skips the push is over opened documents: ciphertext
/// differs on every seal.
pub(super) fn run_loop(
    be: &mut Backend,
    remote: &dyn Remote,
    work_root: &Path,
    key: &SyncKey,
    tally: &mut Tally,
) -> Result<Synced, ApiError> {
    tally.renumbered.begin(be);
    for attempt in 1..=MAX_ATTEMPTS {
        let work = WorkDir::new(work_root, attempt)?;
        let pulled = pull_snapshots(remote, &work.0, key)?;
        for snapshot in &pulled {
            let result = merge(be, snapshot)?;
            tally.add(be, &result);
        }
        let (doc, export) = export(be, &work.0)?;
        let head = pulled.first().map(|p| p.version.clone());
        if let [only] = pulled.as_slice() {
            if same_store(&only.doc, &export) {
                return Ok(Synced {
                    version: only.version.clone(),
                    pushed: false,
                    attempts: attempt,
                });
            }
        }
        match push_snapshot(remote, &work.0, &doc, head.as_deref(), key)? {
            PushOutcome::Pushed { version } => {
                return Ok(Synced {
                    version,
                    pushed: true,
                    attempts: attempt,
                })
            }
            PushOutcome::Conflict => continue,
        }
    }
    Err(ApiError::conflict(format!(
        "sync: another machine pushed during each of {MAX_ATTEMPTS} attempts, so nothing was \
         pushed. Everything pulled is merged into this store and kept; run `tasqx sync` again"
    )))
}
