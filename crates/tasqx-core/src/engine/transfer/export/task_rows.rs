//! The tasks an export selects, each as its §3 object.

use super::*;

impl Engine {
    /// `store_export`'s two passes over its sorted `snapshots`: which survive `filter`,
    /// then each one emitted with its edges trimmed to that set. Answers the
    /// selected snapshots, the emitted tasks and the count of trimmed edges.
    pub(super) fn select_and_emit(
        &self,
        snapshots: Vec<TaskSnapshot>,
        filter: &Filter,
        now_ts: jiff::Timestamp,
    ) -> Result<(Vec<TaskSnapshot>, Vec<Value>, i64), ApiError> {
        // Pass 1: which tasks survive the filter. Edges can only be resolved
        // against the *whole* selected set, so nothing is emitted yet.
        let mut selected = Vec::new();
        for snapshot in snapshots {
            let ctx = MatchCtx::from(&snapshot);
            if !filter.matches_row(&snapshot.task.id, &ctx, snapshot.claims()) {
                continue;
            }
            selected.push(snapshot);
        }
        let present: HashSet<&str> = selected
            .iter()
            .map(|snapshot| snapshot.task.id.as_str())
            .collect();

        // Pass 2: emit, keeping only edges whose target is also being emitted.
        let mut dropped = 0i64;
        let mut out = Vec::with_capacity(selected.len());
        // D239: conditional like `tokens` — absent on a task with no refs, so
        // an older tasqx's closed key gate still reads every other task.
        let ids: Vec<&str> = selected.iter().map(|s| s.task.id.as_str()).collect();
        let mut git_refs = super::git::refs_for(&self.conn, &ids)?;
        for snapshot in &selected {
            let mut task = Self::export_task(snapshot, &present, &mut dropped, now_ts);
            if let Some(refs) = git_refs.remove(&snapshot.task.id) {
                task["git_refs"] = json!(refs);
            }
            out.push(task);
        }
        Ok((selected, out, dropped))
    }

    /// Build the canonical §3 export object for one task. serde_json's default
    /// `Map` is a `BTreeMap`, so keys serialize sorted (canonical form).
    /// `present` is the id set being exported; edges leaving it are dropped and
    /// counted into `dropped`.
    fn export_task(
        snapshot: &TaskSnapshot,
        present: &HashSet<&str>,
        dropped: &mut i64,
        now_ts: Timestamp,
    ) -> Value {
        let t = &snapshot.task;
        let all = &snapshot.depends_on;
        let kept: Vec<String> = all
            .iter()
            .filter(|d| present.contains(d.as_str()))
            .cloned()
            .collect();
        *dropped += (all.len() - kept.len()) as i64;
        let mut out = json!({
                "id": t.id,
                "short_id": t.short_id,
                "title": t.title,
                // Verbatim, not canonicalized: export is the escape hatch out of a
                // store the reader could not fully understand, so it must hand back
                // what is actually in the file. Re-importing it then fails naming
                // this value (the import gate), which is what tells the user which
                // line to edit — a rescue that quietly rewrote it would leave them
                // with no evidence and a store that still disagrees with itself.
                "status": t.status_text(),
                "priority": t.priority.map(|x| x.as_str()),
                "project": t.project,
                "tags": snapshot.tags,
                "due": t.due,
                "scheduled": t.scheduled,
                "wait": t.wait,
                "estimate": t.estimate,
                "recurrence": t.recurrence,
                "remind": t.remind,
                // D139: an export is self-contained (D12, D37), so the gauge
                // travels with the task it belongs to.
                "budget_tokens": t.budget_tokens,
                "depends_on": kept,
                // D138: an export is self-contained (D12, D37), so the criteria
                // travel with the task like its annotations do.
                "checks": snapshot.checks,
                "annotations": snapshot.annotations,
                "urgency": urgency::score_at(t.priority, t.due.as_deref(), &t.created, now_ts),
                "created": t.created,
                "modified": t.modified,
                "completed": t.completed,
                "_rev": t.rev,
        });
        // Three OPTIONAL keys follow, all conditional for one reason:
        // `IMPORT_TASK_KEYS` is a closed gate, so an always-present key would
        // make every new export a `bad_request` in an older tasqx — and the D12
        // byte-identical round trip holds only while the §3 shape of a task
        // that carries none of this is exactly what it always was. Each is
        // emitted only for the tasks the fact is actually true of, which is the
        // same rule `status_unrecognized` follows below.

        // D42: emitted only when non-zero. The stored form is emitted verbatim
        // (an i64 of seconds, like the column), not the ISO spelling `task.get`
        // publishes: this is the restore path, and it must not gain a way to
        // fail parsing.
        if t.tracked_seconds != 0 {
            out["tracked_seconds"] = json!(t.tracked_seconds);
        }
        // D166: the net of the `task.adjust_tracked` corrections inside
        // `tracked_seconds`, on the same conditional rule — absent when none.
        if t.tracked_adjustment_seconds != 0 {
            out["tracked_adjustment_seconds"] = json!(t.tracked_adjustment_seconds);
        }
        // D42: the open interval's anchor, present only while the task is
        // `active`, and emitted for the same reason D12 exists: an export that
        // drops it is not self-contained. The alternative — reconstructing an
        // anchor at import from `created` — silently bills every second since
        // the task was created to the next `stop`, which is the same class of
        // fabricated total this key was added to prevent.
        if let Some(anchor) = &t.active_since {
            out["active_since"] = json!(anchor);
        }
        // Absent, not `[]`, when a task has no measurements: an always-empty
        // key on every task would change the §3 export shape for stores that
        // never recorded a token.
        if !snapshot.tokens.is_empty() {
            out["tokens"] = json!(snapshot.tokens);
        }
        // D165: the pinned delivery note, present only on a task a completion
        // pinned one on — conditional for the closed-gate reason above.
        if let Some(pin) = &t.delivered_annotation_id {
            out["delivered_annotation_id"] = json!(pin);
        }
        // D170: by uuid, like `depends_on` here — only on a recurrence spawn.
        // Not trimmed to `present`: it is provenance, not an edge, and
        // `task.get` reads a predecessor the store does not hold as null.
        if let Some(from) = &snapshot.spawned_from {
            out["spawned_from"] = json!(from);
        }
        // D236: the claim as stored, expired or not — liveness is a read-time
        // question the importing store answers against its own clock.
        if let Some((by, until)) = &snapshot.claim {
            out["claimed_by"] = json!(by);
            out["claim_expires"] = json!(until);
        }
        // Last, and exactly once. It only ever ADDS `status_unrecognized`, so
        // wrapping the literal or the finished object is the same document —
        // wrapping last is the spelling that stays correct as conditional keys
        // are added above it.
        flag_unrecognized_status(t, out)
    }
}
