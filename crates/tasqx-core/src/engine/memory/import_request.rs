//! What a `memory.import` call asks for, read before the store is touched.

use std::borrow::Cow;

use super::source_identity::refuse_repeated_sources;
use super::*;
use crate::memory_doc::{docs_under_path, AliasGroup, PATH_LIMITS};

/// A `memory.import` call with the files it names already read (D357): the
/// whole of it that needs no store, so a daemon does it before it takes the
/// engine lock every other client waits for.
pub(crate) struct ImportRequest<'a> {
    pub(super) docs: Cow<'a, [Value]>,
    pub(super) project: Option<String>,
    /// The links a `path` import left out; `None` for a batch of `docs`.
    pub(super) aliases: Option<Vec<AliasGroup>>,
}

/// Read a `memory.import` call: its batch, from `docs` or off the disk from
/// `path`, and the project it is for.
pub(crate) fn import_request(p: &Value) -> Result<ImportRequest<'_>, ApiError> {
    let docs = opt_array(p, "docs").map_err(|e| needs_docs_or_path(&e.message))?;
    let path = opt_str_nonempty(p, "path")?;
    // #657: one project for the whole batch. A directory import is one
    // source of docs — asking a caller to repeat the same `project` on
    // every entry would earn nothing `memory.add --project` does not
    // already cover one doc at a time.
    let project = opt_str_nonempty(p, "project")?;
    let (docs, aliases) = match (docs, path) {
        (Some(_), Some(_)) => {
            return Err(ApiError::bad_request(
                "memory.import takes `docs` or a `path`, not both",
            ))
        }
        (None, None) => {
            return Err(needs_docs_or_path(
                "missing required field: docs (an array)",
            ))
        }
        (Some(docs), None) => (Cow::Borrowed(docs.as_slice()), None),
        (None, Some(path)) => {
            let (docs, aliases) = docs_under_path(&path, &PATH_LIMITS)?;
            (Cow::Owned(docs), Some(aliases))
        }
    };
    // D174: a source names one doc, so a batch naming it twice asks for
    // two docs on one identity — it used to insert the first and replace
    // it with the second, reporting two entries for one id. Refused whole,
    // before the write lock is taken. A malformed `source` is left to the
    // per-doc validation, and so is `""`, which is no identity.
    refuse_repeated_sources(&docs)?;
    Ok(ImportRequest {
        docs,
        project,
        aliases,
    })
}

fn needs_docs_or_path(why: &str) -> ApiError {
    ApiError::bad_request(format!(
        "{why} — memory.import requires a `docs` array or the `path` of a folder"
    ))
}
