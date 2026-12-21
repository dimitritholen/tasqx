//! The writes of a `docs` row, each with its event.

use super::*;

/// One document on its way into `docs`, as the two doors that land a file
/// both spell it: `memory.import`'s per-entry read of a batch, and
/// `memory.refresh`'s re-read of a file that changed under an existing doc.
///
/// `id` and `rev` are the CALLER's: an import looks the row up by `source`
/// (D174) and mints a UUID when there is none, while a refresh already holds
/// the row it re-read and must update THAT one — a doc with an origin file
/// and no source would otherwise be inserted a second time by a lookup that
/// found nothing.
pub(super) struct DocWrite<'a> {
    pub(super) id: &'a str,
    /// The revision this write lands at: the row's current one plus one on a
    /// replace, `0` on a brand-new doc (D143).
    pub(super) rev: i64,
    pub(super) title: &'a str,
    pub(super) body: &'a str,
    pub(super) source: Option<&'a str>,
    pub(super) project: Option<&'a str>,
    pub(super) origin_path: Option<&'a str>,
    pub(super) origin_mtime: Option<i64>,
    pub(super) origin_size: Option<i64>,
    /// The method the event's `via` names, and whether the row was already
    /// there — both things only the caller knows.
    pub(super) via: &'a str,
    pub(super) replaced: bool,
}

/// Land one document, in place when its id is already in `docs`.
///
/// ON CONFLICT DO UPDATE, never DELETE+INSERT (D41's own rule, learned the
/// hard way for the annotation upsert): a DELETE does not fire `docs_fts`'s
/// delete trigger for free, and re-doing it by hand here would be a second
/// copy of the exact bug that rule exists to prevent. The UPDATE path fires
/// `docs_fts_au` and keeps the index honest. `created` is deliberately absent
/// from the SET list, so a replace keeps the ORIGINAL creation date rather
/// than pretending the doc is new.
///
/// #101: `standing` is NOT in the SET list either — a re-imported directory
/// carries no opinion about whether a doc is standing, so the flag a person
/// set through `memory.update` survives the re-run that would otherwise
/// silently clear it.
///
/// #657: `project` follows the SAME rule, one way only: a write that names NO
/// `project` carries no opinion either, so a doc's existing scope survives a
/// re-run the way `standing` does. A brand-new doc's row has no prior
/// `project` to fall back to, so `?6` binds the given value (or SQL NULL,
/// unscoped, when omitted) directly on INSERT — the same default `memory.add`
/// gives. On a replace, `COALESCE(excluded.project, docs.project)` picks the
/// just-bound value when the caller named one and the row's OWN prior value
/// otherwise, in one statement: a caller who names a project has an opinion,
/// and that opinion moves the scope on re-import — a directory re-pointed at
/// `--project ledger` after landing unscoped is meant to land scoped, not
/// stay stuck at its first import's answer (D168). `memory.refresh` names
/// none, which is how a refreshed doc keeps the scope it had.
///
/// `rev` is in the SET list because a replace is a revision of the same
/// document (D143): a `memory.update` still holding the pre-import
/// `expected_rev` must conflict, not clobber the import. The caller computes
/// it from the row it looked up inside this same IMMEDIATE transaction, so
/// nothing can move the row between the lookup and the upsert.
///
/// #788/D180: the three origin columns ARE in the SET list, plainly and
/// without a COALESCE — the opposite rule from `standing` and `project`
/// above, because they describe THIS read of the file. A re-import that
/// carries no origin (a caller on the JSON API, not the CLI's importer) must
/// leave the row saying it has no origin rather than keeping a path and an
/// mtime from an import that happened on another machine a year ago.
pub(super) fn upsert_doc(tx: &Transaction, ts: &str, d: &DocWrite<'_>) -> Result<(), ApiError> {
    // The CLI's own importer already cuts frontmatter before it ever reaches
    // this call (#228.4's throwaway agent-memory metadata), so `search_body`
    // equals `body` there; it only matters for a caller on the JSON API
    // directly, which gets `memory.add`'s same index guarantee without `body`
    // itself being touched.
    let search_body = crate::frontmatter::flatten(d.body).into_owned();
    tx.execute(
        "INSERT INTO docs \
         (id, source, title, body, search_body, project, rev, created, modified, \
          origin_path, origin_mtime, origin_size) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8, ?9, ?10, ?11) \
         ON CONFLICT(id) DO UPDATE SET \
         source=excluded.source, title=excluded.title, body=excluded.body, \
         search_body=excluded.search_body, \
         project=COALESCE(excluded.project, docs.project), \
         modified=excluded.modified, rev=excluded.rev, \
         origin_path=excluded.origin_path, origin_mtime=excluded.origin_mtime, \
         origin_size=excluded.origin_size",
        params![
            d.id,
            d.source,
            d.title,
            d.body,
            search_body,
            d.project,
            d.rev,
            ts,
            d.origin_path,
            d.origin_mtime,
            d.origin_size
        ],
    )?;
    insert_event(
        tx,
        Entity::Doc,
        d.id,
        "memory.add",
        &json!({
            "title": d.title,
            "source": d.source,
            "project": d.project,
            "via": d.via,
            "replaced": d.replaced,
            "rev": d.rev,
        }),
    )
}

