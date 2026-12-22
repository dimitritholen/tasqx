//! D174: a doc's `source` names one doc.

use super::*;

/// D174: a doc's `source` is its identity — the key `memory.import` replaces
/// by, compared as [`source_identity`](crate::memory_doc::source_identity)
/// spells it (D340) — so a write that would give `id` a source a DIFFERENT doc already holds
/// is a `conflict` naming that doc, never a second holder. Every door that
/// sets `source` from a caller (`memory.add`, `memory.update`, `store.import`)
/// asks here first; the partial UNIQUE index `idx_docs_source` is the
/// backstop that would otherwise answer with a raw constraint failure. An
/// empty source is no identity, exactly like none: the index leaves it out.
pub(crate) fn refuse_source_held_elsewhere(
    conn: &Connection,
    source: Option<&str>,
    id: &str,
) -> Result<(), ApiError> {
    let Some(source) = source.filter(|s| !s.is_empty()) else {
        return Ok(());
    };
    let holder = docs_under_source(conn, "id", source, |r| r.get::<_, String>(0))?
        .into_iter()
        .find(|holder| holder != id);
    match holder {
        None => Ok(()),
        Some(other) => Err(ApiError::conflict(format!(
            "source {source:?} already belongs to memory doc {other}: a source names one \
             doc — update {other} instead, or give {id} another source"
        ))),
    }
}

/// D174: refuse a `memory.import` batch that names one `source` twice.
pub(super) fn refuse_repeated_sources(docs: &[Value]) -> Result<(), ApiError> {
    let mut seen = HashSet::new();
    let mut twice: Vec<&str> = Vec::new();
    let sources = docs.iter().filter_map(|d| d.get("source")?.as_str());
    for src in sources.filter(|s| !s.is_empty()) {
        if !seen.insert(crate::memory_doc::source_identity(src)) && !twice.contains(&src) {
            twice.push(src);
        }
    }
    if !twice.is_empty() {
        return Err(ApiError::bad_request(format!(
            "memory.import names the same source more than once: {} — a source \
             names one doc, so send each file once",
            twice.join(", ")
        )));
    }
    Ok(())
}

/// The doc a `memory.import` entry's `source` names, if any (D340): the one
/// stored under exactly that source, or else one stored under another
/// spelling of it.
pub(super) fn existing_doc_by_source(
    tx: &Transaction,
    source: Option<&str>,
) -> Result<Option<Existing>, ApiError> {
    let Some(source) = source else {
        return Ok(None);
    };
    let cols = "id, rev, title, origin_path, body, project, source";
    let found = docs_under_source(tx, cols, source, |r| {
        Ok(Existing {
            id: r.get(0)?,
            rev: r.get(1)?,
            title: r.get(2)?,
            origin_path: r.get(3)?,
            body: r.get(4)?,
            project: r.get(5)?,
            source: r.get(6)?,
        })
    })?;
    Ok(found.into_iter().next())
}

/// The source and origin of the one doc each file was read into, by the
/// file's path in one spelling; `None` where two docs came from one file.
pub(super) type KeysByOrigin = HashMap<String, Option<(String, String)>>;

/// [`KeysByOrigin`] of the whole store, for an import by `path` (D357): it
/// keys a file outside a repository on its whole path, and the CLI on the
/// directory it ran in, so the key alone would make a second doc of the file.
pub(super) fn keys_by_origin(conn: &Connection) -> Result<KeysByOrigin, ApiError> {
    let mut stmt = conn.prepare(
        "SELECT source, origin_path FROM docs WHERE source <> '' AND origin_path IS NOT NULL",
    )?;
    let mut keys = KeysByOrigin::new();
    for row in stmt.query_map([], |r| Ok((r.get(0)?, r.get::<_, String>(1)?)))? {
        let (source, origin) = row?;
        keys.entry(crate::memory_doc::absolute(std::path::Path::new(&origin)))
            .and_modify(|key| *key = None)
            .or_insert(Some((source, origin)));
    }
    Ok(keys)
}

/// `cols` of every doc whose source names the same document as `source`
/// (D340), the one stored under exactly `source` first. One lookup on the
/// D174 index per spelling, so every door that asks which doc a source names
/// asks it the same way.
pub(crate) fn docs_under_source<T>(
    conn: &Connection,
    cols: &str,
    source: &str,
    row: impl FnMut(&rusqlite::Row<'_>) -> rusqlite::Result<T>,
) -> Result<Vec<T>, ApiError> {
    let spellings = crate::memory_doc::source_spellings(source);
    let marks = vec!["?"; spellings.len()].join(", ");
    let sql = format!(
        "SELECT {cols} FROM docs WHERE source IN ({marks}) AND source <> '' \
         ORDER BY source = ? DESC"
    );
    let args = spellings.iter().map(String::as_str).chain([source]);
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(rusqlite::params_from_iter(args), row)?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

/// The row a `memory.import` entry's `source` already names, as far as the
/// replace-or-no-op decision needs it.
pub(super) struct Existing {
    pub(super) id: String,
    pub(super) rev: i64,
    pub(super) title: String,
    pub(super) origin_path: Option<String>,
    pub(super) body: String,
    pub(super) project: Option<String>,
    /// As it is stored: the entry may spell it another way (D340).
    pub(super) source: Option<String>,
}
impl Existing {
    /// Whether this row already holds what the entry brings, so importing it
    /// is a no-op (D221). A batch that names no `project` has no opinion on
    /// scope, and a source in another spelling is the same document (D340).
    pub(super) fn holds(&self, title: &str, body: &str, project: Option<&str>) -> bool {
        self.title == title
            && self.body == body
            && project.is_none_or(|p| self.project.as_deref() == Some(p))
    }
}
