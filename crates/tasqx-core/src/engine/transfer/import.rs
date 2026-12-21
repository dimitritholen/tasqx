//! `store.import`: the passes over a document, in order, in one transaction.

mod children;
mod dependencies;
mod doc_rows;
mod event_logs;
mod event_rows;
mod ids;
mod link_rows;
mod note_rows;
mod project_rows;
mod removals;
mod report;
mod task_rows;

use super::document_file::import_document_from;
use super::*;
use ids::preflight_tasks;
use project_rows::import_default_project;

impl Engine {
    // ---- store.import --------------------------------------------------------

    /// `store.import` — load an export document. Params: `tasks` (required),
    /// `projects`, `default_project`, `docs`, `dry_run`.
    ///
    /// The one method whose params are a DOCUMENT, not a request (the `document`
    /// flag in [`crate::PARAMS`]): an export written by a newer tasqx must stay
    /// readable here, so an unrecognized top-level key is a future field rather
    /// than a typo. That tolerance is only safe because `tasks` is required — a
    /// misspelled `taskss` is still refused, by absence.
    ///
    /// D184: `dry_run` (default false) runs the import exactly as below and
    /// rolls the transaction back instead of committing it. There is no
    /// second, predictive code path — every rule, every refusal and every
    /// renumbering decision runs for real, against this store, inside the
    /// same `BEGIN IMMEDIATE`; only the very last step differs.
    pub fn store_import(&self, p: &Value) -> Result<Value, ApiError> {
        // D201: the document from a file, for one too big for the daemon's
        // 1 MiB frame. How it is applied still comes from the params alone.
        if let Some(path) = opt_str(p, "path")? {
            return self.store_import(&import_document_from(&path, p)?);
        }
        let dry_run = opt_bool(p, "dry_run")?.unwrap_or(false);
        // D185: default false, so a restore keeps D138's wholesale replace.
        // True turns a KNOWN task's child tables into unions and its scalars
        // into D3's per-field last-writer-wins, which is what makes two live
        // stores mergeable in either direction.
        let merge = opt_bool(p, "merge")?.unwrap_or(false);
        let tasks = req_array(p, "tasks").map_err(|e| {
            ApiError::bad_request(format!(
                "{} — store.import requires a `tasks` array",
                e.message
            ))
        })?;

        // D37: the projects half of the document, optional so an export written
        // by an older tasqx — which had no such section — still imports. Its
        // PRESENCE is load-bearing, not just its contents: a payload that
        // declares its projects is claiming to be self-contained, and is held to
        // it below; one that does not is a legacy document whose projects can
        // only be inferred from the tasks. `opt_array` distinguishes the two,
        // which `unwrap_or_default` would have flattened.
        let declared = opt_array(p, "projects")?.cloned();
        // Read before the transaction so a malformed default is refused without
        // taking the write lock. Validated below either way — whether a document
        // is coherent is a property of the document, not of where it lands.
        let want_default = opt_str_nonempty(p, "default_project")?;

        let mut st = ImportState {
            merge,
            ..ImportState::default()
        };
        let tx = self.begin_mutation()?;
        // #1116: what the log held before, so the rows this import writes
        // about ITSELF can be told from the ones it carried in.
        let event_count = |tx: &rusqlite::Transaction| -> Result<i64, ApiError> {
            Ok(tx.query_row("SELECT COUNT(*) FROM events", [], |r| r.get(0))?)
        };
        let events_before = event_count(&tx)?;

        // Pass 0: projects, before any task, so a task's `project` can be checked
        // against the document's own records rather than against whatever the
        // destination happened to already hold.
        st.import_projects(&tx, declared.as_deref())?;
        st.import_docs(&tx, p)?;
        st.import_notes(&tx, p)?;
        st.import_events(&tx, p)?;
        preflight_tasks(&tx, tasks)?;
        for tv in tasks {
            let (id, short_id) = st.import_task(&tx, tv, declared.as_deref())?;
            insert_event(
                &tx,
                Entity::Task,
                &id,
                "import",
                &json!({ "short_id": short_id }),
            )?;
            st.imported += 1;
        }

        // Pass 2: wire the edges now that every task in the payload exists.
        // A target may live in the payload *or* already in the store (importing
        // one filtered slice on top of another is a normal workflow); anything
        // else is a dangling pointer and the import fails naming it. Silently
        // inserting it — the old behaviour — produced an edge no reader could
        // see and no `undep` could remove, which detonated the moment the target
        // finally arrived. Same transaction, so a reject writes nothing at all.
        st.wire_edges(&tx)?;
        // Pass 2b, D181: the graph's edges, after every task, annotation, doc
        // and project the document carries has been written — a link spans all
        // four kinds, and there is no FOREIGN KEY to lean on, because the
        // endpoint columns are polymorphic. Optional, so a document written
        // before this section existed still imports with nothing to restore.
        let link_remap = st.import_links(&tx, p)?;
        // Pass 2c, D181: the link events the events pass held back, now that
        // `link_remap` knows which row each payload link landed on. Same
        // `INSERT OR IGNORE` on the event's own id, and counted the same way —
        // only the entity_id passes through the table.
        st.replay_link_events(&tx, &link_remap)?;

        // Pass 3: the default, last, because it must be checked against the
        // projects this very transaction wrote. D21's rule — nothing silently
        // steals the default — applies here more than anywhere else: import is
        // the only write that can carry SOMEONE ELSE'S default in its payload,
        // and redirecting where a bare `add` lands is the invisible-write bug
        // D21 exists to kill. So the document's default is honoured only by a
        // store that has none; otherwise the standing one wins. It is validated
        // either way, so the same document is not coherent in one store and
        // incoherent in another.
        let default_project = import_default_project(&tx, want_default)?;
        // D191: two stores that both completed one recurring occurrence each
        // spawned its successor; fold every pair of copies into one.
        let deduplicated = recur_dedupe::fold_duplicate_occurrences(&tx, &st.payload_task_events)?;
        // #1116: the import's own record of itself — an `import` per task and
        // project, a `memory.add` per doc, whatever a fold logged — which
        // `store.export` never carries, so a restore's log is the document's
        // `events` plus exactly this many.
        let events_logged = event_count(&tx)? - events_before - st.events_imported;
        // D184: the whole import above ran for real, inside this one
        // transaction; `dry_run` only decides whether it is kept. A rollback
        // undoes every row this call wrote AND every event it inserted, so
        // nothing survives to be listed by `event.list` or seen by another
        // connection.
        if dry_run {
            tx.rollback()?;
        } else {
            tx.commit()?;
        }

        Ok(st.report(events_logged, default_project, dry_run, deduplicated))
    }
}

