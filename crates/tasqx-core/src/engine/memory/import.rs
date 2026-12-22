//! `memory.import`: many docs in one transaction, replaced by source.

use super::doc_write::{upsert_doc, DocWrite};
use super::import_entry::Entry;
use super::import_request::{import_request, ImportRequest};
use super::replace_guard::{import_looking_between, Attempt, Looked, Met, TwoFiles, Unlooked};
use super::source_identity::{existing_doc_by_source, keys_by_origin, Existing, KeysByOrigin};
use super::*;

/// What a batch has done so far, as the call answers it.
#[derive(Default)]
struct Tally {
    docs: Vec<Value>,
    replaced: i64,
    unchanged: i64,
    /// #972: each doc a replace overwrote, with the title it had — the
    /// count alone never said WHICH doc's text was just lost.
    replaced_docs: Vec<Value>,
    /// The files that have to be looked at before this batch can land.
    unlooked: Vec<TwoFiles>,
}

/// The transaction a batch is written in, and what holds for all of it.
struct Batch<'a> {
    tx: &'a Transaction<'a>,
    ts: &'a str,
    project: Option<&'a str>,
    /// Empty but for a `path` import: only that looks for a file under
    /// another key.
    known: KeysByOrigin,
    looked: &'a Looked,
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
    /// before the transaction opens (D357). So is the file a doc came from,
    /// when another one is about to replace it (D370).
    pub fn memory_import(&self, p: &Value) -> Result<Value, ApiError> {
        let request = import_request(p)?;
        import_looking_between(|looked| self.import_batch(&request, looked))
    }

    /// Store what a `memory.import` call asked for, or write nothing and name
    /// the files that `looked` has no answer for.
    pub(crate) fn import_batch(
        &self,
        request: &ImportRequest<'_>,
        looked: &Looked,
    ) -> Result<Attempt, ApiError> {
        let ts = now();
        let tx = self.begin_mutation()?;
        // Validated like every other project-taking write (D23): an unknown
        // name is refused before anything is written, inside the same
        // transaction the docs land in.
        if let Some(name) = &request.project {
            require_live_project(&tx, name)?;
        }
        let known = match &request.aliases {
            Some(_) => keys_by_origin(&tx)?,
            None => HashMap::new(),
        };
        let batch = Batch {
            tx: &tx,
            ts: &ts,
            project: request.project.as_deref(),
            known,
            looked,
        };
        // Before the first write, so that it is the store's own state.
        let met = batch.meet(&request.docs)?;
        let mut done = Tally::default();
        for entry in request.docs.iter() {
            batch.land_entry(&batch.read(entry)?, &mut done)?;
        }
        if !done.unlooked.is_empty() {
            let files = done.unlooked;
            return Ok(Attempt::Unlooked(Unlooked { files, met }));
        }
        tx.commit()?;
        Ok(Attempt::Stored(done.answer(request)))
    }
}

impl Tally {
    fn answer(self, request: &ImportRequest<'_>) -> Value {
        let mut answer = json!({
            "imported": self.docs.len(),
            "replaced": self.replaced,
            "unchanged": self.unchanged,
            "docs": self.docs,
            "replaced_docs": self.replaced_docs,
        });
        if let Some(aliases) = &request.aliases {
            answer["aliases_skipped"] = aliases
                .iter()
                .map(|group| json!({ "source": group.source, "via": group.via }))
                .collect();
        }
        answer
    }
}

impl Batch<'_> {
    /// `entry`, under the key it is stored by.
    fn read(&self, entry: &Value) -> Result<Entry, ApiError> {
        let mut entry = Entry::read(entry)?;
        if existing_doc_by_source(self.tx, entry.source.as_deref())?.is_none() {
            entry.take_known_key(&self.known);
        }
        Ok(entry)
    }

    /// The doc each entry would replace. One that changed since the files were
    /// looked at refuses the batch, unless it has the entry's text already:
    /// then nothing is written over.
    fn meet(&self, docs: &[Value]) -> Result<Vec<Option<Met>>, ApiError> {
        let mut met = Vec::with_capacity(docs.len());
        for (at, entry) in docs.iter().enumerate() {
            let entry = self.read(entry)?;
            let doc = existing_doc_by_source(self.tx, entry.source.as_deref())?;
            if let Some(doc) = &doc {
                if !doc.holds(&entry.title, &entry.body, self.project) {
                    self.looked.refuse_if_changed(at, doc)?;
                }
            }
            met.push(doc.as_ref().map(Met::of));
        }
        Ok(met)
    }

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
        if let Some(doc) = &existing {
            let source = entry.source.as_deref().unwrap_or_default();
            let incoming = entry.origin_path.as_deref();
            if let Some(files) = self.looked.refuse_another_file(doc, source, incoming)? {
                done.unlooked.push(files);
                return Ok(());
            }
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
