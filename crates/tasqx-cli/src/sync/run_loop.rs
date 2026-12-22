//! The loop of pull, merge, export and push, and its attempts.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde_json::Value;
use tasqx_core::remote::{self, Connector, PushOutcome, Snapshot};
use tasqx_core::ApiError;

use crate::backend::Backend;

use super::io_error;
use super::seal::SyncKey;
use super::snapshots::{export, merge, pull_snapshots, push_snapshot, same_store};

/// Attempts before a sync that keeps losing the race gives up.
pub(super) const MAX_ATTEMPTS: u32 = 3;

/// What a sync needs from a remote. [`Connector`] is the real one; the tests
/// drive the loop through a fake that misbehaves on cue.
pub(super) trait Remote {
    fn pull(&self, out_dir: &Path) -> Result<Vec<Snapshot>, remote::Error>;
    fn push(&self, in_path: &Path, expected: Option<&str>) -> Result<PushOutcome, remote::Error>;
}

impl Remote for Connector {
    fn pull(&self, out_dir: &Path) -> Result<Vec<Snapshot>, remote::Error> {
        Connector::pull(self, out_dir)
    }

    fn push(&self, in_path: &Path, expected: Option<&str>) -> Result<PushOutcome, remote::Error> {
        Connector::push(self, in_path, expected)
    }
}

/// A directory for one attempt, private to this user, gone when dropped.
struct WorkDir(PathBuf);

impl WorkDir {
    fn new(root: &Path, attempt: u32) -> Result<WorkDir, ApiError> {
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
}

impl Drop for WorkDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// What the merges of one sync reported, summed over every attempt. The caller
/// holds it, because the merges stay when the sync fails after them.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Tally {
    pub(super) snapshots: u64,
    pub(super) tasks_new: u64,
    pub(super) tasks_updated: u64,
    /// Each task that got another number here: `{id, from, to}` as
    /// `store.import` answers it (D177), and its `title` from the export.
    pub(super) renumbered: Vec<Value>,
}

impl Tally {
    /// Count one `store.import` result: a task the store did not hold is new;
    /// one it held is updated when the merge took a field or tracked time from
    /// the snapshot (D189's `from_payload`, `tracked_delta_seconds`).
    fn add(&mut self, result: &Value) {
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
        let moved = result.get("renumbered").and_then(Value::as_array);
        self.renumbered.extend(moved.into_iter().flatten().cloned());
    }

    /// Give each renumbered task its title from `export`, this store after the
    /// merges. One that is not in it was folded into an older copy of itself
    /// (D191), so no task has that number and it is not named.
    fn name_renumbered(&mut self, export: &Value) {
        if self.renumbered.is_empty() {
            return;
        }
        let tasks = export.get("tasks").and_then(Value::as_array);
        let titles: HashMap<&str, &Value> = tasks
            .into_iter()
            .flatten()
            .filter_map(|t| Some((t.get("id")?.as_str()?, t.get("title")?)))
            .collect();
        self.renumbered.retain_mut(|moved| {
            let id = moved.get("id").and_then(Value::as_str);
            let title = id.and_then(|id| titles.get(id));
            if let Some(&title) = title {
                moved["title"] = title.clone();
            }
            title.is_some()
        });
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
    for attempt in 1..=MAX_ATTEMPTS {
        let work = WorkDir::new(work_root, attempt)?;
        let pulled = pull_snapshots(remote, &work.0, key)?;
        for snapshot in &pulled {
            let result = merge(be, snapshot)?;
            tally.add(&result);
        }
        let (doc, export) = export(be, &work.0)?;
        tally.name_renumbered(&export);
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
