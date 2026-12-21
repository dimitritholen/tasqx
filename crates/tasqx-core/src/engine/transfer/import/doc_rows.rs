//! Memory docs: reading a document's entries and choosing the row each lands on.

mod write;

use super::event_logs::{payload_entity_events, union_log};
use super::*;

/// One `docs` entry of a `store.import` document, read and validated.
struct ImportedDoc {
    payload_id: Option<String>,
    did: String,
    title: String,
    body: String,
    source: Option<String>,
    created: String,
    modified: String,
    project: Option<String>,
    rev: i64,
    standing: bool,
    origin_path: Option<String>,
    origin_mtime: Option<i64>,
    origin_size: Option<i64>,
    search_body: String,
}

impl ImportState {
    pub(super) fn import_docs(
        &mut self,
        tx: &rusqlite::Transaction,
        p: &Value,
    ) -> Result<(), ApiError> {
        let doc_removals = if self.merge {
            let log = union_log(
                Engine::stored_entity_events(tx, Entity::Doc)?,
                payload_entity_events(p, Entity::Doc),
            );
            let ledger = merge_removals::doc_ledger(&log);
            self.gone.extend(Engine::delete_removed_docs(tx, &ledger)?);
            ledger
        } else {
            merge_removals::Ledger::default()
        };

        // D41 memory docs: optional, so a pre-D41 document still imports.
        // Upsert by id via ON CONFLICT DO UPDATE — the UPDATE path fires
        // docs_fts_au, so the search index follows (the same trigger rule the
        // annotation upsert below learned from the review).
        // #179: PRESENCE, not just contents — a document that declares an
        // empty `docs` array is a legitimate "no memory docs" answer, while
        // one that omits the key entirely never claimed to be self-contained
        // on this axis. `opt_array` (not `unwrap_or_default`) is what lets the
        // two be told apart, the same distinction `declared` draws for
        // `projects` above.
        let docs_param = opt_array(p, "docs")?.cloned();
        self.docs_declared = docs_param.is_some();
        // #800(a): a payload `docs` array naming one non-empty source twice
        // would insert the first entry and merge the second onto it (D183),
        // so the document imports order-dependently and `docs_imported`
        // counts both — the same fault `memory.import` already refuses for
        // its own `docs` array, in the same words (D174). Checked over the
        // whole array before any doc is written.
        if let Some(rows) = &docs_param {
            let mut seen = HashSet::new();
            // #801(a): a second set of sources ALREADY reported, so a source
            // repeated three or more times pushes onto `twice` once instead
            // of `twice.contains()` scanning it on every further repeat —
            // linear in the payload instead of quadratic in its duplicates.
            let mut reported = HashSet::new();
            let mut twice: Vec<&str> = Vec::new();
            let sources = rows.iter().filter_map(|d| d.get("source")?.as_str());
            for src in sources.filter(|s| !s.is_empty()) {
                if !seen.insert(src) && reported.insert(src) {
                    twice.push(src);
                }
            }
            if !twice.is_empty() {
                return Err(ApiError::bad_request(format!(
                    "store.import names the same source more than once: {} — a source \
                     names one doc (D174), so send each file once",
                    twice.join(", ")
                )));
            }
        }
        if let Some(rows) = docs_param {
            for dv in &rows {
                self.import_doc(tx, dv, &doc_removals)?;
            }
        }
        Ok(())
    }

