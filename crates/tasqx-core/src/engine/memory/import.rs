//! `memory.import`: many docs in one transaction, replaced by source.

use super::doc_write::{upsert_doc, DocWrite};
use super::import_request::{import_request, ImportRequest};
use super::source_identity::{
    existing_doc_by_source, keys_by_origin, refuse_replace_from_another_file, Existing,
};
use super::*;

/// One entry of a batch, validated.
struct Entry {
    title: String,
    body: String,
    source: Option<String>,
    origin_path: Option<String>,
    origin_mtime: Option<i64>,
    origin_size: Option<i64>,
}

/// What a batch has done so far, as the call answers it.
#[derive(Default)]
struct Tally {
    docs: Vec<Value>,
    replaced: i64,
    unchanged: i64,
    /// #972: each doc a replace overwrote, with the title it had — the
    /// count alone never said WHICH doc's text was just lost.
    replaced_docs: Vec<Value>,
}

/// The transaction a batch is written in, and what holds for all of it.
struct Batch<'a> {
    tx: &'a Transaction<'a>,
    ts: &'a str,
    project: Option<&'a str>,
}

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
    ///
    /// The batch is `docs`, or the files under `path`, which are all read
    /// before the transaction opens (D357).
    pub fn memory_import(&self, p: &Value) -> Result<Value, ApiError> {
        let request = import_request(p)?;
        self.import_batch(&request)
    }

    /// Store what a `memory.import` call asked for.
    pub(crate) fn import_batch(&self, request: &ImportRequest<'_>) -> Result<Value, ApiError> {
        let ts = now();
        let tx = self.begin_mutation()?;
        // Validated like every other project-taking write (D23): an unknown
        // name is refused before anything is written, inside the same
        // transaction the docs land in.
        if let Some(name) = &request.project {
            require_live_project(&tx, name)?;
        }
        let batch = Batch {
            tx: &tx,
            ts: &ts,
            project: request.project.as_deref(),
        };
        let mut done = Tally::default();
        // Only a `path` import looks for a file under another key.
        let known = match &request.aliases {
            Some(_) => keys_by_origin(&tx)?,
            None => HashMap::new(),
        };
        for entry in request.docs.iter() {
            let mut entry = Entry::read(entry)?;
            if existing_doc_by_source(&tx, entry.source.as_deref())?.is_none() {
                entry.take_known_key(&known);
            }
            batch.land_entry(&entry, &mut done)?;
        }
        tx.commit()?;
        let mut answer = json!({
            "imported": done.docs.len(),
            "replaced": done.replaced,
            "unchanged": done.unchanged,
            "docs": done.docs,
            "replaced_docs": done.replaced_docs,
        });
        if let Some(aliases) = &request.aliases {
            answer["aliases_skipped"] = aliases
                .iter()
                .map(|group| json!({ "source": group.source, "via": group.via }))
                .collect();
        }
        Ok(answer)
    }
}

impl Entry {
    /// Go under the key of the one doc that was read from the same file, and
    /// under that doc's own spelling of the path.
    fn take_known_key(&mut self, known: &HashMap<String, Option<(String, String)>>) {
        let origin = self.origin_path.as_deref().map(std::path::Path::new);
        let key = origin.and_then(|file| known.get(&crate::memory_doc::absolute(file))?.clone());
        if let Some((source, origin)) = key {
            (self.source, self.origin_path) = (Some(source), Some(origin));
        }
    }

    fn read(entry: &Value) -> Result<Self, ApiError> {
        let dv = import_shape("", "doc", entry)?;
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
        Ok(Self {
            title: req_str(dv, "title")?,
            body: req_str(dv, "body")?,
            source: opt_str_nonempty(dv, "source")?,
            // #788/D180: where the file was and what it looked like when it
            // was read. Optional on every entry — the JSON API is reachable
            // by a caller with no filesystem at all — and never identity:
            // `source` is what a re-import keys on (D174), these three are
            // only what a later freshness check (#789) compares against.
            origin_path: opt_str_nonempty(dv, "origin_path")?,
            origin_mtime: opt_i64(dv, "origin_mtime")?,
            origin_size: opt_i64(dv, "origin_size")?,
        })
    }
}

