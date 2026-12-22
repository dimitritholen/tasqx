//! Writing one memory doc: onto the row that holds its source, or its own.

use super::*;

impl ImportState {
    pub(super) fn merge_doc_onto_held(
        &mut self,
        tx: &rusqlite::Transaction,
        doc: &ImportedDoc,
        kept_id: String,
        held_modified: String,
        held_project: Option<String>,
    ) -> Result<(), ApiError> {
        let ImportedDoc {
            payload_id,
            did,
            title,
            body,
            source,
            modified,
            project,
            standing,
            search_body,
            ..
        } = doc;
        // D257: a source is one file's identity only inside one
        // project. Pre-D203 keys were bare (`README.md`), so two
        // projects' files share one; folding them would overwrite
        // the stored body and project with the other file's.
        if let (Some(a), Some(b)) = (&held_project, &project) {
            if a != b {
                let s = source.as_deref().unwrap_or_default();
                // D203 keys lead with the checkout directory, not
                // the project, so the remedy is the key the stored
                // doc's own file gets, when this machine has it.
                let origin: Option<String> = tx
                    .query_row(
                        "SELECT origin_path FROM docs WHERE id = ?1",
                        params![kept_id],
                        |r| r.get(0),
                    )
                    .optional()?
                    .flatten();
                let remedy = match origin
                    .as_deref()
                    .map(std::path::Path::new)
                    // Outside a git work tree the key depends on
                    // this process's cwd, as in `rekey_target`.
                    .filter(|p| {
                        std::fs::canonicalize(p)
                            .is_ok_and(|c| crate::memory_doc::git_toplevel(&c).is_some())
                    }) {
                    Some(p) => format!(
                        "`tasqx memory update {kept_id} --source {}`",
                        crate::memory_doc::import_source(p)
                    ),
                    None => format!(
                        "run `tasqx memory refresh` on the machine that holds \
                         the file (it re-keys it), or `tasqx memory update \
                         {kept_id} --source <checkout dir>/{s}`"
                    ),
                };
                return Err(ApiError::conflict(format!(
                    "store.import: source {s:?} is held by doc {kept_id} (project \
                     {a}) and carried by doc {did} (project {b}) — two different \
                     files sharing one legacy key, which are not folded into one. Give \
                     the stored one its own key and import again: {remedy}"
                )));
            }
        }
        // #800(b): `import_doc` matched on `source`, not on
        // `did` — so `did` can itself already be a LIVE doc here,
        // under some other source, the destination's own second
        // identity for a different file. Merging it onto
        // `kept_id` would fold two files into one row and drop
        // whichever text lost the race, so this is refused
        // before anything moves.
        let did_is_live: bool = tx
            .query_row("SELECT 1 FROM docs WHERE id = ?1", params![did], |_| Ok(()))
            .optional()?
            .is_some();
        if did_is_live {
            let s = source.as_deref().unwrap_or_default();
            return Err(ApiError::conflict(format!(
                "store.import: doc {did} carries source {s:?}, which doc \
                 {kept_id} already holds, and {did} is itself a different doc \
                 here — two identities for one file cannot be merged (update \
                 one of them first)"
            )));
        }
        let took = if parse_ts(modified) > parse_ts(&held_modified) {
            // D143's rule for a text-changing write: the KEPT row's
            // own counter, one past where it stands, never the
            // payload's. `origin_*` is left alone — D180 says it
            // describes one machine's read of one file, and this
            // row was read on the other machine.
            tx.execute(
                "UPDATE docs SET title = ?2, body = ?3, search_body = ?4, \
                 project = ?5, standing = ?6, modified = ?7, rev = rev + 1 \
                 WHERE id = ?1",
                params![
                    kept_id,
                    title,
                    body,
                    search_body,
                    project,
                    standing,
                    modified
                ],
            )?;
            "payload"
        } else {
            "store"
        };
        self.docs_merged.push(json!({
            "source": source,
            "kept_id": kept_id,
            "dropped_id": payload_id,
            "took": took,
        }));
        // D181's seam, used for the first time: the payload's id is
        // not a row here, so a link or an event naming it has to be
        // re-pointed at the doc that kept the source.
        self.remap
            .insert((NodeType::Memory, did.clone()), kept_id.clone());
        self.log_doc(tx, &kept_id, doc, took == "payload")
    }

