//! The full read of `task.list`: every candidate as a snapshot.

use super::list::unmatchable_stored_statuses;
use super::list_window::{live_claim_pair, sort_window, ListRow, ListScope, ListWindow};
use super::snapshot_parts::SnapshotParts;
use super::*;

/// What the full `task.list` read needs beyond its [`ListScope`].
#[derive(Clone, Copy)]
pub(super) struct FullWindow {
    pub(super) want_deps: bool,
    pub(super) want_tokens: bool,
    /// False for a `fields` projection that does not name `tags` (D275): the
    /// page's late tag read is then skipped. A filter naming a tag still reads
    /// them, because the filter needs them.
    pub(super) want_tags: bool,
    pub(super) offset: usize,
    pub(super) limit: usize,
}

impl Engine {
    /// `task.list`'s window from the full read: every candidate read whole,
    /// as before D272. Taken for a `depends_on` projection, a token field or
    /// sort, and any sort key outside [`LEAN_SORT_KEYS`]. Returns the window,
    /// how many rows matched, and the id → short id map `depends_on` needs.
    pub(super) fn full_window(
        &self,
        scope: &ListScope<'_>,
        sort_keys: &[SortKey],
        window: &FullWindow,
    ) -> Result<ListWindow, ApiError> {
        let FullWindow {
            want_deps,
            want_tokens,
            want_tags,
            offset,
            limit,
        } = *window;
        let (mut all, tags_later) =
            self.list_candidates(scope.filter, want_deps, want_tokens, scope.now)?;

        // `TaskSnapshot::depends_on` carries store ids; every surface an agent
        // reads names dependencies by `short_id` (`task.get` does), so one map
        // over the rows already in hand translates them. Built before the
        // filter drains `all`, because an edge may point at a task the filter
        // is about to drop and the reader still has to be able to name it.
        let short_ids: std::collections::HashMap<String, i64> = if want_deps {
            all.iter()
                .map(|s| (s.task.id.clone(), s.task.short_id))
                .collect()
        } else {
            std::collections::HashMap::new()
        };

        // Urgency has time-dependent terms (due proximity, age), so the value
        // persisted at write time goes stale. Recompute it for the fetched page
        // before sorting/rendering so "urgency-hot first" stays honest.
        // Carry each surviving task's tags (already fetched for the filter) so
        // `task.list`'s projection loop reuses them instead of re-querying.
        // `blocked` is carried alongside the tags for the same reason: it is
        // already computed here for the filter, and throwing it away meant
        // `@blocked` could FILTER on a fact that `fields:["blocked"]` could not
        // RETURN. A caller wanting it per row had to issue one `task.get` each.
        // Paired with each surviving snapshot: the saturating sum of its own
        // measurements (#215), computed only when `want_tokens` gated the read
        // above — otherwise the default zero totals, never read back as a
        // number, only ever used to compare and to render the `tokens`
        // field when projected.
        let mut tasks: Vec<ListRow> = Vec::new();
        for mut snapshot in all.drain(..) {
            let t = &mut snapshot.task;
            t.urgency = urgency::score_at(t.priority, t.due.as_deref(), &t.created, scope.now);
            let ctx = MatchCtx::from(&snapshot);
            // D236: the live claim, decided once for this row.
            let claim = live_claim_pair(&snapshot);
            // A caller choosing work — an `actor` AND `@working` — never gets
            // another holder's live claim. Every other list is a view.
            let others = |c: &str| claim.as_ref().is_some_and(|(by, _)| by != c);
            if scope.choosing_for.is_some_and(others) {
                continue;
            }
            if (scope.filter).matches_row(&snapshot.task.id, &ctx, snapshot.claims()) {
                let totals = if want_tokens {
                    tokens::measurement_totals(&snapshot.tokens)
                } else {
                    crate::tokens::TokenTotals::default()
                };
                tasks.push((snapshot, totals, claim));
            }
        }

        // How many rows MATCHED, counted before the window is applied (D70).
        // `count` has always been the number of rows returned, which is the
        // same number under no limit and a different one under any limit — so
        // a caller that did the right thing and bounded its request got a list
        // that looked complete, could not tell how much had been dropped, and
        // had no way to ask for the rest.
        let total = tasks.len();

        // Sort (default: hottest urgency first). Validated, so an unknown key
        // fails here rather than quietly producing some other order.
        sort_window(&mut tasks, offset, limit, |a, b| {
            compare_by(&a.0.task, &b.0.task, a.1.total(), b.1.total(), sort_keys)
        });
        if tags_later && want_tags {
            let mut page_tags = self.tags_of(tasks.iter().map(|t| t.0.task.id.as_str()))?;
            for (snapshot, _, _) in &mut tasks {
                snapshot.tags = page_tags.remove(&snapshot.task.id).unwrap_or_default();
            }
        }
        Ok((tasks, total, short_ids))
    }

    /// The snapshots `task.list` evaluates its filter on (#13), and whether
    /// the tags were left for the page (`true`: the filter names no tag).
    fn list_candidates(
        &self,
        filter: &Filter,
        want_deps: bool,
        want_tokens: bool,
        now: Timestamp,
    ) -> Result<(Vec<TaskSnapshot>, bool), ApiError> {
        // A filter naming no tag never reads one, so the tag join runs over
        // the returned page instead of over every candidate.
        let tags_later = !filter.mentions_tags();
        let parts = SnapshotParts::for_list(want_deps, want_tokens);
        let parts = if tags_later {
            parts.without_tags()
        } else {
            parts
        };
        // The rows the filter cannot match stay unread; the filter still
        // decides every row that is read. Projecting `depends_on` reads them
        // all, because an edge may name a task the filter drops and the reader
        // still has to be able to name it (`short_ids` in `task_list`).
        let skip = if want_deps {
            Vec::new()
        } else {
            unmatchable_stored_statuses(filter)
        };
        let all = self.load_task_snapshots_skipping(parts, now, &skip)?;
        Ok((all, tags_later))
    }
}