impl Batch<'_> {
    /// Store one entry: a new doc, a replace in place, or nothing when the
    /// store already holds it.
    ///
    /// A doc whose `source` matches an existing row is a RE-IMPORT of
    /// the same logical document (a directory re-run after an edit),
    /// not a new one — so it UPDATES that row rather than deleting and
    /// re-minting (#178/#198). The DELETE-then-INSERT this replaces
    /// always struck a fresh UUIDv7, so `memory show <id>`, an
    /// annotation citing the doc, and MCP's `tasqx_get_memory` all
    /// 404'd the moment ANY re-run happened — announced nowhere, and
    /// at scale on a real store one source had been silently
    /// overwritten 34 times.
    fn land_entry(&self, entry: &Entry, done: &mut Tally) -> Result<(), ApiError> {
        let existing = existing_doc_by_source(self.tx, entry.source.as_deref())?;
        if let Some(Existing {
            id,
            origin_path: Some(stored),
            ..
        }) = &existing
        {
            refuse_replace_from_another_file(
                id,
                entry.source.as_deref().unwrap_or_default(),
                stored,
                entry.origin_path.as_deref(),
            )?;
        }
        match existing {
            Some(ex) if ex.holds(&entry.title, &entry.body, self.project) => {
                self.keep(entry, &ex, done)
            }
            existing => self.write_entry(entry, existing, done),
        }
    }

    /// #86/D221: a re-import of the same title, body and scope is a
    /// true no-op — no rev, no `modified`, no event, not "replaced".
    /// A batch that names no `project` has no opinion on scope (the
    /// COALESCE in `upsert_doc`), so only a NAMED, different one is a
    /// change. Origin metadata is not content: a `touch` leaves the
    /// doc unchanged, and only the origin columns follow the file.
    fn keep(&self, entry: &Entry, ex: &Existing, done: &mut Tally) -> Result<(), ApiError> {
        self.tx.execute(
            "UPDATE docs SET origin_path=?2, origin_mtime=?3, origin_size=?4 \
             WHERE id=?1 AND (origin_path IS NOT ?2 OR origin_mtime IS NOT ?3 \
             OR origin_size IS NOT ?4)",
            params![
                ex.id,
                entry.origin_path,
                entry.origin_mtime,
                entry.origin_size
            ],
        )?;
        done.unchanged += 1;
        done.docs.push(json!({
            "id": ex.id,
            "title": entry.title,
            "source": entry.source,
            "project": ex.project,
            "replaced": false,
            "unchanged": true,
            "_rev": ex.rev,
        }));
        Ok(())
    }

    /// The upsert itself, its comment and its event live in
    /// `upsert_doc` — shared with `memory.refresh` (#789), which
    /// lands a re-read file through the same statement so the two
    /// doors cannot drift on what a replace keeps.
    fn write_entry(
        &self,
        entry: &Entry,
        existing: Option<Existing>,
        done: &mut Tally,
    ) -> Result<(), ApiError> {
        let is_replace = existing.is_some();
        let (id, rev) = match existing {
            Some(ex) => {
                done.replaced += 1;
                done.replaced_docs.push(json!({
                    "id": ex.id,
                    "source": entry.source,
                    "previous_title": ex.title,
                }));
                (ex.id, ex.rev + 1)
            }
            None => (crate::clock::uuid_v7().to_string(), 0),
        };
        upsert_doc(
            self.tx,
            self.ts,
            &DocWrite {
                id: &id,
                rev,
                title: &entry.title,
                body: &entry.body,
                source: entry.source.as_deref(),
                project: self.project,
                origin_path: entry.origin_path.as_deref(),
                origin_mtime: entry.origin_mtime,
                origin_size: entry.origin_size,
                via: "memory.import",
                replaced: is_replace,
            },
        )?;
        done.docs.push(json!({
            "id": id,
            "title": entry.title,
            "source": entry.source,
            "project": self.project,
            "replaced": is_replace,
            "unchanged": false,
            "_rev": rev,
        }));
        Ok(())
    }
}
