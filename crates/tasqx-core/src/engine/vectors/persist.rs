//! The guarded write that never waits for the write lock.

use std::cell::Cell;
use std::time::Duration;

use rusqlite::{params, Connection};

use super::cache::Pending;
use super::model_use::Touch;
use super::rank::Kind;
use crate::embed::MODEL_ID;
use crate::engine::Engine;

/// Why nothing was written.
#[derive(Debug)]
pub(super) enum NotPersisted {
    /// Read-only, unindexed, or inside a transaction someone else owns: not
    /// attempted.
    Skipped,
    /// Attempted and refused; see [`absorb`].
    Failed(rusqlite::Error),
}

/// Sets a connection's busy timeout to zero and puts the old one back when
/// dropped, whichever way the write in between ends. A restore that fails
/// is recorded in `lost`, never dropped silently.
struct NoWait<'c> {
    conn: &'c Connection,
    previous: Duration,
    lost: &'c Cell<Option<Duration>>,
}

impl<'c> NoWait<'c> {
    fn new(conn: &'c Connection, lost: &'c Cell<Option<Duration>>) -> rusqlite::Result<NoWait<'c>> {
        let ms: i64 = conn.pragma_query_value(None, "busy_timeout", |r| r.get(0))?;
        let previous = Duration::from_millis(ms.max(0).unsigned_abs());
        conn.busy_timeout(Duration::ZERO)?;
        Ok(NoWait {
            conn,
            previous,
            lost,
        })
    }
}

impl Drop for NoWait<'_> {
    fn drop(&mut self) {
        if self.conn.busy_timeout(self.previous).is_err() {
            self.lost.set(Some(self.previous));
        }
    }
}

/// Write `pending` in one transaction taken without waiting, each entry
/// only while its source row still holds the text that was embedded, and,
/// with `touch` (unix seconds), record that the current model searched this
/// store then. Returns the rows inserted; an entry that lost a race with an
/// edit inserts none. `lost` is where a busy timeout that could not be put
/// back is kept; while it holds one, nothing is written.
pub(super) fn persist(
    conn: &Connection,
    pending: &[Pending],
    touch: Option<Touch>,
    lost: &Cell<Option<Duration>>,
) -> Result<usize, NotPersisted> {
    match without_waiting(conn, lost, |conn| write_guarded(conn, pending, touch)) {
        Ok(Some(inserted)) => Ok(inserted),
        Ok(None) => Err(NotPersisted::Skipped),
        Err(e) => Err(NotPersisted::Failed(e)),
    }
}

/// Run `write` with the connection's busy timeout at zero, so a write lock
/// another connection holds refuses it at once instead of stalling the
/// caller. `None` when it was not attempted: a read-only connection, inside
/// a transaction someone else owns, or while `lost` holds a timeout not yet
/// put back.
fn without_waiting<T, E: From<rusqlite::Error>>(
    conn: &Connection,
    lost: &Cell<Option<Duration>>,
    write: impl FnOnce(&Connection) -> Result<T, E>,
) -> Result<Option<T>, E> {
    if !conn.is_autocommit() || conn.is_readonly("main").unwrap_or(true) || lost.get().is_some() {
        return Ok(None);
    }
    let _no_wait = NoWait::new(conn, lost)?;
    write(conn).map(Some)
}

fn write_guarded(
    conn: &Connection,
    pending: &[Pending],
    touch: Option<Touch>,
) -> rusqlite::Result<usize> {
    let tx = rusqlite::Transaction::new_unchecked(conn, rusqlite::TransactionBehavior::Immediate)?;
    let mut doc = tx.prepare(
        "INSERT OR IGNORE INTO memory_vectors (kind, owner_id, model, chunk, vec) \
         SELECT 'doc', ?1, ?2, ?3, ?4 WHERE EXISTS (SELECT 1 FROM docs \
         WHERE id = ?1 AND title IS ?5 AND search_body IS ?6)",
    )?;
    let mut annotation = tx.prepare(
        "INSERT OR IGNORE INTO memory_vectors (kind, owner_id, model, chunk, vec) \
         SELECT 'annotation', ?1, ?2, ?3, ?4 WHERE EXISTS (SELECT 1 FROM annotations \
         WHERE id = ?1 AND body = ?5 AND removed IS NULL)",
    )?;
    let mut inserted = 0;
    for p in pending {
        let sentinel = [(-1i64, None)];
        let rows: Vec<(i64, Option<&[u8]>)> = if p.vectors.is_empty() {
            sentinel.to_vec()
        } else {
            p.vectors
                .iter()
                .map(|(ix, blob)| (*ix, Some(&blob[..])))
                .collect()
        };
        for (ix, blob) in rows {
            inserted += match p.kind {
                Kind::Doc => {
                    doc.execute(params![p.owner_id, MODEL_ID, ix, blob, p.text_a, p.text_b])?
                }
                Kind::Annotation => {
                    annotation.execute(params![p.owner_id, MODEL_ID, ix, blob, p.text_a])?
                }
            };
        }
    }
    drop((doc, annotation));
    if let Some(t) = touch {
        tx.execute(
            "INSERT INTO memory_vector_models (model, last_used, last_used_generation) \
             VALUES (?1, ?2, ?3) ON CONFLICT (model) DO UPDATE SET \
             last_used = excluded.last_used, last_used_generation = excluded.last_used_generation",
            params![MODEL_ID, t.at, t.generation],
        )?;
    }
    tx.commit()?;
    Ok(inserted)
}

impl Engine {
    /// A best-effort write that never waits for the write lock (task #18):
    /// [`without_waiting`] on this connection, sharing the index's record of
    /// a busy timeout [`NoWait`] could not put back, which it first tries to
    /// put back itself.
    pub(in crate::engine) fn write_without_waiting<T, E: From<rusqlite::Error>>(
        &self,
        write: impl FnOnce(&Connection) -> Result<T, E>,
    ) -> Result<Option<T>, E> {
        let Ok(cache) = self.vectors.try_borrow() else {
            return Ok(None);
        };
        if let Some(previous) = cache.lost_timeout.get() {
            if self.conn.busy_timeout(previous).is_ok() {
                cache.lost_timeout.set(None);
            }
        }
        without_waiting(&self.conn, &cache.lost_timeout, write)
    }
}
