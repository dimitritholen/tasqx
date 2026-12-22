//! One entry of a `memory.import` batch.

use super::source_identity::KeysByOrigin;
use super::*;

/// One entry of a batch, validated.
pub(super) struct Entry {
    pub(super) title: String,
    pub(super) body: String,
    pub(super) source: Option<String>,
    pub(super) origin_path: Option<String>,
    pub(super) origin_mtime: Option<i64>,
    pub(super) origin_size: Option<i64>,
}

impl Entry {
    /// Go under the key of the one doc that was read from the same file, and
    /// under that doc's own spelling of the path.
    pub(super) fn take_known_key(&mut self, known: &KeysByOrigin) {
        let origin = self.origin_path.as_deref().map(std::path::Path::new);
        let key = origin.and_then(|file| known.get(&crate::memory_doc::absolute(file))?.clone());
        if let Some((source, origin)) = key {
            (self.source, self.origin_path) = (Some(source), Some(origin));
        }
    }

    pub(super) fn read(entry: &Value) -> Result<Self, ApiError> {
        let dv = import_shape("", "doc", entry)?;
        import_keys(
            "",
            "doc",
            dv,
            &[
                "title",
                "body",
                "source",
                "origin_path",
                "origin_mtime",
                "origin_size",
            ],
        )?;
        Ok(Self {
            title: req_str(dv, "title")?,
            body: req_str(dv, "body")?,
            source: opt_str_nonempty(dv, "source")?,
            // #788/D180: where the file was and what it looked like when it
            // was read. Optional on every entry — the JSON API is reachable
            // by a caller with no filesystem at all — and never identity:
            // `source` is what a re-import keys on (D174), these three are
            // only what a later freshness check (#789) compares against.
            origin_path: opt_str_nonempty(dv, "origin_path")?,
            origin_mtime: opt_i64(dv, "origin_mtime")?,
            origin_size: opt_i64(dv, "origin_size")?,
        })
    }
}