    fn import_doc(
        &mut self,
        tx: &rusqlite::Transaction,
        dv: &Value,
        doc_removals: &merge_removals::Ledger,
    ) -> Result<(), ApiError> {
        let doc = parse_import_doc(dv)?;
        // D183, before the `_rev` guard and before D174's refusal,
        // because neither one is about this case. Two machines that
        // each ran `tasqx memory import docs/` hold one file under one
        // `source` (D179) and two ids, because each store minted its
        // own — and D174 already says the source IS the doc's
        // identity, so the arriving row is that doc, not a second
        // holder of its source. It merges onto the stored row the way
        // D177's task takes a free number: the id this store addresses
        // the doc by is kept, the payload's is dropped, and the remap
        // carries every link and event that named it onto the survivor.
        //
        // The `_rev` guard cannot decide which copy is newer here: the
        // two counters were minted independently, on two stores that
        // never saw each other's writes, so a payload at `_rev` 99 says
        // nothing about a stored row at 3. `modified` is the one field
        // that means the same thing on both machines, so the later edit
        // carries the text — and a tie keeps the store's copy, which is
        // what makes importing the same document twice a no-op.
        // D197: a doc whose removal is the latest word on it, in
        // either log, is not written back.
        if self.merge
            && doc_removals
                .removal(&merge_removals::doc_keys(&doc.did, doc.source.as_deref()))
                .is_some()
        {
            self.gone.insert((NodeType::Memory, doc.did));
            return Ok(());
        }
        let held: Option<(String, String, Option<String>)> =
            match doc.source.as_deref().filter(|s| !s.is_empty()) {
                Some(s) => tx
                    .query_row(
                        // `source <> ''` restates the D174 index's
                        // predicate so the planner can use it.
                        "SELECT id, modified, project FROM docs \
                         WHERE source = ?1 AND source <> ''",
                        params![s],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                    )
                    .optional()?,
                None => None,
            };
        if let Some((kept_id, held_modified, held_project)) =
            held.filter(|(id, _, _)| *id != doc.did)
        {
            return self.merge_doc_onto_held(tx, &doc, kept_id, held_modified, held_project);
        }
        self.write_doc(tx, &doc)
    }
}

fn parse_import_doc(dv: &Value) -> Result<ImportedDoc, ApiError> {
    let dv = import_shape("", "doc", dv)?;
    import_keys("", "doc", dv, IMPORT_DOC_KEYS)?;
    // #801(b): whether the PAYLOAD named an id, kept apart from
    // `did` (which always holds one, minted here when it did
    // not) — a merge below reports `dropped_id` from this, not
    // from `did`, so a doc without an id reports `null` rather
    // than a mint that D184's rollback then discards, which is
    // what let a dry run and the real run disagree.
    let payload_id = opt_str_nonempty(dv, "id")?;
    let did = payload_id
        .clone()
        .unwrap_or_else(|| crate::clock::uuid_v7().to_string());
    let title = req_str(dv, "title").map_err(|e| {
        ApiError::bad_request(format!(
            "{} — each imported doc requires a `title`",
            e.message
        ))
    })?;
    let body = req_str(dv, "body").map_err(|e| {
        ApiError::bad_request(format!(
            "{} — each imported doc requires a `body`",
            e.message
        ))
    })?;
    let source = opt_str_nonempty(dv, "source")?;
    // #88: the task branch's date gate, so a foreign stamp lands in
    // canonical form for D144's sort; RFC3339 short-circuits (D12).
    let now_ts = crate::clock::now();
    let created =
        import_field("doc", &did, "created", opt_when(dv, "created", now_ts))?.unwrap_or_else(now);
    let modified = import_field("doc", &did, "modified", opt_when(dv, "modified", now_ts))?
        .unwrap_or_else(now);
    // #134/#135: additive, so a legacy export (or hand-written
    // import) carrying neither key still imports — an unscoped
    // doc at rev 0, exactly what a fresh `memory.add` would mint.
    let project = opt_str_nonempty(dv, "project")?;
    let rev = opt_i64(dv, "_rev")?.unwrap_or(0);
    // #101: additive on the same terms — an export written before
    // the flag existed carries no `standing` key, and its docs
    // restore as ordinary memory rather than as standing orders
    // nobody issued.
    let standing = opt_bool(dv, "standing")?.unwrap_or(false);
    // #788/D180: additive again — a legacy export carries no
    // origin, and its docs restore with none rather than with one
    // invented for them.
    let origin_path = opt_str_nonempty(dv, "origin_path")?;
    let origin_mtime = opt_i64(dv, "origin_mtime")?;
    let origin_size = opt_i64(dv, "origin_size")?;
    // D135: `search_body` is derived, never carried by the export
    // itself (it is not part of the exported doc shape) — always
    // recomputed here from the imported `body`, the same way
    // `memory.add`/`memory.import` compute it at their own write
    // doors, so a restored store's index matches its content.
    let search_body = crate::frontmatter::flatten(&body).into_owned();
    Ok(ImportedDoc {
        payload_id,
        did,
        title,
        body,
        source,
        created,
        modified,
        project,
        rev,
        standing,
        origin_path,
        origin_mtime,
        origin_size,
        search_body,
    })
}
