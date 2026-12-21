//! The Markdown files under a path, as the documents `memory import` and
//! `memory verify` work on.

use serde_json::{json, Value};

/// One alias group `memory_docs_from_path` collapsed onto a single doc: the
/// `source` the winning file computed, and every symlink path that reached
/// the same `source` without becoming its own doc.
pub(crate) struct AliasGroup {
    pub(crate) source: String,
    pub(crate) via: Vec<String>,
}

/// True when `symlink_metadata` says `path` IS a symlink — the file-type
/// check `memory_docs_from_path` uses to pick a group's winner (#798), rather
/// than `std::fs::metadata`, which follows the link and would answer for
/// whatever it points at instead.
fn is_symlink(path: &std::path::Path) -> bool {
    std::fs::symlink_metadata(path)
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false)
}

/// Read `path` (a file, or a directory's direct `*.md` children) into
/// `memory.import` doc objects, plus one alias group per `source` this batch
/// reached more than once.
///
/// `import_source` canonicalises (D179), so a directory holding `a.md` and a
/// symlink `b.md -> a.md` computes the SAME `source` for both — and
/// `memory.import` refuses a batch with a duplicated source outright (D174).
/// Rather than surface that refusal, the alias is dropped here before the
/// batch is built: a NON-symlink entry wins its group regardless of where it
/// sorts (#798 — a sorted-first alias used to win and name the real file as
/// the one skipped), and every entry `symlink_metadata` actually marks as a
/// symlink is reported as an alias of the winner.
///
/// Pure I/O — no store access — so the whole failure surface of an import is
/// exhausted before anything is written.
pub(crate) fn memory_docs_from_path(
    path: &str,
) -> Result<(Vec<Value>, Vec<AliasGroup>), tasqx_core::ApiError> {
    let meta = std::fs::metadata(path)
        .map_err(|e| tasqx_core::ApiError::bad_request(format!("cannot read {path}: {e}")))?;
    let files: Vec<std::path::PathBuf> = if meta.is_dir() {
        let mut found: Vec<std::path::PathBuf> = std::fs::read_dir(path)
            .map_err(|e| tasqx_core::ApiError::bad_request(format!("cannot read {path}: {e}")))?
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            // Case-insensitive: README.MD is a markdown file on every
            // platform, and skipping it silently on the OS whose filesystems
            // are case-insensitive was the exact wrong place to be strict.
            .filter(|p| {
                p.is_file()
                    && p.extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(|e| e.eq_ignore_ascii_case("md"))
            })
            .collect();
        found.sort();
        if found.is_empty() {
            return Err(tasqx_core::ApiError::bad_request(format!(
                "no .md files found in {path} — memory import takes a markdown file or a \
                 directory containing them"
            )));
        }
        found
    } else {
        vec![std::path::PathBuf::from(path)]
    };

    // Compute every source before reading a single body, so a group sharing
    // one source (a symlink alias) is settled — and the losers skipped —
    // before any content is read. Grouped by first-seen order in `files`,
    // which is already sorted; within a group, the winner is decided by file
    // type, not by which entry got there first (#798).
    let sourced: Vec<(String, &std::path::Path)> = files
        .iter()
        .map(|f| (tasqx_core::memory_doc::import_source(f), f.as_path()))
        .collect();

    let mut winners: Vec<(&std::path::Path, String)> = Vec::new();
    let mut aliases: Vec<AliasGroup> = Vec::new();
    let mut seen: std::collections::HashSet<&str> = std::collections::HashSet::new();
    for (source, _) in &sourced {
        if !seen.insert(source) {
            continue;
        }
        let group: Vec<&std::path::Path> = sourced
            .iter()
            .filter(|(s, _)| s == source)
            .map(|(_, p)| *p)
            .collect();
        let winner_idx = group.iter().position(|p| !is_symlink(p)).unwrap_or(0);
        let via: Vec<String> = group
            .iter()
            .enumerate()
            .filter(|&(i, p)| i != winner_idx && is_symlink(p))
            .map(|(_, p)| p.display().to_string())
            .collect();
        winners.push((group[winner_idx], source.clone()));
        if !via.is_empty() {
            aliases.push(AliasGroup {
                source: source.clone(),
                via,
            });
        }
    }

    // BOM strip, frontmatter cut and title derivation live in
    // `tasqx_core::memory_doc::read_doc` (#787) — the engine needs the same
    // file-to-`(title, body)` reader for its own refresh sweep (#789) and
    // stale-flag check (#790), including under the MCP server.
    let mut docs = Vec::new();
    for (file, source) in &winners {
        let (title, body) = tasqx_core::memory_doc::read_doc(file)?;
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
            if let Some(secs) = tasqx_core::memory_doc::unix_seconds(&meta) {
                doc["origin_mtime"] = json!(secs);
            }
        }
        docs.push(doc);
    }
    Ok((docs, aliases))
}

/// `file`'s canonical absolute path, falling back to the path as given when
/// the filesystem cannot answer — a broken symlink, or a race with whoever is
/// editing the directory being imported. Shared by `source` (D179) and
/// `origin_path` (D180) so the two can never disagree about which file this
/// is.
fn canonical(file: &std::path::Path) -> std::path::PathBuf {
    std::fs::canonicalize(file).unwrap_or_else(|_| file.to_path_buf())
}

#[cfg(test)]
mod tests;
