//! `memory.refresh`: read changed origin files again.

use super::doc_write::{upsert_doc, DocWrite};
use super::origin_probe::{OriginDoc, OriginFile};
use super::*;

/// Every doc that names an origin file, or only the one called `id`, in the
/// order `memory.refresh` reports them.
fn origin_docs(conn: &Connection, id: Option<&str>) -> Result<Vec<OriginDoc>, ApiError> {
    let mut stmt = conn.prepare(
        "SELECT id, source, rev, title, body, origin_path, origin_mtime, origin_size \
         FROM docs WHERE origin_path IS NOT NULL AND (?1 IS NULL OR id = ?1) ORDER BY created, id",
    )?;
    let rows = stmt.query_map([id], |r| {
        Ok(OriginDoc {
            id: r.get(0)?,
            source: r.get(1)?,
            rev: r.get(2)?,
            title: r.get(3)?,
            body: r.get(4)?,
            origin_path: r.get(5)?,
            origin_mtime: r.get(6)?,
            origin_size: r.get(7)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

/// Why the doc called `id` cannot be refreshed: there is none, or it names no
/// file to read (D357).
fn no_origin(conn: &Connection, id: &str) -> Result<ApiError, ApiError> {
    let exists: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM docs WHERE id = ?1)",
        [id],
        |r| r.get(0),
    )?;
    Ok(if exists {
        ApiError::bad_request(format!(
            "memory doc {id} was not imported from a file, so there is nothing to refresh it from"
        ))
    } else {
        ApiError::not_found(format!("no memory doc with id {id}"), None)
    })
}

/// Refuse a refresh whose docs are no longer the ones it read the files of.
fn refuse_if_moved(probed: &[OriginDoc], held: &[OriginDoc]) -> Result<(), ApiError> {
    let revs = |docs: &[OriginDoc]| -> Vec<(String, i64)> {
        docs.iter().map(|d| (d.id.clone(), d.rev)).collect()
    };
    if revs(probed) == revs(held) {
        return Ok(());
    }
    Err(ApiError::conflict(
        "a doc with an origin file changed while memory.refresh was reading the files \
         — nothing was refreshed; run the refresh again",
    ))
}

/// Give `d` the D203 key, its text left as it is (D257).
fn rekey(tx: &Transaction, ts: &str, d: &OriginDoc, source: Option<&str>) -> Result<(), ApiError> {
    let new_rev = d.rev + 1;
    tx.execute(
        "UPDATE docs SET source = ?1, rev = ?2, modified = ?3 WHERE id = ?4",
        params![source, new_rev, ts, d.id],
    )?;
    insert_event(
        tx,
        Entity::Doc,
        &d.id,
        "memory.update",
        &json!({
            "title": &d.title,
            "source": source,
            "via": "memory.refresh",
            "rev": new_rev,
        }),
    )?;
    Ok(())
}

impl Engine {
    /// `memory.refresh` — re-read every doc whose origin file changed, and
    /// name the ones whose file is gone.
    ///
    /// Params: `dry_run` (default false) does every check and writes nothing;
    /// `id` looks at that one doc and no other (D357).
    ///
    /// Only docs holding an `origin_path` are looked at, so a doc written by
    /// `memory.add` — no file behind it — is never touched and never counted.
    /// A changed file is landed through the same `upsert_doc` a re-import
    /// uses: the doc keeps its id and creation date, bumps its `rev` (D143),
    /// keeps its `project` and `standing`, and restates all three origin
    /// columns from the metadata of the read that just happened (D180).
    ///
    /// **Nothing is ever deleted.** A file that has vanished is reported
    /// under `missing`, with the doc left exactly as it was: the file may be
    /// on a machine this store was copied off, or behind an unmounted
    /// volume, and a sweep that removed knowledge for either would be a data
    /// loss nobody asked for. Retiring the doc stays `tasqx memory rm`, a
    /// human act.
    ///
    /// A file with no text in it does not empty its doc: it is reported under
    /// `failed` with the reason, and the doc keeps its title and body (D357).
    ///
    /// Every file is read before the write transaction opens, so a hung
    /// `open()` holds no write lock. Inside it the docs are read again: if any
    /// doc's `rev` moved, or a doc gained or lost its origin, the whole
    /// refresh is refused with `conflict` and nothing is written.
    pub fn memory_refresh(&self, p: &Value) -> Result<Value, ApiError> {
        let dry_run = opt_bool(p, "dry_run")?.unwrap_or(false);
        let ts = now();
        let id = opt_str_nonempty(p, "id")?;
        let docs = origin_docs(&self.conn, id.as_deref())?;
        if let (Some(id), true) = (&id, docs.is_empty()) {
            return Err(no_origin(&self.conn, id)?);
        }
        let probes = docs
            .iter()
            .map(|d| self.probe_origin(d))
            .collect::<Result<Vec<_>, _>>()?;

        let tx = self.begin_mutation()?;
        refuse_if_moved(&docs, &origin_docs(&tx, id.as_deref())?)?;

        let checked = docs.len();
        let mut refreshed = Vec::new();
        let mut missing = Vec::new();
        let mut failed = Vec::new();
        let mut unchanged = 0i64;
        let mut rekeyed = Vec::new();
        let mut rekey_blocked = Vec::new();
        for (d, probe) in docs.iter().zip(probes) {
            // D257: a legacy bare source is re-keyed to what `import_source`
            // gives the file now, content changed or not.
            let mut source = d.source.clone();
            let mut rekey_pending = false;
            // Reported only once the file proves readable below: an unreadable
            // one lands under `missing` and nothing is written.
            let mut rekey_note: Option<(bool, Value)> = None;
            if let Some(to) = probe.rekey {
                let held = super::source_identity::docs_under_source(&tx, "id", &to, |r| {
                    r.get::<_, String>(0)
                })?
                .into_iter()
                .find(|h| *h != d.id);
                match held {
                    Some(h) => {
                        rekey_note = Some((
                            false,
                            json!({ "id": d.id, "from": d.source, "to": to, "held_by": h }),
                        ));
                    }
                    None => {
                        rekey_note =
                            Some((true, json!({ "id": d.id, "from": d.source, "to": to })));
                        source = Some(to);
                        rekey_pending = true;
                    }
                }
            }
            if matches!(
                probe.file,
                OriginFile::Unchanged | OriginFile::Changed { .. }
            ) {
                match rekey_note {
                    Some((true, v)) => rekeyed.push(v),
                    Some((false, v)) => rekey_blocked.push(v),
                    None => {}
                }
            }
            match probe.file {
                OriginFile::Missing => missing.push(d.named()),
                OriginFile::Blank => {
                    let mut row = d.named();
                    row["reason"] = json!(crate::memory_doc::NO_TEXT);
                    failed.push(row);
                }
                OriginFile::Unchanged => {
                    unchanged += 1;
                    if rekey_pending && !dry_run {
                        rekey(&tx, &ts, d, source.as_deref())?;
                    }
                }
                OriginFile::Changed { title, body, meta } => {
                    if !dry_run {
                        upsert_doc(
                            &tx,
                            &ts,
                            &DocWrite {
                                id: &d.id,
                                rev: d.rev + 1,
                                title: &title,
                                body: &body,
                                source: source.as_deref(),
                                // No opinion: the doc keeps the scope it has.
                                project: None,
                                origin_path: Some(&d.origin_path),
                                origin_mtime: meta
                                    .as_ref()
                                    .and_then(crate::memory_doc::unix_seconds),
                                origin_size: meta
                                    .as_ref()
                                    .and_then(|m| i64::try_from(m.len()).ok()),
                                via: "memory.refresh",
                                replaced: true,
                            },
                        )?;
                    }
                    refreshed.push(json!({ "id": d.id, "source": d.source }));
                }
            }
        }
        tx.commit()?;

        Ok(json!({
            "checked": checked,
            "refreshed": refreshed,
            "missing": missing,
            "failed": failed,
            "unchanged": unchanged,
            "rekeyed": rekeyed,
            "rekey_blocked": rekey_blocked,
        }))
    }
}
