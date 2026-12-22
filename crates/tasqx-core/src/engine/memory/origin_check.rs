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

/// What a file says now, held against the stamp of when it was last read.
pub(super) enum OriginText {
    /// Gone or unreadable: the one answer that is not about content. A deleted
    /// file must be REPORTED, never mistaken for a doc that needs rewriting or
    /// one that is up to date.
    Missing,
    /// The stamp is the stored one, and the file was not opened.
    SameStamp,
    /// Its title and body, which may still be the stored ones.
    Read(String, String),
}

/// Has the file at `path` changed since the doc was read off it?
///
/// The stored `mtime` and `size` (D180) are the fast filter: both matching
/// what the filesystem says now ends the question without opening the file,
/// which is what lets a whole store be checked on a turn. The byte compare,
/// the caller's, is the truth. So a `touch` is not a change: the mtime moves,
/// the fast filter misses, the file is re-read through
/// [`crate::memory_doc::read_doc`] — the same reader the import used, so
/// frontmatter and a BOM are cut the same way — and the derived title and
/// body compare equal.
///
/// A doc whose stored mtime is null (a platform that would not answer for
/// it) never takes the fast path: two unknowns are not a match.
pub(super) fn origin_text(path: &str, mtime: Option<i64>, size: Option<i64>) -> OriginText {
    let path = std::path::Path::new(path);
    let Ok(meta) = std::fs::metadata(path) else {
        return OriginText::Missing;
    };
    if mtime.is_some()
        && mtime == crate::memory_doc::unix_seconds(&meta)
        && size == i64::try_from(meta.len()).ok()
    {
        return OriginText::SameStamp;
    }
    match crate::memory_doc::read_doc(path) {
        Ok((title, body)) => OriginText::Read(title, body),
        Err(_) => OriginText::Missing,
    }
}

impl Origin {
    /// Whether the file has other text than the doc; `None` without the file.
    fn stale(&self) -> Option<bool> {
        match origin_text(&self.path, self.mtime, self.size) {
            OriginText::Missing => None,
            OriginText::SameStamp => Some(false),
            OriginText::Read(title, body) => {
                Some(doc_fingerprint(&title, &body) != self.fingerprint)
            }
        }
    }
}

impl Engine {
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
                #[cfg(test)]
                search_tests::origin_read(&self.conn);
                hits[i]["stale"] = json!(o.stale());
            }
            if let (Some(root), Some((doc, project))) = (refs, &file.refs) {
                let check = crate::memory_doc::verify_doc_refs(doc, project.as_deref(), root);
                hits[i]["stale_refs"] = json!(check.stale_refs);
            }
        }
    }
}
