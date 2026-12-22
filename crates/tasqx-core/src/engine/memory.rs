//! The D41 memory subsystem: retrieval over docs and annotations.
//!
//! `memory.search` promises ranked hits, not a ranking algorithm: FTS5's bm25
//! (D41) and the static embedding model's meaning (D196, `vectors.rs`) are
//! two lists behind one wire shape, fused by reciprocal rank, and every hit
//! says which of them found it.

use super::*;

mod add;
mod doc_write;
mod fusion;
mod get;
mod hit_rows;
mod import;
mod import_entry;
mod import_request;
mod lexical;
mod list;
mod match_expr;
mod meaning;
mod origin_check;
mod origin_probe;
mod refresh;
mod remove;
mod replace_guard;
mod search;
mod search_fused;
mod search_params;
mod session_rulings;
mod source_identity;
mod update;

#[cfg(test)]
mod doc_tests;
#[cfg(test)]
mod fusion_tests;
#[cfg(test)]
mod match_expr_tests;
#[cfg(test)]
mod search_tests;

pub(super) use doc_write::{delete_doc, insert_new_doc, NewDoc};
pub(crate) use import_request::import_request;
pub(super) use match_expr::content_words;
pub(crate) use replace_guard::import_looking_between;
pub use search_params::{MEMORY_MIN_SIMILARITY, MEMORY_SCOPES, MEMORY_SEARCH_MODES};
pub use session_rulings::{SessionDoc, SessionRulings};
pub(crate) use source_identity::{docs_under_source, refuse_source_held_elsewhere};
