//! Reading a single markdown file into a memory doc's `(title, body)`.
//!
//! Moved out of `tasqx-cli`'s `memory_docs_from_path` (#787) so the engine
//! can re-read the same file itself — the refresh sweep (#789) and the
//! stale-flag check (#790) both run inside the engine, including under the
//! MCP server, where `tasqx-cli` is not linked.

mod import_source;
mod read;
mod refs;
mod source_spelling;
mod verify;

#[cfg(test)]
mod read_tests;
#[cfg(test)]
mod refs_tests;
#[cfg(test)]
mod verify_tests;

pub use import_source::import_source;
pub(crate) use import_source::{git_toplevel, repo_dir};
pub use read::{read_doc, unix_seconds};
pub(crate) use refs::{extract_refs, DocRefs};
pub use source_spelling::source_identity;
pub(crate) use source_spelling::source_spellings;
pub(crate) use verify::verify_doc_refs;
pub use verify::{verify_refs, RefCheck, RefRoot, RefStatus};
