//! D196: the semantic index — reconciling `memory_vectors` with the text it
//! describes, a per-process copy of it, and the retrieval primitive
//! `memory.search` builds its semantic list from.
//!
//! The triggers `storage::vector_index` creates only ever delete, so the
//! table holds a vector for an entry exactly while the entry still holds the
//! text it was built from. What has no row is embedded here, just before a
//! search needs it, and written back with a guard: the source row must still
//! hold the text that was embedded, or nothing is inserted. The write never
//! waits on the lock; when it cannot be made (another writer holds the lock,
//! the file is read-only), the vectors stay in this process's copy and the
//! write is tried again on a later search, without embedding them again. The
//! index never fails a search, and never answers from vectors it has reason
//! to distrust: on an error it answers with none.
//!
//! The copy in memory is keyed on `memory_generation`, a counter pure-SQL
//! triggers bump on every change a semantic list can see, whichever process
//! or binary made it. A store with no such table (read-only, written by an
//! older binary) is keyed on `PRAGMA data_version` instead; that connection
//! cannot write, so another connection's commit is the only change there is.

mod cache;
mod embedding;
mod model_use;
mod persist;
mod rank;
mod reconcile;
mod retrieval;
mod stored;

#[cfg(test)]
mod tests;

pub(super) use cache::VectorCell;
pub(super) use embedding::{doc_vectors, store_doc_vectors};
pub(crate) use rank::{Kind, SemanticFilter, SemanticHit};
pub(crate) use retrieval::SemanticPass;
