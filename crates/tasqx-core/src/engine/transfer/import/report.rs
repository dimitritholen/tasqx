//! The answer `store.import` gives.

use super::*;

impl ImportState {
    pub(super) fn report(
        self,
        own_log: OwnLog,
        default_project: Option<String>,
        dry_run: bool,
        deduplicated: Vec<Value>,
    ) -> Value {
        // All ten always present: a machine consumer must be able to tell "no
        // projects in the document" from "this build does not report them", the
        // same reason `dropped_dependencies` and `default_cleared` are never
        // omitted.
        //
        // `docs_declared` is #179: `docs_imported: 0` alone cannot tell "the
        // document had an empty `docs` section" from "the document had none at
        // all", and a human surface rendering "0" only in the first case made
        // the two indistinguishable on the one command whose entire job is
        // telling the caller what came back. This is the same PRESENCE-vs-
        // absence distinction `declared` already draws for `projects`.
        json!({
            "imported": self.imported,
            "projects_imported": self.projects_imported,
            "projects_created": self.projects_created,
            "docs_imported": self.docs_imported,
            "docs_declared": self.docs_declared,
            "events_imported": self.events_imported,
            "events_logged": own_log.logged,
            // D366: a sync tells by these what the merge wrote from what
            // somebody else did around it.
            "log_before": own_log.before,
            "log_after": own_log.after,
            // D181: how many of the document's links this store now holds —
            // including one it already held under another id, which is the
            // same edge stated twice, not a second one.
            "links_imported": self.links_imported,
            "default_project": default_project,
            "renumbered": self.renumbered,
            // D190: every project this store already held that kept its own
            // description over the payload's. Always present, empty when
            // nothing was dropped — `renumbered`'s rule.
            "project_description_conflicts": self.project_description_conflicts,
            // D183: every doc that merged onto a row this store already held
            // under the same `source`, and which copy's text won.
            "docs_merged": self.docs_merged,
            // D241: how many notes the document carried in.
            "notes_imported": self.notes_imported,
            // D241: `{id, from, to, text}` per note whose short id another note here
            // held — the D177 rule, under its own key so `renumbered` stays
            // about tasks.
            "notes_renumbered": self.notes_renumbered,
            // D185: every task this store already held that `merge` unioned
            // rather than replaced. Always present, empty when `merge` was not
            // asked for or the document carried nothing this store had seen.
            // D189: which side each differing field came from, and how far
            // the tracked total moved.
            "merged": self
                    .merged
                .iter()
                .map(|m| json!({
                    "id": m.id,
                    "took": m.took,
                    "from_payload": m.from_payload,
                    "from_store": m.from_store,
                    "tracked_delta_seconds": m.tracked_delta,
                }))
                .collect::<Vec<Value>>(),
            // D184: always present, false on a real run — the same rule every
            // other additive result field in this answer already follows.
            "dry_run": dry_run,
            // D191: every recurrence occurrence folded into an older copy of
            // itself. Always present, empty when nothing was folded.
            "deduplicated": deduplicated,
        })
    }
}
