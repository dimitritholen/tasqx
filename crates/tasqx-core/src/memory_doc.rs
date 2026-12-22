//! Reading markdown files into memory docs: one file's `(title, body)`, and
//! the files of a folder as an import batch.
//!
//! In the engine and not in `tasqx-cli`, so it can read the same files itself:
//! the refresh sweep (#789), the stale-flag check (#790) and an import by
//! `path` (D357) all run here, also in a daemon and under the MCP server.

#[cfg(test)]
pub(crate) mod held_file;
mod import_files;
mod import_source;
mod read;
mod refs;
mod source_spelling;
mod verify;

#[cfg(test)]
mod import_files_tests;
#[cfg(test)]
mod import_source_tests;
#[cfg(test)]
mod read_tests;
#[cfg(test)]
mod refs_tests;
#[cfg(test)]
mod verify_tests;

pub(crate) use import_files::{docs_under_path, PATH_LIMITS};
pub use import_files::{memory_docs_from_path, AliasGroup};
pub use import_source::import_source;
pub(crate) use import_source::{absolute, git_toplevel, repo_dir};
pub(crate) use read::{is_blank, NO_TEXT};
pub use read::{read_doc, unix_seconds};
pub(crate) use refs::{extract_refs, DocRefs};
pub use source_spelling::source_identity;
pub(crate) use source_spelling::source_spellings;
pub(crate) use verify::verify_doc_refs;
pub use verify::{verify_refs, RefCheck, RefRoot, RefStatus};
