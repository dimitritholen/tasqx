//! Which side tables a bulk snapshot load reads.

use super::*;

/// Which optional side tables a bulk snapshot load should read.
///
/// The bulk loader exists so no reader drifts back to point queries, but
/// "everything, always" made the cheapest reader pay for the most expensive
/// one: `task.list` — the hottest read in the tool, behind every `tasqx list`,
/// the TUI and the HTML report — used the tasks/tags/blocked triple and threw
/// the dependency edge list and every annotation away, after materialising a
/// `serde_json` object per annotation row. That cost scales with a
/// monotonically growing log, not with the page the caller asked for.
///
/// `tasks` and the `blocked` set are NOT gateable: all three bulk readers
/// build a [`MatchCtx`] from them to evaluate the filter, so a variant without
/// them cannot answer the question it was asked. `tags` is, for one reader:
/// `task.list` drops it when its filter names no tag and reads the tags of the
/// page it returns instead (#13), because the tag join over every candidate
/// was the largest single cost of a `next`. `blocked` and the edge list are
/// separate gates on purpose — they are separate statements, and `task.list`
/// needs only the yes/no.
///
/// CAVEAT a follow-up should close: a gated-away part arrives as an EMPTY
/// collection, indistinguishable from a task that genuinely has none. Making
/// that unrepresentable means changing `TaskSnapshot` itself (it lives in
/// `engine/snapshot.rs`), so for now the rule is enforced by call site: only pass a
/// narrow variant from a reader that never touches the gated fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::engine) struct SnapshotParts {
    /// Each task's tags. Every constant below reads them; only
    /// [`SnapshotParts::without_tags`] turns them off (#13).
    pub(super) tags: bool,
    /// Each task's full dependency edge list (`store.export` trims edges
    /// leaving the exported set, so the yes/no `blocked` flag is not enough).
    pub(super) depends_on: bool,
    /// Each task's annotations, as the exported `[{id, body, created}]`.
    pub(super) annotations: bool,
    /// Each task's token measurements, as the exported `[{id, tool, …}]`.
    ///
    /// Gated for the same reason `annotations` is, and it is the same cost
    /// shape: `token_usage` grows with every attributed turn while the page a
    /// caller asked for does not, and `TASK_FIELDS` has no key sourced from it,
    /// so `task.list` built one `serde_json` object per measurement in the
    /// store and dropped the lot. Both readers that ask for the whole relation
    /// — `store.export` and `report.summary` — do consume it.
    pub(super) tokens: bool,
}

impl SnapshotParts {
    /// Statements run regardless of the gates: tasks, blocked.
    const BASE_STATEMENTS: usize = 2;

    /// Everything a filter needs and nothing else — `task.list`.
    pub(super) const FILTERS_ONLY: Self = Self {
        tags: true,
        depends_on: false,
        annotations: false,
        tokens: false,
    };

    /// `task.list` when the caller PROJECTS `depends_on` — the filter inputs
    /// plus the edge list, and nothing else. One statement more than
    /// [`Self::FILTERS_ONLY`], paid only by the call that asked for it.
    const FILTERS_AND_DEPENDENCIES: Self = Self {
        tags: true,
        depends_on: true,
        annotations: false,
        tokens: false,
    };

    /// `task.list` when the caller projects `tokens` or sorts by `-tokens`
    /// (#215) — the filter inputs plus one task's own measurements, no edge
    /// list. Same shape as [`Self::REPORT_SUMMARY`], named separately because
    /// the two readers ask for it for different reasons and each constant
    /// here documents its own call site.
    const FILTERS_AND_TOKENS: Self = Self {
        tags: true,
        depends_on: false,
        annotations: false,
        tokens: true,
    };

    /// `task.list` when the caller wants BOTH `depends_on` and `tokens`
    /// projected (or `-tokens` sort together with a `depends_on` projection)
    /// — the edge list and the measurements, still no annotations.
    const FILTERS_DEPENDENCIES_AND_TOKENS: Self = Self {
        tags: true,
        depends_on: true,
        annotations: false,
        tokens: true,
    };

    /// The whole task relation — `store.export`, the one reader that emits
    /// every gated part.
    pub(in crate::engine) const EVERYTHING: Self = Self {
        tags: true,
        depends_on: true,
        annotations: true,
        tokens: true,
    };

    /// The aggregation inputs and nothing else — `report.summary`, which sums
    /// the token buckets but never reads an annotation or the edge list. It
    /// loaded [`Self::EVERYTHING`] anyway, so every `tasqx report` scanned the
    /// annotations table end to end and materialised an object per note —
    /// exactly the log-shaped cost this struct was built to keep off
    /// `task.list`, paid by the other reader that also never asked for it.
    pub(in crate::engine) const REPORT_SUMMARY: Self = Self {
        tags: true,
        depends_on: false,
        annotations: false,
        tokens: true,
    };

    /// How many statements a load with these parts runs. Kept next to the
    /// gates themselves so adding a part cannot silently leave the O(1)
    /// statement contract unpinned.
    pub(super) const fn statement_count(self) -> usize {
        Self::BASE_STATEMENTS
            + self.tags as usize
            + self.depends_on as usize
            // D138: the `annotations` gate opens TWO statements now — the notes
            // and the checks — because both are the whole-relation reads only
            // `store.export` wants, and splitting the gate would let a future
            // caller ask for one and silently pay for the other.
            + (self.annotations as usize) * 2
            + self.tokens as usize
    }
}

/// The pre-existing whole-relation count stays the authority for the widest
/// variant, so `task_snapshot_statement_count_is_independent_of_task_count`
/// keeps testing the same contract it always did.
const _: () = assert!(SnapshotParts::EVERYTHING.statement_count() == SNAPSHOT_QUERY_COUNT);

impl SnapshotParts {
    /// These parts without the tag join: for a `task.list` whose filter names
    /// no tag, which reads the tags of its page afterwards instead (#13).
    pub(super) const fn without_tags(self) -> Self {
        Self {
            tags: false,
            ..self
        }
    }

    /// The side tables `task.list` loads beside the filter inputs.
    pub(super) fn for_list(want_deps: bool, want_tokens: bool) -> Self {
        match (want_deps, want_tokens) {
            (false, false) => SnapshotParts::FILTERS_ONLY,
            (true, false) => SnapshotParts::FILTERS_AND_DEPENDENCIES,
            (false, true) => SnapshotParts::FILTERS_AND_TOKENS,
            (true, true) => SnapshotParts::FILTERS_DEPENDENCIES_AND_TOKENS,
        }
    }
}