type StagedEvent = (String, String, String, String, String, Option<String>);

/// The state `store.import`'s passes share inside its one transaction.
#[derive(Default)]
struct ImportState {
    merge: bool,
    imported: i64,
    projects_imported: i64,
    // Names minted by inference rather than sent as records. A write the
    // caller did not ask for must be visible, so these are reported.
    projects_created: Vec<String>,
    // (task_id, its validated `depends_on` ids) — typed at collection time so
    // pass 2 cannot inherit a silently-dropped edge from a wrong-typed value.
    edges: Vec<(String, Vec<String>)>,
    // Task ids this payload has already written, so an id repeated in one
    // document (#180) is refused rather than applied twice and counted
    // twice.
    written: HashSet<String>,
    // D177: every task whose number this store was already using, and the
    // number it took instead. Always reported, empty when nothing moved.
    renumbered: Vec<Value>,
    // D185: one entry per task this store ALREADY held when `merge` was
    // asked for — `(id, took, rev_target, changed)`. `took` names which
    // side's scalars stand, and the last two carry the deferred `rev`
    // bump: the edges only land in pass 2, so a merge that added nothing
    // but an edge cannot know it changed anything until after that pass.
    // Always reported (as `{id, took}`), empty when `merge` is false or
    // the document held nothing this store had seen — `renumbered`'s rule.
    merged: Vec<MergedTask>,
    // D190: `{name, dropped}` per project this store already held whose
    // own non-empty description the import kept — a project carries no
    // `modified` stamp (unlike a task, D185), so there is no later-wins
    // call to make and the destination's own text always wins over the
    // payload's. Always present, empty when nothing was dropped.
    project_description_conflicts: Vec<Value>,
    // D181: payload id -> the id that row actually landed under, per node
    // kind, filled by the passes that write those rows and read by the
    // links pass. It holds the kinds whose stored id CAN differ from the
    // document's — a project, because `upsert_project` keys on NAME and
    // keeps the destination's own row when it already knows that name, and
    // a doc, which is where #782's source-merge will land one. A kind (or
    // an id) the table does not name resolves as itself, which is what
    // every task and annotation does: D177 moves a task's `short_id` and
    // never its id.
    remap: HashMap<(NodeType, String), String>,
    // D197: on a merge, every removal either log holds is applied where it
    // is the latest word on its row. `gone` collects the doc and
    // annotation nodes that removal took, so pass 2b drops a payload link
    // to one instead of refusing it as a dangling end.
    gone: HashSet<(NodeType, String)>,
    docs_declared: bool,
    docs_imported: i64,
    // D183: every doc that landed on a row this store already held under
    // the same `source`. Always reported, empty when nothing merged — the
    // rule `renumbered` and `projects_created` already follow, and for
    // their reason: an id the import dropped is a write the caller did not
    // ask for.
    docs_merged: Vec<Value>,
    notes_imported: i64,
    notes_renumbered: Vec<Value>,
    events_imported: i64,
    // D181: the link events, held back until pass 2b below has written the
    // links and knows which stored row each payload link landed on — an
    // edge this store already holds under another id keeps ITS row, and an
    // event filed under the payload's id would then name a link nobody
    // here has. Staged rather than run after that pass outright, because a
    // link's ends are the tasks, docs and projects this method has not
    // written yet, so pass 2b cannot move up here. `(id, entity_id, op,
    // payload, ts, actor)`, the row's own columns minus the entity.
    link_events: Vec<StagedEvent>,
    // D189: the payload's own task events, per task, and the ids of those
    // this store did not already hold — decided HERE, by the insert that
    // adds them, because once the union has run the store's log can no
    // longer tell its own history from what this document just brought.
    // A merge compares the payload's log against the store's own, which is
    // the store's log minus the second set.
    payload_task_events: HashMap<String, Vec<field_merge::LoggedEvent>>,
    fresh_events: HashSet<String>,
    links_imported: i64,
}

/// D185/D189: one task this store already held that `merge` folded in.
struct MergedTask {
    id: String,
    /// `payload`, `store` or `mixed`: which copy supplied the fields that
    /// differed. With none differing, the side D185's `modified` favoured.
    took: &'static str,
    /// The scalar columns that differed and were taken from each side.
    from_payload: Vec<&'static str>,
    from_store: Vec<&'static str>,
    /// Merged tracked total minus the stored one, in seconds.
    tracked_delta: i64,
    /// `max(stored, payload) + 1`, written when anything changed.
    rev_target: i64,
    /// The upsert ran, so `rev_target` is already on the row.
    written: bool,
    changed: bool,
}
