//! D174, D203: a doc's `source` names one doc, and which file may replace it.

use super::*;

/// D174: a doc's `source` is its identity — the key `memory.import` replaces
/// by — so a write that would give `id` a source a DIFFERENT doc already holds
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
    let holder: Option<String> = conn
        .query_row(
            // `source <> ''` restates the index's predicate so the planner
            // can use it; the filter above already guarantees it holds.
            "SELECT id FROM docs WHERE source = ?1 AND source <> '' AND id <> ?2",
            params![source, id],
            |r| r.get(0),
        )
        .optional()?;
    match holder {
        None => Ok(()),
        Some(other) => Err(ApiError::conflict(format!(
            "source {source:?} already belongs to memory doc {other}: a source names one \
             doc (D174) — update {other} instead, or give {id} another source"
        ))),
    }
}

/// #972/D203: a `memory.import` replace keyed on a `source` whose stored doc
/// was read from a DIFFERENT file than this one is two files sharing one key
/// — two clones under the same directory name — not a re-import, and going
/// ahead would overwrite the other file's doc beyond `undo`. A `conflict`
/// naming the doc, its source and both files refuses it.
///
/// Only when both files are known and the stored one still exists here: an
/// incoming doc with no origin (a JSON-API caller) carries no claim, and a
/// stored file that is gone (the repo moved, or the store was synced from
/// another machine whose paths these are) is not a competing file, so both
/// replace as they always did. Legacy rows with no origin never reach here.
///
/// "Gone" is `try_exists` answering `Ok(false)`, not `exists()`: that one
/// says `false` on a metadata error too, and a present-but-unreadable file
/// would then lose its doc. An error refuses with `bad_request`, the code
/// `memory_doc::read_doc` gives a file it cannot read. Two files in one
/// repository — a linked worktree and its main checkout, which share keys
/// by design (D203) — are a re-import, not a competitor.
pub(super) fn refuse_replace_from_another_file(
    id: &str,
    source: &str,
    stored: &str,
    incoming: Option<&str>,
) -> Result<(), ApiError> {
    let Some(incoming) = incoming.filter(|incoming| *incoming != stored) else {
        return Ok(());
    };
    match std::path::Path::new(stored).try_exists() {
        Ok(false) => Ok(()),
        Err(e) => Err(ApiError::bad_request(format!(
            "source {source:?} already belongs to memory doc {id}, read from {stored}, and \
             that file cannot be checked ({e}); this import read {incoming} (D203) — nothing \
             was imported, so the stored doc is not overwritten"
        ))),
        Ok(true) if same_repository(stored, incoming) => Ok(()),
        Ok(true) => Err(ApiError::conflict(format!(
            "source {source:?} already belongs to memory doc {id}, read from {stored}; \
             this import read {incoming}, a different file under the same key (D203) — \
             nothing was imported. Rename one checkout's directory, or `tasqx memory rm \
             {id}` if the stored doc is obsolete"
        ))),
    }
}

/// Whether `a` and `b` sit in one git repository: their toplevels resolve,
/// through a linked worktree's `commondir`, to the same main checkout — the
/// resolution `import_source` keys on (`memory_doc::repo_dir`). Outside a
/// git work tree, or where the chain cannot be read, there is no shared
/// repository to claim, so the answer is `false` and the guard stands.
fn same_repository(a: &str, b: &str) -> bool {
    let repo = |file: &str| {
        let toplevel = crate::memory_doc::git_toplevel(std::path::Path::new(file))?;
        let dir = crate::memory_doc::repo_dir(&toplevel);
        Some(std::fs::canonicalize(&dir).unwrap_or(dir))
    };
    matches!((repo(a), repo(b)), (Some(a), Some(b)) if a == b)
}

/// D174: refuse a `memory.import` batch that names one `source` twice.
pub(super) fn refuse_repeated_sources(docs: &[Value]) -> Result<(), ApiError> {
    let mut seen = HashSet::new();
    let mut twice: Vec<&str> = Vec::new();
    let sources = docs.iter().filter_map(|d| d.get("source")?.as_str());
    for src in sources.filter(|s| !s.is_empty()) {
        if !seen.insert(src) && !twice.contains(&src) {
            twice.push(src);
        }
    }
    if !twice.is_empty() {
        return Err(ApiError::bad_request(format!(
            "memory.import names the same source more than once: {} — a source \
             names one doc (D174), so send each file once",
            twice.join(", ")
        )));
    }
    Ok(())
}

/// The doc already stored under `source`, if any.
pub(super) fn existing_doc_by_source(
    tx: &Transaction,
    source: Option<&str>,
) -> Result<Option<Existing>, ApiError> {
    Ok(match source {
        Some(src) => tx
            .query_row(
                "SELECT id, rev, title, origin_path, body, project \
                 FROM docs WHERE source = ?1",
                params![src],
                |r| {
                    Ok(Existing {
                        id: r.get(0)?,
                        rev: r.get(1)?,
                        title: r.get(2)?,
                        origin_path: r.get(3)?,
                        body: r.get(4)?,
                        project: r.get(5)?,
                    })
                },
            )
            .optional()?,
        None => None,
    })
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
}
