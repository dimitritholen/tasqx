//! `memory.import`: many docs in one transaction, replaced by source.

use super::doc_write::{upsert_doc, DocWrite};
use super::source_identity::{
    existing_doc_by_source, refuse_repeated_sources, refuse_replace_from_another_file, Existing,
};
use super::*;

impl Engine {
    /// Bulk-load docs in ONE transaction with replace-by-source semantics.
    ///
    /// This exists because the CLI's first import looped over files calling
    /// `memory.add` per file (review finding): a mid-directory failure
    /// committed a silent partial import, and re-running the command
    /// duplicated every doc that had already landed. Here a bad entry rolls
    /// the whole batch back, and a doc whose `source` matches an existing one
    /// REPLACES it — re-importing an edited directory converges instead of
    /// accumulating.
    pub fn memory_import(&self, p: &Value) -> Result<Value, ApiError> {
        let docs = req_array(p, "docs").map_err(|e| {
            ApiError::bad_request(format!(
                "{} — memory.import requires a `docs` array",
                e.message
            ))
        })?;
        // #657: one project for the whole batch. A directory import is one
        // source of docs — asking a caller to repeat the same `project` on
        // every entry would earn nothing `memory.add --project` does not
        // already cover one doc at a time. Validated like every other
        // project-taking write (D23): an unknown name is refused before
        // anything is written, inside the same transaction the docs land in.
        let project = opt_str_nonempty(p, "project")?;

        // D174: a source names one doc, so a batch naming it twice asks for
        // two docs on one identity — it used to insert the first and replace
        // it with the second, reporting two entries for one id. Refused whole,
        // before the write lock is taken. A malformed `source` is left to the
        // per-doc validation below, and so is `""`, which is no identity.
        refuse_repeated_sources(docs)?;

        let ts = now();
        let tx = self.begin_mutation()?;
        if let Some(name) = &project {
            require_live_project(&tx, name)?;
        }
        let mut out = Vec::new();
        let mut replaced = 0i64;
        let mut unchanged = 0i64;
        // #972: each doc a replace overwrote, with the title it had — the
        // count alone never said WHICH doc's text was just lost.
        let mut replaced_docs = Vec::new();
        for dv in docs {
            let dv = import_shape("", "doc", dv)?;
            import_keys(
                "",
                "doc",
                dv,
                &[
                    "title",
                    "body",
                    "source",
                    "origin_path",
                    "origin_mtime",
                    "origin_size",
                ],
            )?;
            let title = req_str(dv, "title")?;
            let body = req_str(dv, "body")?;
            let source = opt_str_nonempty(dv, "source")?;
            // #788/D180: where the file was and what it looked like when it
            // was read. Optional on every entry — the JSON API is reachable
            // by a caller with no filesystem at all — and never identity:
            // `source` is what a re-import keys on (D174), these three are
            // only what a later freshness check (#789) compares against.
            let origin_path = opt_str_nonempty(dv, "origin_path")?;
            let origin_mtime = opt_i64(dv, "origin_mtime")?;
            let origin_size = opt_i64(dv, "origin_size")?;
            // A doc whose `source` matches an existing row is a RE-IMPORT of
            // the same logical document (a directory re-run after an edit),
            // not a new one — so it UPDATES that row rather than deleting and
            // re-minting (#178/#198). The DELETE-then-INSERT this replaces
            // always struck a fresh UUIDv7, so `memory show <id>`, an
            // annotation citing the doc, and MCP's `tasqx_get_memory` all
            // 404'd the moment ANY re-run happened — announced nowhere, and
            // at scale on a real store one source had been silently
            // overwritten 34 times.
            let existing = existing_doc_by_source(&tx, source.as_deref())?;
            if let Some(Existing {
                id,
                origin_path: Some(stored),
                ..
            }) = &existing
            {
                refuse_replace_from_another_file(
                    id,
                    source.as_deref().unwrap_or_default(),
                    stored,
                    origin_path.as_deref(),
                )?;
            }
            // #86/D221: a re-import of the same title, body and scope is a
            // true no-op — no rev, no `modified`, no event, not "replaced".
            // A batch that names no `project` has no opinion on scope (the
            // COALESCE in `upsert_doc`), so only a NAMED, different one is a
            // change. Origin metadata is not content: a `touch` leaves the
            // doc unchanged, and only the origin columns follow the file.
            if let Some(ex) = existing.as_ref().filter(|ex| {
                ex.title == title
                    && ex.body == body
                    && project
                        .as_deref()
                        .is_none_or(|p| ex.project.as_deref() == Some(p))
            }) {
                tx.execute(
                    "UPDATE docs SET origin_path=?2, origin_mtime=?3, origin_size=?4 \
                     WHERE id=?1 AND (origin_path IS NOT ?2 OR origin_mtime IS NOT ?3 \
                     OR origin_size IS NOT ?4)",
                    params![ex.id, origin_path, origin_mtime, origin_size],
                )?;
                unchanged += 1;
                out.push(json!({
                    "id": ex.id,
                    "title": title,
                    "source": source,
                    "project": ex.project,
                    "replaced": false,
                    "unchanged": true,
                    "_rev": ex.rev,
                }));
                continue;
            }
            let is_replace = existing.is_some();
            let (id, rev) = match existing {
                Some(ex) => {
                    replaced_docs.push(json!({
                        "id": ex.id,
                        "source": source,
                        "previous_title": ex.title,
                    }));
                    (ex.id, ex.rev + 1)
                }
                None => (crate::clock::uuid_v7().to_string(), 0),
            };
            // The upsert itself, its comment and its event live in
            // `upsert_doc` — shared with `memory.refresh` (#789), which
            // lands a re-read file through the same statement so the two
            // doors cannot drift on what a replace keeps.
            upsert_doc(
                &tx,
                &ts,
                &DocWrite {
                    id: &id,
                    rev,
                    title: &title,
                    body: &body,
                    source: source.as_deref(),
                    project: project.as_deref(),
                    origin_path: origin_path.as_deref(),
                    origin_mtime,
                    origin_size,
                    via: "memory.import",
                    replaced: is_replace,
                },
            )?;
            if is_replace {
                replaced += 1;
            }
            out.push(json!({
                "id": id,
                "title": title,
                "source": source,
                "project": project,
                "replaced": is_replace,
                "unchanged": false,
                "_rev": rev,
            }));
        }
        tx.commit()?;

        Ok(json!({
            "imported": out.len(),
            "replaced": replaced,
            "unchanged": unchanged,
            "docs": out,
            "replaced_docs": replaced_docs,
        }))
    }
}
