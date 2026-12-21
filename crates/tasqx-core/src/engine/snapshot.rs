//! A task with its side tables, as one read of the store saw them.

use super::*;

/// Statements one whole-relation snapshot runs, independent of task count.
///
/// Seven since D138: tasks, tags, blocked, dependencies, annotations, checks
/// and token measurements. The number is pinned rather than derived so that
/// adding a relation is a decision somebody takes on purpose — the contract
/// this guards is O(1) statements, not O(1) relations.
pub(super) const SNAPSHOT_QUERY_COUNT: usize = 7;

pub(super) struct TaskSnapshot {
    pub(super) task: Task,
    pub(super) tags: Vec<String>,
    pub(super) blocked: bool,
    pub(super) depends_on: Vec<String>,
    pub(super) annotations: Vec<Value>,
    /// D138's acceptance criteria, in `position` order. Gated like
    /// `annotations`: only `store.export` reads the whole relation.
    pub(super) checks: Vec<Value>,
    /// Token measurements in the canonical object shape, oldest first. Loaded
    /// set-based like every other side table — a per-task point query here is
    /// the N+1 the statement-count test exists to forbid.
    pub(super) tokens: Vec<Value>,
    /// D170: the uuid of the task a recurrence spawned this one from.
    pub(super) spawned_from: Option<String>,
    /// D236: the stored claim, `(holder, expires)`, live or not — the export
    /// carries it as stored.
    pub(super) claim: Option<(String, String)>,
    /// The instant the snapshot was loaded at, which every read-time fact of
    /// it (wait/schedule release, a claim's liveness) is decided against.
    pub(super) read_at: Timestamp,
}

impl TaskSnapshot {
    /// D236: the holder of the claim, if it is live at [`Self::read_at`].
    pub(super) fn live_claim(&self) -> Option<&str> {
        self.claim
            .as_ref()
            .filter(|(_, until)| task::lease_is_live(until, self.read_at))
            .map(|(by, _)| by.as_str())
    }

    /// The claim facts a filter reads beside [`MatchCtx`].
    pub(super) fn claims(&self) -> ClaimCtx<'_> {
        ClaimCtx {
            claimed_by: self.live_claim(),
        }
    }

    /// The live claim's expiry, beside [`Self::live_claim`]'s holder.
    pub(super) fn live_claim_expires(&self) -> Option<&str> {
        self.live_claim()
            .and(self.claim.as_ref())
            .map(|(_, until)| until.as_str())
    }
}

/// The filter DSL's read view of a snapshot. `task/list_full.rs`,
/// `export/task_rows.rs` and `reports.rs` (twice) each built this by hand from
/// `snapshot.task` plus `snapshot.tags`/`snapshot.blocked` — four byte-identical
/// literals wherever a snapshot needed filtering.
impl<'a> From<&'a TaskSnapshot> for MatchCtx<'a> {
    fn from(snapshot: &'a TaskSnapshot) -> Self {
        let t = &snapshot.task;
        MatchCtx {
            status: t.status,
            priority: t.priority,
            project: t.project.as_deref(),
            tags: &snapshot.tags,
            due: t.due.as_deref(),
            completed: t.completed.as_deref(),
            blocked: snapshot.blocked,
            title: &t.title,
        }
    }
}
