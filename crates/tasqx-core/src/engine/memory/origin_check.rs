//! Whether the files a doc hit came from and cites are still what they were.

use super::*;

/// What a doc hit's file-side checks need, read with its row inside the
/// search's snapshot so the checks run after it closes (#93). Only what a
/// check needs is kept, and only for a check that applies: never the body,
/// which a page of large docs would hold many megabytes of.
pub(super) struct DocFile {
    /// For `stale`, when the doc was imported from a file.
    pub(super) origin: Option<Origin>,
    /// For `stale_refs`, when the caller named a work tree: the refs its
    /// source and body cite, and its project.
    pub(super) refs: Option<(crate::memory_doc::DocRefs, Option<String>)>,
}

/// A doc's origin file as its row records it: `origin_path`, `origin_mtime`,
/// `origin_size`, and the [`doc_fingerprint`] of its stored title and body.
pub(super) struct Origin {
    pub(super) path: String,
    pub(super) mtime: Option<i64>,
    pub(super) size: Option<i64>,
    pub(super) fingerprint: u64,
}

/// A hash of a doc's title and body: what `stale` compares a re-read origin
/// file against, in place of the text itself. Process-local, never stored.
/// A collision reads a changed file as unchanged, an advisory flag missed
/// at odds of one in 2^64.
pub(super) fn doc_fingerprint(title: &str, body: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    title.hash(&mut h);
    body.hash(&mut h);
    h.finish()
}

impl Engine {
    /// Has the file at `origin_path` changed since the doc was read off it?
    ///
    /// `None` when the file is gone or unreadable — the one answer that is
    /// not about content, and the reason this is not a `bool`: a deleted file
    /// must be REPORTED, never mistaken for a doc that needs rewriting or one
    /// that is up to date.
    ///
    /// The stored `origin_mtime` and `origin_size` (D180) are the fast
    /// filter: both matching what the filesystem says now ends the question
    /// without opening the file, which is what lets a whole store be checked
    /// on a turn. The byte compare is the truth. So a `touch` is not a
    /// change: the mtime moves, the fast filter misses, the file is re-read
    /// through [`crate::memory_doc::read_doc`] — the same reader the import
    /// used, so frontmatter and a BOM are cut the same way — and the derived
    /// title and body compare equal.
    ///
    /// A doc whose stored mtime is null (a platform that would not answer for
    /// it) never takes the fast path: two unknowns are not a match.
    pub fn origin_changed(
        &self,
        origin_path: &str,
        origin_mtime: Option<i64>,
        origin_size: Option<i64>,
        title: &str,
        body: &str,
    ) -> Option<bool> {
        self.origin_differs(origin_path, origin_mtime, origin_size, |t, b| {
            t != title || b != body
        })
    }

    /// [`Engine::origin_changed`] with the comparison left to `differs`,
    /// which is given the file's freshly derived title and body when its
    /// stamp has moved: a search compares a fingerprint, not a body it kept.
    fn origin_differs(
        &self,
        origin_path: &str,
        origin_mtime: Option<i64>,
        origin_size: Option<i64>,
        differs: impl FnOnce(&str, &str) -> bool,
    ) -> Option<bool> {
        #[cfg(test)]
        search_tests::origin_read(&self.conn);
        let path = std::path::Path::new(origin_path);
        let meta = std::fs::metadata(path).ok()?;
        if origin_mtime.is_some()
            && origin_mtime == crate::memory_doc::unix_seconds(&meta)
            && origin_size == i64::try_from(meta.len()).ok()
        {
            return Some(false);
        }
        let (fresh_title, fresh_body) = crate::memory_doc::read_doc(path).ok()?;
        Some(differs(&fresh_title, &fresh_body))
    }

    /// A page's file-side checks, run once the search's snapshot is released
    /// (#93): a slow origin path or checkout must not hold the WAL read mark
    /// past the SQL. `stale` says whether a doc's origin file moved on since
    /// its import (#790), `stale_refs` which of its cited paths and symbols
    /// are gone from the caller's checkout (D235).
    pub(super) fn check_page_files(
        &self,
        hits: &mut [Value],
        files: Vec<(usize, DocFile)>,
        refs: Option<&crate::memory_doc::RefRoot>,
    ) {
        #[cfg(test)]
        search_tests::staged(&files);
        for (i, file) in files {
            if let Some(o) = &file.origin {
                hits[i]["stale"] = json!(self.origin_differs(&o.path, o.mtime, o.size, |t, b| {
                    doc_fingerprint(t, b) != o.fingerprint
                }));
            }
            if let (Some(root), Some((doc, project))) = (refs, &file.refs) {
                let check = crate::memory_doc::verify_doc_refs(doc, project.as_deref(), root);
                hits[i]["stale_refs"] = json!(check.stale_refs);
            }
        }
    }
}
