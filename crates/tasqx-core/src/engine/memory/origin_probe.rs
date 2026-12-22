//! What `memory.refresh` finds on disk for a doc, looked at before it writes.

use super::*;

/// A doc that names an origin file, as `memory.refresh` reads it back.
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

impl OriginDoc {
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
    // `origin_changed`, so an unreadable file would otherwise be re-keyed.
    std::fs::File::open(file).ok()?;
    crate::memory_doc::git_toplevel(&std::fs::canonicalize(file).ok()?)?;
    let key = crate::memory_doc::import_source(file);
    key.strip_suffix(src)
        .filter(|head| head.ends_with('/'))
        .map(|_| key.clone())
}

impl Engine {
    /// Everything `memory.refresh` needs from the filesystem for `d`, read
    /// while no transaction is open: the D257 re-key target, and the file as
    /// [`Engine::origin_changed`] finds it.
    pub(super) fn probe_origin(&self, d: &OriginDoc) -> Result<OriginProbe, ApiError> {
        let rekey = rekey_target(d);
        let file = match self.origin_changed(
            &d.origin_path,
            d.origin_mtime,
            d.origin_size,
            &d.title,
            &d.body,
        ) {
            None => OriginFile::Missing,
            Some(false) => OriginFile::Unchanged,
            Some(true) => {
                let path = std::path::Path::new(&d.origin_path);
                let (title, body) = crate::memory_doc::read_doc(path)?;
                // Read AFTER the file, not before: the numbers have to
                // describe the bytes just stored, or the next sweep
                // compares a fresh doc against a stale stamp and
                // refreshes it again forever.
                let meta = std::fs::metadata(path).ok();
                if crate::memory_doc::is_blank(&body) {
                    OriginFile::Blank
                } else {
                    OriginFile::Changed(ReadAgain {
                        title,
                        body,
                        origin_mtime: meta.as_ref().and_then(crate::memory_doc::unix_seconds),
                        origin_size: meta.and_then(|m| i64::try_from(m.len()).ok()),
                    })
                }
            }
        };
        Ok(OriginProbe { rekey, file })
    }
}
