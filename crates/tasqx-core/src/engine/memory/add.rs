//! `memory.add`: store one doc.

use super::doc_write::{insert_new_doc, NewDoc};
use super::source_identity::refuse_source_held_elsewhere;
use super::update::with_standing_title_warning;
use super::*;

impl Engine {
    /// `memory.add` — store one knowledge document. Params: `title`, `body`,
    /// optional `source`, optional `project` (#134), optional `standing`
    /// (#101). Returns its new id.
    ///
    /// A doc is standalone, not attached to a task: annotations already cover
    /// "a note about this task", and [`Entity::Doc`] exists so the two stay
    /// distinguishable in the event log.
    ///
    /// `project` is free-standing scoping, not a foreign key onto
    /// `projects`: a doc worth keeping can outlive the project it was
    /// written about, or apply to none at all. Omitting it leaves the doc
    /// global/unscoped rather than defaulting it onto whatever project is
    /// current — the same reasoning `task.add`'s `default_project` explicitly
    /// does NOT extend to memory.
    ///
    /// Task #12/D135: `body` is stored exactly as given — `memory.get`,
    /// `memory show` and `store.export` all see it byte for byte, and a
    /// `store.export`/`store.import` round-trip stays lossless. What a
    /// leading YAML frontmatter block gets is a SEPARATE, derived
    /// `search_body` ([`crate::frontmatter::flatten`]), read only by
    /// `docs_fts` (see `crate::storage::memory_index`) — so `memory.add`
    /// is the one write door every client shares (CLI, MCP's
    /// `tasqx_add_memory`, `memory.import`'s per-doc insert) is also the one
    /// place that keeps the index in step with the body, without the body
    /// itself ever losing a byte of what was written.
    pub fn memory_add(&self, p: &Value) -> Result<Value, ApiError> {
        let title = req_str(p, "title")?;
        let body = req_str(p, "body")?;
        let search_body = crate::frontmatter::flatten(&body).into_owned();
        let source = opt_str(p, "source")?;
        let project = opt_str_nonempty(p, "project")?;
        // #101/D156: a standing doc belongs in every session of its scope
        // until it is retracted — a correction given once, not something a
        // keyword search has to rediscover. Default false, so every existing
        // caller keeps writing ordinary memory.
        let standing = opt_bool(p, "standing")?.unwrap_or(false);

        let id = crate::clock::uuid_v7().to_string();
        let ts = now();
        // The cheap refusal first, so a doomed add pays for no embedding; the
        // transaction checks it again under its lock.
        refuse_source_held_elsewhere(&self.conn, source.as_deref(), &id)?;
        // D237: the new doc's vectors, embedded before the write lock is
        // taken and stored with the doc, so the next add already compares
        // against it; then the comparison of those chunks against what is
        // stored.
        let vectors = super::vectors::doc_vectors(&title, &search_body);
        let (similar, skipped) = self.similar_docs(
            vectors.as_deref(),
            project.as_deref(),
            super::similar::DOC_THRESHOLD,
        );
        let tx = self.begin_mutation()?;
        refuse_source_held_elsewhere(&tx, source.as_deref(), &id)?;
        let row = NewDoc {
            id: &id,
            title: &title,
            body: &body,
            source: source.as_deref(),
            project: project.as_deref(),
            standing,
            ts: &ts,
        };
        insert_new_doc(&tx, &row)?;
        if let Some(v) = &vectors {
            super::vectors::store_doc_vectors(&tx, &id, v)?;
        }
        let mut out = json!({ "id": id, "title": title, "project": project, "standing": standing, "created": ts });
        if standing {
            // The soft cap, counted inside the same transaction as the INSERT
            // so the number cannot name a set the write is not part of.
            // `project IS ?1` and not `=`: the unscoped scope is NULL, which
            // `=` matches nothing at all — every global standing doc would
            // count as the first one forever.
            let count: i64 = tx.query_row(
                "SELECT COUNT(*) FROM docs WHERE standing = 1 AND project IS ?1",
                params![project],
                |r| r.get(0),
            )?;
            // A hint, never a refusal: the engine cannot know which of the
            // rulings is the redundant one, and the key is ABSENT rather than
            // null under the cap, so a client tests presence and not value.
            if count > STANDING_SOFT_CAP as i64 {
                out["hint"] = json!(format!(
                    "{count} standing docs for this scope, over the soft cap of \
                     {STANDING_SOFT_CAP}: merge or retract with tasqx_memory update \
                     standing:false (D156)"
                ));
            }
        }
        tx.commit()?;
        if standing {
            with_standing_title_warning(&mut out, &title);
        }
        out["similar"] = similar;
        out["similar_skipped"] = json!(skipped);
        Ok(out)
    }
}
