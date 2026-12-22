//! The Markdown files under a path, as the documents `memory.import` stores:
//! which files count, the source each is keyed on, and what is read of it. The
//! one reader behind `tasqx memory import` and the `path` of `memory.import`
//! (D357).

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use super::import_source::canonical;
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
    let sourced = markdown_files(path)?
        .into_iter()
        .map(|file| {
            let source = import_source(&file);
            (file, source)
        })
        .collect();
    let (winners, aliases) = collapse_aliases(sourced);
    let docs = winners
        .iter()
        .map(|(file, source)| file_doc(file, source))
        .collect::<Result<_, _>>()?;
    Ok((docs, aliases))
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