/// A brand-new doc, as `memory.add` writes it.
pub(in crate::engine) struct NewDoc<'a> {
    pub id: &'a str,
    pub title: &'a str,
    pub body: &'a str,
    pub source: Option<&'a str>,
    pub project: Option<&'a str>,
    pub standing: bool,
    pub ts: &'a str,
}

/// Insert a brand-new doc and log its `memory.add`, in the caller's
/// transaction: `memory.add`'s write, shared with D241's `note.promote`. The
/// vectors are the caller's to store; a doc without them is embedded by the
/// next reconcile, as any other is.
pub(in crate::engine) fn insert_new_doc(tx: &Transaction, d: &NewDoc<'_>) -> Result<(), ApiError> {
    let search_body = crate::frontmatter::flatten(d.body).into_owned();
    tx.execute(
        "INSERT INTO docs \
         (id, source, title, body, search_body, project, standing, created, modified) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8)",
        params![
            d.id,
            d.source,
            d.title,
            d.body,
            search_body,
            d.project,
            d.standing,
            d.ts
        ],
    )?;
    insert_event(
        tx,
        Entity::Doc,
        d.id,
        "memory.add",
        &json!({ "title": d.title, "source": d.source, "project": d.project, "standing": d.standing }),
    )
}

/// Delete doc `id` and its links: `memory.remove`'s write, shared with the
/// merge that carries one (D197).
///
/// D160: a doc is the one graph node this engine HARD deletes, so its
/// explicit links go with it, in this transaction. The `links` table carries
/// no foreign key — its endpoints are polymorphic, so SQLite cannot be asked
/// to enforce this — which makes the cascade the engine's job and leaving it
/// out exactly the dangling-edge shape D12 fixed for `dependencies`:
/// invisible to every reader that resolves both ends, still in the file, and
/// impossible to remove by id nobody can list. Annotations are NOT cascaded:
/// `annotation.remove` leaves a tombstone (D113), so the node is still there
/// to point at. Answers whether a doc was deleted.
pub(in crate::engine) fn delete_doc(
    tx: &rusqlite::Transaction,
    id: &str,
) -> Result<bool, ApiError> {
    let n = tx.execute("DELETE FROM docs WHERE id = ?1", params![id])?;
    tx.execute(
        "DELETE FROM links WHERE (from_type = 'memory' AND from_id = ?1) \
            OR (to_type = 'memory' AND to_id = ?1)",
        params![id],
    )?;
    Ok(n > 0)
}
