//! `memory.refresh`: read changed origin files again.

use super::doc_write::{upsert_doc, DocWrite};
use super::*;

/// A doc that names an origin file, as `memory.refresh` reads it back.
struct OriginDoc {
    id: String,
    source: Option<String>,
    rev: i64,
    title: String,
    body: String,
    origin_path: String,
    origin_mtime: Option<i64>,
    origin_size: Option<i64>,
}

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

/// What `memory.refresh` found on disk for one [`OriginDoc`].
struct OriginProbe {
    /// [`rekey_target`]'s answer.
    rekey: Option<String>,
    /// `None` when the file is gone or unreadable, `Some(None)` when it still
    /// matches the doc, and the fresh title, body and metadata when it changed.
    file: Option<Option<(String, String, Option<std::fs::Metadata>)>>,
}

/// D257: the D203 key for `d`'s file when `d.source` is a strict path-suffix
/// of it — a legacy spelling of the same file — and `None` otherwise (a
/// source set by hand to something unrelated, a missing file, or a file
/// outside any git work tree, whose key would depend on the process's cwd).
fn rekey_target(d: &OriginDoc) -> Option<String> {
    let src = d.source.as_deref().filter(|s| !s.is_empty())?;
    let file = std::path::Path::new(&d.origin_path);
    // Opened, not just stat'ed: a matching mtime and size skip the read in
    // `origin_changed`, so an unreadable file would otherwise be re-keyed.
    std::fs::File::open(file).ok()?;
    crate::memory_doc::git_toplevel(&std::fs::canonicalize(file).ok()?)?;
    let key = crate::memory_doc::import_source(file);
    key.strip_suffix(src)
        .filter(|head| head.ends_with('/'))
        .map(|_| key.clone())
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
            if probe.file.is_some() {
                match rekey_note {
                    Some((true, v)) => rekeyed.push(v),
                    Some((false, v)) => rekey_blocked.push(v),
                    None => {}
                }
            }
            match probe.file {
                None => missing.push(json!({
                    "id": d.id,
                    "source": d.source,
                    "origin_path": d.origin_path,
                })),
                Some(None) => {
                    unchanged += 1;
                    if rekey_pending && !dry_run {
                        let new_rev = d.rev + 1;
                        tx.execute(
                            "UPDATE docs SET source = ?1, rev = ?2, modified = ?3 WHERE id = ?4",
                            params![source, new_rev, ts, d.id],
                        )?;
                        insert_event(
                            &tx,
                            Entity::Doc,
                            &d.id,
                            "memory.update",
                            &json!({
                                "title": &d.title,
                                "source": &source,
                                "via": "memory.refresh",
                                "rev": new_rev,
                            }),
                        )?;
                    }
                }
                Some(Some((title, body, meta))) => {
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
            "unchanged": unchanged,
            "rekeyed": rekeyed,
            "rekey_blocked": rekey_blocked,
        }))
    }

    /// Everything `memory.refresh` needs from the filesystem for `d`, read
    /// while no transaction is open: the D257 re-key target, and the file as
    /// [`Engine::origin_changed`] finds it.
    fn probe_origin(&self, d: &OriginDoc) -> Result<OriginProbe, ApiError> {
        let rekey = rekey_target(d);
        let file = match self.origin_changed(
            &d.origin_path,
            d.origin_mtime,
            d.origin_size,
            &d.title,
            &d.body,
        ) {
            None => None,
            Some(false) => Some(None),
            Some(true) => {
                let path = std::path::Path::new(&d.origin_path);
                let (title, body) = crate::memory_doc::read_doc(path)?;
                // Read AFTER the file, not before: the numbers have to
                // describe the bytes just stored, or the next sweep
                // compares a fresh doc against a stale stamp and
                // refreshes it again forever.
                Some(Some((title, body, std::fs::metadata(path).ok())))
            }
        };
        Ok(OriginProbe { rekey, file })
    }
}