    /// Count a doc, and log it unless this is a merge that wrote nothing.
    fn log_doc(
        &mut self,
        tx: &rusqlite::Transaction,
        id: &str,
        doc: &ImportedDoc,
        wrote: bool,
    ) -> Result<(), ApiError> {
        self.docs_imported += 1;
        if self.merge && !wrote {
            return Ok(());
        }
        let ImportedDoc { title, source, .. } = doc;
        let payload = json!({ "title": title, "source": source, "via": "store.import" });
        insert_event(tx, Entity::Doc, id, "memory.add", &payload)?;
        Ok(())
    }

    pub(super) fn write_doc(
        &mut self,
        tx: &rusqlite::Transaction,
        doc: &ImportedDoc,
    ) -> Result<(), ApiError> {
        let &ImportedDoc {
            ref did,
            ref title,
            ref body,
            ref source,
            ref created,
            ref modified,
            ref project,
            rev,
            standing,
            ref origin_path,
            origin_mtime,
            origin_size,
            ref search_body,
            ..
        } = doc;
        // #84: the doc counterpart of a task's #177 guard. An older
        // payload would rewind the doc's body and rev, reopening D143's
        // stale-`expected_rev` clobber; same or higher rev still passes (D12).
        let stored: Option<(i64, String)> = tx
            .query_row(
                "SELECT rev, modified FROM docs WHERE id = ?1",
                params![did],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let mut wrote = true;
        if let Some((_, held_modified)) = stored.as_ref().filter(|_| self.merge) {
            // D243: on a merge the two `_rev`s were minted on stores
            // that never saw each other's writes, so neither the guard
            // nor the plain upsert below may decide; D183's rule does —
            // the later `modified` carries the text onto the row's own
            // counter (D143), and a tie or an older payload writes nothing.
            wrote = parse_ts(modified) > parse_ts(held_modified);
            if wrote {
                tx.execute(
                    "UPDATE docs SET title = ?2, body = ?3, search_body = ?4, \
                     project = ?5, standing = ?6, modified = ?7, rev = rev + 1 \
                     WHERE id = ?1",
                    params![did, title, body, search_body, project, standing, modified],
                )?;
            }
        } else if let Some(held) = stored.map(|(r, _)| r).filter(|s| *s > rev) {
            return Err(ApiError::conflict(format!(
                "store.import: doc {did} carries _rev {rev}, but the store already \
                     holds it at _rev {held} — this payload is older than what is \
                     already here, and importing it would roll its title and body back \
                     to a stale copy (run `tasqx export` first for a merge target, or \
                     drop this doc from the payload)"
            )));
        } else {
            super::memory::refuse_source_held_elsewhere(tx, source.as_deref(), did)?;
            tx.execute(
                "INSERT INTO docs \
             (id, source, title, body, search_body, project, rev, standing, \
              created, modified, origin_path, origin_mtime, origin_size) \
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13) \
             ON CONFLICT(id) DO UPDATE SET \
             source=excluded.source, title=excluded.title, body=excluded.body, \
             search_body=excluded.search_body, project=excluded.project, \
             rev=excluded.rev, standing=excluded.standing, \
             created=excluded.created, modified=excluded.modified, \
             origin_path=excluded.origin_path, origin_mtime=excluded.origin_mtime, \
             origin_size=excluded.origin_size",
                params![
                    did,
                    source,
                    title,
                    body,
                    search_body,
                    project,
                    rev,
                    standing,
                    created,
                    modified,
                    origin_path,
                    origin_mtime,
                    origin_size
                ],
            )?;
        }
        // D181: the identity today — the upsert keys on the doc's own
        // id — and stated through the table anyway, so #782's
        // source-merge has one place to say otherwise.
        self.remap
            .insert((NodeType::Memory, did.clone()), did.clone());
        self.log_doc(tx, did, doc, wrote)
    }
}
