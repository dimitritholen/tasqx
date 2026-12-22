//! What `memory.refresh` finds on disk for a doc, looked at before it writes.

use super::origin_check::{origin_text, OriginText};
use super::*;

/// A doc that names an origin file, as `memory.refresh` reads it back. Two that
/// are equal are one row nobody changed: `store.import` can put another text
/// back at the same revision, so the revision alone does not say so.
#[derive(PartialEq, Eq)]
pub(super) struct OriginDoc {
    pub(super) id: String,
    pub(super) source: Option<String>,
    pub(super) rev: i64,
    pub(super) title: String,
    pub(super) body: String,
    pub(super) origin_path: String,
    pub(super) origin_mtime: Option<i64>,
    pub(super) origin_size: Option<i64>,
}

/// Why a file's text was not taken, when its doc is no longer the one the file
/// was read for (D370).
const DOC_CHANGED: &str = "the document changed while the files were read";

impl OriginDoc {
    /// The row of `failed`: a file whose text was not taken.
    pub(super) fn not_taken(&self, reason: &str) -> Value {
        let mut row = self.named();
        row["reason"] = json!(reason);
        row
    }

    pub(super) fn changed_meanwhile(&self) -> Value {
        self.not_taken(DOC_CHANGED)
    }

    /// The doc and its file, for a row that says what is wrong with the file.
    pub(super) fn named(&self) -> Value {
        json!({ "id": self.id, "source": self.source, "origin_path": self.origin_path })
    }
}

/// What `memory.refresh` found on disk for one [`OriginDoc`].
pub(super) struct OriginProbe {
    /// [`rekey_target`]'s answer.
    pub(super) rekey: Option<String>,
    pub(super) file: OriginFile,
}

impl OriginProbe {
    /// Whether `now` is a doc of the file `was` was read from, and holds the
    /// text that file has: somebody else was first, and nothing is left to do.
    pub(super) fn is_in(&self, now: &OriginDoc, was: &OriginDoc) -> bool {
        let (title, body) = match &self.file {
            OriginFile::Changed(file) => (&file.title, &file.body),
            OriginFile::Unchanged => (&was.title, &was.body),
            OriginFile::Missing | OriginFile::Blank => return false,
        };
        now.origin_path == was.origin_path && &now.title == title && &now.body == body
    }
}

/// The file of a doc, held against the doc.
pub(super) enum OriginFile {
    /// Gone or unreadable.
    Missing,
    /// There, with no text in it: an editor or a sync tool can leave a file so
    /// for a moment, and that is nothing to replace a doc with (D357).
    Blank,
    Unchanged,
    Changed(ReadAgain),
}

/// What a changed file says now, and its stamp from right after it was read.
pub(super) struct ReadAgain {
    pub(super) title: String,
    pub(super) body: String,
    pub(super) origin_mtime: Option<i64>,
    pub(super) origin_size: Option<i64>,
}

/// D257: the D203 key for `d`'s file when `d.source` is a strict path-suffix
/// of it — a legacy spelling of the same file — and `None` otherwise (a
/// source set by hand to something unrelated, a missing file, or a file
/// outside any git work tree, whose key would depend on the process's cwd).
fn rekey_target(d: &OriginDoc) -> Option<String> {
    let src = d.source.as_deref().filter(|s| !s.is_empty())?;
    let file = std::path::Path::new(&d.origin_path);
    // Opened, not just stat'ed: a matching mtime and size skip the read in
    // `origin_text`, so an unreadable file would otherwise be re-keyed.
    std::fs::File::open(file).ok()?;
    crate::memory_doc::git_toplevel(&std::fs::canonicalize(file).ok()?)?;
    let key = crate::memory_doc::import_source(file);
    key.strip_suffix(src)
        .filter(|head| head.ends_with('/'))
        .map(|_| key.clone())
}

/// Everything `memory.refresh` needs from the filesystem for `d`: the D257
/// re-key target, and the file held against the doc. Called with the store
/// free (D370), so it takes no engine.
pub(super) fn probe_origin(d: &OriginDoc) -> OriginProbe {
    #[cfg(test)]
    crate::memory_doc::held_file::look(&d.origin_path);
    let rekey = rekey_target(d);
    let file = match origin_text(&d.origin_path, d.origin_mtime, d.origin_size) {
        OriginText::Missing => OriginFile::Missing,
        OriginText::SameStamp => OriginFile::Unchanged,
        OriginText::Read(title, body) if title == d.title && body == d.body => {
            OriginFile::Unchanged
        }
        OriginText::Read(_, body) if crate::memory_doc::is_blank(&body) => OriginFile::Blank,
        OriginText::Read(title, body) => {
            // Read AFTER the file, not before: the numbers have to
            // describe the bytes just stored, or the next sweep
            // compares a fresh doc against a stale stamp and
            // refreshes it again forever.
            let meta = std::fs::metadata(&d.origin_path).ok();
            OriginFile::Changed(ReadAgain {
                title,
                body,
                origin_mtime: meta.as_ref().and_then(crate::memory_doc::unix_seconds),
                origin_size: meta.and_then(|m| i64::try_from(m.len()).ok()),
            })
        }
    };
    OriginProbe { rekey, file }
}
