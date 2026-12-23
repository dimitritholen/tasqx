//! The loop of pull, merge, export and push, and its attempts.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::Value;
use tasqx_core::remote::{self, Connector, PushOutcome, Snapshot};
use tasqx_core::ApiError;

use crate::backend::Backend;

use super::automatic::{self, Gate, News};
use super::connector::remote_error;
use super::io_error;
use super::lock::By;
use super::renumbered::Record;
use super::seal::SyncKey;
use super::snapshots::{export, merge, open_snapshots, push_snapshot, same_store, Pulled};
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

/// Remove what a sync in `process` left when it was stopped: the store as it is
/// before it is sealed.
pub(super) fn sweep(process: u32) {
    for attempt in 1..=MAX_ATTEMPTS {
        let _ = std::fs::remove_dir_all(std::env::temp_dir().join(dir_name(process, attempt)));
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
    pub(super) by: By,
    /// Whether the store changed since its last sync. Only an automatic sync
    /// looks.
    pub(super) changed_here: bool,
    /// The last event of the log that is accounted for: the remote holds it, or
    /// a merge of this sync wrote it.
    known: Option<String>,
    /// Asked before each merge and push.
    pub(super) gate: Arc<Gate>,
}

impl Tally {
    /// Nothing merged yet, for the store that `before` is the state of.
    pub(super) fn new(store: &Path, before: State) -> Tally {
        Tally {
            snapshots: 0,
            tasks_new: 0,
            tasks_updated: 0,
            renumbered: Record::new(store, before),
            by: By::Person,
            changed_here: false,
            known: None,
            gate: Arc::new(Gate::open()),
        }
    }

    pub(super) fn by(self, by: By) -> Tally {
        Tally { by, ..self }
    }

    pub(super) fn through(self, gate: &Arc<Gate>) -> Tally {
        Tally {
            gate: Arc::clone(gate),
            ..self
        }
    }

    /// `last`, and all before it, is accounted for.
    pub(super) fn sees(&mut self, last: Option<&str>) {
        self.known = last.map(str::to_string);
    }

    /// The log ends in `last`. When that is not what is accounted for, somebody
    /// did something here, which is still to be sent.
    pub(super) fn finds(&mut self, last: Option<&str>) {
        self.changed_here |= last.unwrap_or_default() != self.known.as_deref().unwrap_or_default();
        self.sees(last);
    }

    /// Only what the merge wrote itself is no change of this store. A daemon
    /// from before it said so leaves that open, and then it is one.
    fn finds_around(&mut self, result: &Value) {
        self.finds(result["log_before"].as_str());
        self.sees(result["log_after"].as_str());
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
        self.finds_around(result);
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
    /// The last event of the log that the remote holds.
    pub(super) event: String,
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
    if tally.by == By::Itself {
        automatic::may_go_on(be, tally)?;
    }
    for attempt in 1..=MAX_ATTEMPTS {
        let work = WorkDir::new(work_root, attempt)?;
        if let Some(synced) = one_attempt(be, remote, &work, key, tally)? {
            return Ok(Synced {
                attempts: attempt,
                ..synced
            });
        }
    }
    Err(ApiError::conflict(format!(
        "sync: another machine pushed during each of {MAX_ATTEMPTS} attempts, so nothing was \
         pushed. Everything pulled is merged into this store and kept; run `tasqx sync` again"
    )))
}

/// Pull, merge, export and push, once. `None`: another machine pushed first.
fn one_attempt(
    be: &mut Backend,
    remote: &dyn Remote,
    work: &WorkDir,
    key: &SyncKey,
    tally: &mut Tally,
) -> Result<Option<Synced>, ApiError> {
    let found = remote.pull(&work.0.join("pull")).map_err(remote_error)?;
    let news = match tally.by {
        By::Person => News::There,
        By::Itself => automatic::has_news(tally, &found)?,
    };
    let head = found.first().map(|s| s.version.clone());
    let ended = |version, event, pushed| Synced {
        version,
        event,
        pushed,
        attempts: 1,
    };
    if let (News::None, Some(version)) = (news, &head) {
        // The event that it began with: one that came since is not pushed.
        let event = tally.renumbered.state.event.clone().unwrap_or_default();
        return Ok(Some(ended(version.clone(), event, false)));
    }
    let pulled = open_snapshots(remote.folder(), &work.0, found, key)?;
    for snapshot in pulled.iter().filter(|_| news == News::There) {
        let gate = Arc::clone(&tally.gate);
        // Until its numbers are written down: no later sync would name them.
        let _hold = gate.hold()?;
        let result = merge(be, snapshot)?;
        tally.add(be, &result);
    }
    // Before the export: one that comes between the two is in it, and is pushed
    // once more. The other way round it would be missed.
    let event = automatic::last_event(be)?;
    tally.finds(Some(&event));
    let (doc, export) = export(be, &work.0)?;
    if let [only] = pulled.as_slice() {
        if !has_to_push(tally, only, &export) {
            return Ok(Some(ended(only.version.clone(), event, false)));
        }
    }
    let hold = tally.gate.hold()?;
    let outcome = push_snapshot(remote, &work.0, &doc, head.as_deref(), key)?;
    Ok(match outcome {
        PushOutcome::Pushed { version } => {
            hold.has_sent();
            Some(ended(version, event, true))
        }
        PushOutcome::Conflict => None,
    })
}

/// Whether the remote, which holds `only`, lacks something of this store.
fn has_to_push(tally: &Tally, only: &Pulled, export: &Value) -> bool {
    let by_the_log = tally.by == By::Itself && !tally.changed_here;
    !same_store(&only.doc, export) && (!by_the_log || automatic::has_more(export, &only.doc))
}
