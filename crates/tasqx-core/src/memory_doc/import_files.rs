//! The Markdown files under a path, as the documents `memory.import` stores:
//! which files count, the source each is keyed on, and what is read of it. The
//! one reader behind `tasqx memory import` and the `path` of `memory.import`
//! (D357).

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use super::import_source::{canonical, import_source_anywhere};
use super::{import_source, read_doc, unix_seconds};
use crate::ApiError;

/// One alias group [`memory_docs_from_path`] collapsed onto a single doc: the
/// `source` the winning file computed, and every symlink path that reached
/// the same `source` without becoming its own doc.
pub struct AliasGroup {
    /// The source of the file that was read.
    pub source: String,
    /// The links that also lead to it.
    pub via: Vec<String>,
}

/// A file to read, and the source its doc is keyed on.
type Sourced = (PathBuf, String);

/// Read `path` (a file, or a directory's direct `*.md` children) into
/// `memory.import` doc objects, plus one alias group per `source` this batch
/// reached more than once.
///
/// Pure I/O, no store access, so the whole failure surface of an import is
/// exhausted before anything is written.
pub fn memory_docs_from_path(path: &str) -> Result<(Vec<Value>, Vec<AliasGroup>), ApiError> {
    let (winners, aliases) = collapse_aliases(keyed(markdown_files(path)?, import_source));
    let docs = winners
        .iter()
        .map(|(file, source)| file_doc(file, source))
        .collect::<Result<_, _>>()?;
    Ok((docs, aliases))
}

/// What one `path` of `memory.import` may bring in.
pub(crate) struct ImportLimits {
    pub(crate) files: usize,
    pub(crate) bytes: u64,
}

/// Room for a large documentation tree, and a stop for a folder picked by
/// mistake: everything read is held in memory until it is stored (D357).
pub(crate) const PATH_LIMITS: ImportLimits = ImportLimits {
    files: 2_000,
    bytes: 64 * 1024 * 1024,
};

/// [`memory_docs_from_path`] for a caller somewhere else (D357): `path` is
/// absolute, the source keys do not depend on this process's directory, the
/// batch is held to `limits`, and every file that cannot be imported is named
/// at once. An error carries names and reasons, never text out of a file.
pub(crate) fn docs_under_path(
    path: &str,
    limits: &ImportLimits,
) -> Result<(Vec<Value>, Vec<AliasGroup>), ApiError> {
    if !Path::new(path).is_absolute() {
        return Err(ApiError::bad_request(format!(
            "`path` must be absolute, and {path} is not: tasqx may run in another directory \
             than the one you mean"
        )));
    }
    let files = markdown_files(path)?;
    if let [file] = files.as_slice() {
        if !(file.is_file() && is_markdown(file)) {
            return Err(ApiError::bad_request(format!(
                "`path` names a folder or one .md file, and {path} is neither"
            )));
        }
    }
    if files.len() > limits.files {
        return Err(over_limit(path, files.len(), "files", limits.files as u64));
    }
    let (winners, aliases) = collapse_aliases(keyed(files, import_source_anywhere));
    let bytes = winners
        .iter()
        .filter_map(|(file, _)| std::fs::metadata(file).ok())
        .fold(0u64, |sum, meta| sum.saturating_add(meta.len()));
    if bytes > limits.bytes {
        return Err(over_limit(path, bytes, "bytes", limits.bytes));
    }
    Ok((every_doc(&winners, path, limits.bytes)?, aliases))
}

fn over_limit(path: &str, found: impl std::fmt::Display, unit: &str, limit: u64) -> ApiError {
    ApiError::bad_request(format!(
        "nothing was imported: {path} holds {found} {unit} of markdown, and one import takes \
         at most {limit} — import a smaller folder"
    ))
}

/// Each of `files` as a doc, or one refusal naming all that cannot be. The
/// text is held to `limit` as well: a file can grow after it was measured.
pub(crate) fn every_doc(files: &[Sourced], path: &str, limit: u64) -> Result<Vec<Value>, ApiError> {
    let mut docs = Vec::with_capacity(files.len());
    let mut read = 0u64;
    let mut failed = Vec::new();
    for (file, source) in files {
        match file_doc(file, source) {
            Ok(doc) if is_blank(&doc["body"]) => failed.push((file, "it has no text".to_string())),
            Ok(doc) => {
                read += doc["body"].as_str().map_or(0, |text| text.len() as u64);
                if read > limit {
                    return Err(over_limit(path, read, "bytes", limit));
                }
                docs.push(doc);
            }
            Err(e) => failed.push((file, e.message)),
        }
    }
    if failed.is_empty() {
        return Ok(docs);
    }
    Err(cannot_import(&failed))
}

fn is_blank(body: &Value) -> bool {
    body.as_str().is_none_or(|text| text.trim().is_empty())
}

/// How many files a refusal spells out before it counts the rest; its `data`
/// carries them all.
const NAMED_FAILURES: usize = 10;

