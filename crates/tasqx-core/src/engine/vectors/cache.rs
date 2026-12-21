//! This process's copy of the vectors, and the key it was read at.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use rusqlite::Connection;

use super::model_use::Touch;
use super::rank::Kind;
use crate::embed::{StoredVector, BLOB_LEN};

/// A project name or a task id, shared by every entry that carries it: a
/// task's notes all hold the same two, and a copy each was an allocation
/// per vector on every load (task #14).
pub(super) type Shared = Arc<str>;

/// An entry and every chunk vector it has, with what the filter needs.
pub(in crate::engine) struct Entry {
    pub(super) kind: Kind,
    pub(super) owner_id: String,
    pub(super) project: Option<Shared>,
    /// An annotation's task; `None` for a doc.
    pub(super) task_id: Option<Shared>,
    pub(super) chunks: Vec<(i64, StoredVector)>,
}

/// What the copy was read at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Key {
    /// `memory_generation.gen`.
    Generation(i64),
    /// `PRAGMA data_version`, on a store without the index's tables.
    Unindexed(i64),
}

/// The per-process copy of the current model's vectors.
#[derive(Default)]
pub(in crate::engine) struct VectorCache {
    pub(super) key: Option<Key>,
    /// Every entry at `key` is in `entries`, stored or waiting in
    /// `unpersisted`, so a search at the same key embeds nothing.
    pub(super) complete: bool,
    pub(super) entries: Vec<Entry>,
    /// Embedded at `key` but not yet written: retried on a later search.
    pub(super) unpersisted: Vec<Pending>,
    /// When this process last saw the model's `last_used` recorded, in unix
    /// seconds; it is written at most once a day.
    pub(super) touched: Option<Touch>,
    /// A busy timeout [`NoWait`] could not put back. The next reconcile puts
    /// it back before anything else, and writes nothing until it has.
    pub(super) lost_timeout: Cell<Option<Duration>>,
    /// Entries embedded by this copy.
    #[cfg(test)]
    pub(super) embedded: usize,
    /// Times the copy was read from the store.
    #[cfg(test)]
    pub(super) loads: usize,
    /// Runs between a reconcile's scan and the end of its snapshot, so a
    /// test can land another writer's change exactly there.
    #[cfg(test)]
    pub(super) after_scan: Option<Box<dyn FnMut() + Send>>,
}

pub(in crate::engine) type VectorCell = RefCell<VectorCache>;

/// An entry with no row under the current model, as it was read: the text
/// the guard compares against, and what embedding it gave.
#[derive(Clone)]
pub(super) struct Pending {
    pub(super) kind: Kind,
    pub(super) owner_id: String,
    pub(super) project: Option<Shared>,
    pub(super) task_id: Option<Shared>,
    /// A doc's `title`, or an annotation's `body`.
    pub(super) text_a: String,
    /// A doc's `search_body`; unused for an annotation.
    pub(super) text_b: String,
    /// `(chunk index, blob)` for every chunk with a known token. Empty means
    /// the entry is stored as one sentinel row.
    pub(super) vectors: Vec<(i64, [u8; BLOB_LEN])>,
}

impl Pending {
    fn entry(&self) -> Option<Entry> {
        let chunks: Vec<(i64, StoredVector)> = self
            .vectors
            .iter()
            .filter_map(|(ix, blob)| StoredVector::from_blob(blob).map(|s| (*ix, s)))
            .collect();
        (!chunks.is_empty()).then(|| Entry {
            kind: self.kind,
            owner_id: self.owner_id.clone(),
            project: self.project.clone(),
            task_id: self.task_id.clone(),
            chunks,
        })
    }
}

/// Whether the store has the index's tables. A read-only open runs no
/// migration, so a store an older binary wrote has none.
pub(super) fn indexed(conn: &Connection) -> rusqlite::Result<bool> {
    conn.query_row(
        "SELECT COUNT(*) = 3 FROM sqlite_master WHERE type = 'table' \
         AND name IN ('memory_vectors', 'memory_generation', 'memory_vector_models')",
        [],
        |r| r.get(0),
    )
}

pub(super) fn read_key(conn: &Connection, indexed: bool) -> rusqlite::Result<Key> {
    if indexed {
        conn.query_row("SELECT gen FROM memory_generation WHERE id = 1", [], |r| {
            r.get(0)
        })
        .map(Key::Generation)
    } else {
        conn.pragma_query_value(None, "data_version", |r| r.get(0))
            .map(Key::Unindexed)
    }
}

impl VectorCache {
    pub(super) fn reset(&mut self) {
        self.reset_copy();
        self.unpersisted.clear();
    }

    /// Forget the copy, keeping what was embedded and not yet stored.
    pub(super) fn reset_copy(&mut self) {
        self.key = None;
        self.complete = false;
        self.entries.clear();
    }

    /// Put `pending`'s vectors in the copy, replacing anything it held for
    /// the same owners.
    pub(super) fn absorb_pending(&mut self, pending: &[Pending]) {
        absorb_into(&mut self.entries, pending);
    }
}

/// Put `pending`'s vectors in `entries`, replacing any for the same owners.
pub(super) fn absorb_into(entries: &mut Vec<Entry>, pending: &[Pending]) {
    let owners: HashSet<(Kind, &str)> = pending
        .iter()
        .map(|p| (p.kind, p.owner_id.as_str()))
        .collect();
    entries.retain(|e| !owners.contains(&(e.kind, e.owner_id.as_str())));
    entries.extend(pending.iter().filter_map(Pending::entry));
}
