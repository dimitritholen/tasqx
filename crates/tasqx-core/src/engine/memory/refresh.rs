//! `memory.refresh`: read changed origin files again.

use super::doc_write::{upsert_doc, DocWrite};
use super::origin_probe::{probe_origin, OriginDoc, OriginFile, OriginProbe, ReadAgain};
use super::source_identity::docs_under_source;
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

/// The docs a refresh is about, before anybody looked at their files.
pub(crate) struct Refresh {
    docs: Vec<OriginDoc>,
    /// The one doc that was asked for.
    id: Option<String>,
    dry_run: bool,
}

/// A [`Refresh`] and what each of its files says now.
pub(crate) struct ProbedRefresh {
    refresh: Refresh,
    probes: Vec<OriginProbe>,
}

impl Refresh {
    /// Look at every file. No store is needed for it, so none may be held
    /// (D370): a file on a share that is away can take any time.
    pub(crate) fn probe(self) -> ProbedRefresh {
        let probes = self.docs.iter().map(probe_origin).collect();
        ProbedRefresh {
            refresh: self,
            probes,
        }
    }
}

/// The transaction a refresh is written in, and what it did so far.
struct Landing<'a> {
    tx: &'a Transaction<'a>,
    ts: &'a str,
    dry_run: bool,
    done: Done,
}

/// The rows of the answer.
#[derive(Default)]
struct Done {
    checked: i64,
    unchanged: i64,
    refreshed: Vec<Value>,
    missing: Vec<Value>,
    failed: Vec<Value>,
    rekeyed: Vec<Value>,
    rekey_blocked: Vec<Value>,
}

impl Landing<'_> {
    /// Write what `probe` found for `d`, which is still as it was.
    fn land_found(&mut self, d: &OriginDoc, probe: &OriginProbe) -> Result<(), ApiError> {
        match &probe.file {
            OriginFile::Missing => self.done.missing.push(d.named()),
            OriginFile::Blank => self
                .done
                .failed
                .push(d.not_taken(crate::memory_doc::NO_TEXT)),
            OriginFile::Unchanged => {
                self.done.unchanged += 1;
                let to = self.new_key(d, probe)?;
                if to.is_some() && !self.dry_run {
                    rekey(self.tx, self.ts, d, to)?;
                }
            }
            OriginFile::Changed(file) => {
                let source = self.new_key(d, probe)?.or(d.source.as_deref());
                if !self.dry_run {
                    self.write_found(d, file, source)?;
                }
                self.done
                    .refreshed
                    .push(json!({ "id": d.id, "source": d.source }));
            }
        }
        Ok(())
    }

    /// Report `now`, the doc that `was` became while its file was looked at.
    /// Nothing is written: what is stored is newer than what was read for it.
    fn pass_over(&mut self, now: &OriginDoc, was: &OriginDoc, probe: &OriginProbe) {
        if probe.is_in(now, was) {
            self.done.unchanged += 1;
        } else {
            self.done.failed.push(now.changed_meanwhile());
        }
    }

    /// D257: a legacy bare source is re-keyed to what `import_source` gives
    /// the file now, content changed or not, unless another doc has that key.
    fn new_key<'p>(
        &mut self,
        d: &OriginDoc,
        probe: &'p OriginProbe,
    ) -> Result<Option<&'p str>, ApiError> {
        let Some(to) = probe.rekey.as_deref() else {
            return Ok(None);
        };
        let mut row = json!({ "id": d.id, "from": d.source, "to": to });
        let holder = docs_under_source(self.tx, "id", to, |r| r.get::<_, String>(0))?
            .into_iter()
            .find(|holder| *holder != d.id);
        if let Some(holder) = holder {
            row["held_by"] = json!(holder);
            self.done.rekey_blocked.push(row);
            return Ok(None);
        }
        self.done.rekeyed.push(row);
        Ok(Some(to))
    }

    fn write_found(
        &self,
        d: &OriginDoc,
        file: &ReadAgain,
        source: Option<&str>,
    ) -> Result<(), ApiError> {
        upsert_doc(
            self.tx,
            self.ts,
            &DocWrite {
                id: &d.id,
                rev: d.rev + 1,
                title: &file.title,
                body: &file.body,
                source,
                // No opinion: the doc keeps the scope it has.
                project: None,
                origin_path: Some(&d.origin_path),
                origin_mtime: file.origin_mtime,
                origin_size: file.origin_size,
                via: "memory.refresh",
                replaced: true,
            },
        )
    }
}

impl Done {
    fn answer(self) -> Value {
        json!({
            "checked": self.checked,
            "refreshed": self.refreshed,
            "missing": self.missing,
            "failed": self.failed,
            "unchanged": self.unchanged,
            "rekeyed": self.rekeyed,
            "rekey_blocked": self.rekey_blocked,
        })
    }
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
    /// Every file is looked at with the store free, between a read of the docs
    /// and the write transaction (D370). In that transaction the docs are read
    /// again. One that changed meanwhile is not written over: it is listed
    /// under `failed`, or counted as `unchanged` when it has the file's text
    /// already. One that is gone, or has no file any more, is left out.
    pub fn memory_refresh(&self, p: &Value) -> Result<Value, ApiError> {
        self.land_refresh(&self.refresh_docs(p)?.probe())
    }

    /// The docs a `memory.refresh` call is about.
    pub(crate) fn refresh_docs(&self, p: &Value) -> Result<Refresh, ApiError> {
        let dry_run = opt_bool(p, "dry_run")?.unwrap_or(false);
        let id = opt_str_nonempty(p, "id")?;
        let docs = origin_docs(&self.conn, id.as_deref())?;
        if let (Some(id), true) = (&id, docs.is_empty()) {
            return Err(no_origin(&self.conn, id)?);
        }
        Ok(Refresh { docs, id, dry_run })
    }

    /// Store what a refresh found in its files.
    pub(crate) fn land_refresh(&self, probed: &ProbedRefresh) -> Result<Value, ApiError> {
        let ts = now();
        let ProbedRefresh { refresh, probes } = probed;
        let tx = self.begin_mutation()?;
        let held: HashMap<String, OriginDoc> = origin_docs(&tx, refresh.id.as_deref())?
            .into_iter()
            .map(|d| (d.id.clone(), d))
            .collect();
        if let (Some(id), true) = (&refresh.id, held.is_empty()) {
            return Err(no_origin(&tx, id)?);
        }
        let mut landing = Landing {
            tx: &tx,
            ts: &ts,
            dry_run: refresh.dry_run,
            done: Done::default(),
        };
        for (was, probe) in refresh.docs.iter().zip(probes) {
            let Some(now) = held.get(&was.id) else {
                continue;
            };
            landing.done.checked += 1;
            if was == now {
                landing.land_found(was, probe)?;
            } else {
                landing.pass_over(now, was, probe);
            }
        }
        let done = landing.done;
        tx.commit()?;
        Ok(done.answer())
    }
}