fn cannot_import(failed: &[(&PathBuf, String)]) -> ApiError {
    let named: Vec<String> = failed
        .iter()
        .take(NAMED_FAILURES)
        .map(|(file, why)| format!("{} ({why})", file.display()))
        .collect();
    let rest = match failed.len().saturating_sub(NAMED_FAILURES) {
        0 => String::new(),
        more => format!(" and {more} more"),
    };
    let rows: Vec<Value> = failed
        .iter()
        .map(|(file, why)| json!({ "path": file.to_string_lossy(), "reason": why }))
        .collect();
    ApiError::new(
        crate::ErrorCode::BadRequest,
        format!(
            "nothing was imported: {} file(s) cannot be imported: {}{rest}",
            failed.len(),
            named.join(", ")
        ),
        Some(json!({ "failed": rows })),
    )
}

/// Each file with the source `key` gives it.
fn keyed(files: Vec<PathBuf>, key: impl Fn(&Path) -> String) -> Vec<Sourced> {
    files
        .into_iter()
        .map(|file| {
            let source = key(&file);
            (file, source)
        })
        .collect()
}

/// The files an import of `path` reads: itself, or the markdown files directly
/// in the directory, sorted.
fn markdown_files(path: &str) -> Result<Vec<PathBuf>, ApiError> {
    let unreadable = |e: std::io::Error| ApiError::bad_request(format!("cannot read {path}: {e}"));
    if !std::fs::metadata(path).map_err(unreadable)?.is_dir() {
        return Ok(vec![PathBuf::from(path)]);
    }
    let mut found: Vec<PathBuf> = std::fs::read_dir(path)
        .map_err(unreadable)?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|file| file.is_file() && is_markdown(file))
        .collect();
    if found.is_empty() {
        return Err(ApiError::bad_request(format!(
            "no .md files found in {path} — memory import takes a markdown file or a \
             directory containing them"
        )));
    }
    found.sort();
    Ok(found)
}

/// Case-insensitive: README.MD is a markdown file on every platform, and
/// skipping it silently on the OS whose filesystems are case-insensitive was
/// the exact wrong place to be strict.
fn is_markdown(file: &Path) -> bool {
    file.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("md"))
}

/// True when `symlink_metadata` says `path` IS a symlink — the file-type check
/// that picks a group's winner (#798), rather than `std::fs::metadata`, which
/// follows the link and would answer for whatever it points at instead.
fn is_symlink(path: &Path) -> bool {
    std::fs::symlink_metadata(path)
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false)
}

/// One file per source, and the links that were dropped for it.
///
/// `import_source` canonicalises (D179), so a directory holding `a.md` and a
/// symlink `b.md -> a.md` computes the SAME `source` for both — and
/// `memory.import` refuses a batch with a duplicated source outright (D174).
/// Rather than surface that refusal, the alias is dropped here before a single
/// body is read: a NON-symlink entry wins its group regardless of where it
/// sorts (#798 — a sorted-first alias used to win and name the real file as
/// the one skipped), and every entry that IS a symlink is reported as an alias
/// of the winner. Groups keep the order their first file has.
fn collapse_aliases(sourced: Vec<Sourced>) -> (Vec<Sourced>, Vec<AliasGroup>) {
    let mut winners = Vec::new();
    let mut aliases = Vec::new();
    let mut seen: HashSet<&str> = HashSet::new();
    for (_, source) in &sourced {
        if !seen.insert(source) {
            continue;
        }
        let group: Vec<&PathBuf> = sourced
            .iter()
            .filter(|(_, s)| s == source)
            .map(|(file, _)| file)
            .collect();
        let winner = group.iter().position(|p| !is_symlink(p)).unwrap_or(0);
        let via: Vec<String> = group
            .iter()
            .enumerate()
            .filter(|&(i, p)| i != winner && is_symlink(p))
            .map(|(_, p)| p.display().to_string())
            .collect();
        winners.push((group[winner].clone(), source.clone()));
        if !via.is_empty() {
            aliases.push(AliasGroup {
                source: source.clone(),
                via,
            });
        }
    }
    (winners, aliases)
}

/// One file as a `memory.import` entry.
fn file_doc(file: &Path, source: &str) -> Result<Value, ApiError> {
    let (title, body) = read_doc(file)?;
    let mut doc = json!({
        "title": title,
        "body": body,
        "source": source,
        // #788/D180: the file this doc was read from, so a later
        // freshness check (#789) can compare the stored doc against the
        // file without a directory walk. The ABSOLUTE path, not
        // `source`'s repo-relative spelling: `source` is identity and has
        // to read the same on every machine (D179), while this one is a
        // pointer back at THIS machine's filesystem.
        "origin_path": canonical(file).to_string_lossy(),
    });
    // Best effort on purpose: a file whose metadata the platform will not
    // answer for still imports, with the fields it cannot state left out
    // rather than filled with a zero a freshness check would read as a
    // real size and a 1970 mtime.
    if let Ok(meta) = std::fs::metadata(file) {
        doc["origin_size"] = json!(meta.len());
        if let Some(secs) = unix_seconds(&meta) {
            doc["origin_mtime"] = json!(secs);
        }
    }
    Ok(doc)
}
