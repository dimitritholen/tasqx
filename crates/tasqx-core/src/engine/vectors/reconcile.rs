//! Bringing the copy and the stored index up to date.

use std::collections::HashMap;

use rusqlite::ErrorCode;

use super::cache::{absorb_into, indexed, read_key, Entry, Pending};
use super::embedding::embed_missing;
use super::model_use::due_touch;
use super::persist::{persist, NotPersisted};
use super::rank::Kind;
use super::stored::{read_stored, Stored};
use crate::engine::Engine;

/// Which entries one call answers from.
pub(in crate::engine) enum Reconciled {
    /// The kept copy.
    Copy,
    /// Entries computed for this call alone, inside a caller's transaction.
    ThisCall(Vec<Entry>),
    /// None: the reconcile failed (see [`absorb`]).
    Failed,
}

/// Whether the index failed for a reason the design expects — the lock is
/// held, the file or the connection cannot be written — rather than a bug.
/// Expected ones are absorbed silently; an unexpected one is too, outside
/// this crate's tests, which it fails so that a broken statement cannot
/// hide behind "the index never fails a search".
fn absorb(e: &rusqlite::Error) {
    let expected = matches!(
        e.sqlite_error_code(),
        Some(
            ErrorCode::DatabaseBusy
                | ErrorCode::DatabaseLocked
                | ErrorCode::ReadOnly
                | ErrorCode::CannotOpen
                | ErrorCode::PermissionDenied
                | ErrorCode::SystemIoFailure
                | ErrorCode::DiskFull
        )
    );
    if cfg!(test) && !expected {
        panic!("the vector index hit an unexpected error: {e}");
    }
}

impl Engine {
    /// Bring the copy (and, when it can, the stored index) up to date, and
    /// say which entries this call answers from. Never fails: on an error
    /// the call answers with none, and outside a caller's transaction the
    /// copy is emptied too, so no later search answers from it; see
    /// [`absorb`].
    pub(in crate::engine) fn reconcile_vectors(&self) -> Reconciled {
        let in_transaction = !self.conn.is_autocommit();
        match self.try_reconcile() {
            Ok(r) => r,
            Err(e) => {
                absorb(&e);
                // A caller's transaction may fail for reasons of its own;
                // the warm copy was read committed, and stays.
                if !in_transaction {
                    self.vectors.borrow_mut().reset();
                }
                Reconciled::Failed
            }
        }
    }

    fn try_reconcile(&self) -> rusqlite::Result<Reconciled> {
        let conn = &self.conn;
        let mut cache = self.vectors.borrow_mut();
        if let Some(previous) = cache.lost_timeout.get() {
            if conn.busy_timeout(previous).is_ok() {
                cache.lost_timeout.set(None);
            }
        }
        let indexed = indexed(conn)?;
        if !conn.is_autocommit() {
            // Inside a caller's transaction. The copy answers when its key is
            // the generation visible here: every key it holds was read
            // committed, and a transaction that changed memory sees a
            // generation no committed read has reached yet, so an equal key
            // means this snapshot's memory is the copy's. Otherwise the
            // vectors are computed for this call and handed back, never kept
            // — the transaction may roll back, and another commit then reach
            // the same generation with other memory (ABA) — and the warm copy
            // is left as it was for the next search.
            let key = read_key(conn, indexed)?;
            if cache.key == Some(key) && cache.complete {
                return Ok(Reconciled::Copy);
            }
            let Stored {
                mut entries,
                missing,
            } = read_stored(conn, indexed)?;
            let mut reuse: HashMap<(Kind, String), Pending> = cache
                .unpersisted
                .iter()
                .map(|p| ((p.kind, p.owner_id.clone()), p.clone()))
                .collect();
            let (pending, _embedded) = embed_missing(conn, missing, &mut reuse)?;
            #[cfg(test)]
            {
                cache.embedded += _embedded;
            }
            absorb_into(&mut entries, &pending);
            return Ok(Reconciled::ThisCall(entries));
        }
        // Read-only, or a store without the index: vectors are kept in the
        // copy only, with no texts waiting for a write that cannot happen
        // and no last-used bookkeeping.
        let writable = indexed && !conn.is_readonly("main").unwrap_or(true);
        // The generation, the stored vectors and the missing entries are read
        // in ONE read transaction: a consistent snapshot, so they agree by
        // construction however many writers commit meanwhile. The copy is
        // keyed on the generation read inside it. A writer that commits after
        // the snapshot moves the generation, so the next search reloads.
        {
            let snapshot = rusqlite::Transaction::new_unchecked(
                conn,
                rusqlite::TransactionBehavior::Deferred,
            )?;
            let key = read_key(&snapshot, indexed)?;
            // What the reload found missing, which the scan below embeds.
            let mut missing = None;
            if cache.key != Some(key) {
                // What was embedded and not yet stored is kept: the scan
                // below reuses each one whose text is unchanged.
                cache.reset_copy();
                let stored = read_stored(&snapshot, indexed)?;
                cache.entries = stored.entries;
                missing = Some(stored.missing);
                #[cfg(test)]
                {
                    cache.loads += 1;
                }
                cache.key = Some(key);
            }
            if !cache.complete {
                let mut reuse: HashMap<(Kind, String), Pending> =
                    std::mem::take(&mut cache.unpersisted)
                        .into_iter()
                        .map(|p| ((p.kind, p.owner_id.clone()), p))
                        .collect();
                let missing = match missing {
                    Some(m) => m,
                    None => read_stored(&snapshot, indexed)?.missing,
                };
                let (pending, _embedded) = embed_missing(&snapshot, missing, &mut reuse)?;
                #[cfg(test)]
                {
                    cache.embedded += _embedded;
                    if let Some(hook) = cache.after_scan.as_mut() {
                        hook();
                    }
                }
                cache.absorb_pending(&pending);
                if writable {
                    cache.unpersisted = pending;
                }
                cache.complete = true;
            }
            snapshot.commit()?;
        }
        if !writable {
            return Ok(Reconciled::Copy);
        }
        let (touch, seen) = due_touch(conn, cache.touched)?;
        if seen.is_some() {
            cache.touched = seen;
        }
        if cache.unpersisted.is_empty() && touch.is_none() {
            return Ok(Reconciled::Copy);
        }
        // Written after the snapshot, each entry only while its row still
        // holds the text that was embedded. One the guard refuses changed
        // after the snapshot, which moved the generation: the next search
        // reloads and embeds its new text.
        match persist(conn, &cache.unpersisted, touch, &cache.lost_timeout) {
            Ok(_) => {
                cache.unpersisted.clear();
                if touch.is_some() {
                    cache.touched = touch;
                }
            }
            // Kept: the next search retries the write.
            Err(NotPersisted::Skipped) => {}
            Err(NotPersisted::Failed(e)) => absorb(&e),
        }
        Ok(Reconciled::Copy)
    }
}
