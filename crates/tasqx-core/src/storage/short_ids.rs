//! The counters in `meta` that hand out short ids.

use rusqlite::{params, Transaction};

use crate::error::ApiError;

/// Hand out `meta.<key>`'s current value and advance it by one. Checked, not
/// `cur + 1`: an import can legally carry a short_id up to `i64::MAX - 1`
/// (engine::store_import), which leaves the counter one mint from the end.
/// Wrapping there would hand the *next* row `i64::MIN` and then re-mint every
/// id from there — the D4 violation this counter exists to prevent — so
/// exhaustion has to be an error, not a silent restart.
fn alloc_counter(
    tx: &Transaction,
    key: &str,
    exhausted: impl FnOnce(i64) -> String,
) -> Result<i64, ApiError> {
    let cur: i64 = tx.query_row("SELECT value FROM meta WHERE key = ?1", params![key], |r| {
        r.get(0)
    })?;
    let next = cur
        .checked_add(1)
        .ok_or_else(|| ApiError::conflict(exhausted(cur)))?;
    tx.execute(
        "UPDATE meta SET value = ?1 WHERE key = ?2",
        params![next, key],
    )?;
    Ok(cur)
}

/// Allocate the next monotonic `short_id` inside `tx`. Never recycles: the
/// counter only advances, even if a task is later removed (§12-D4).
pub fn alloc_short_id(tx: &Transaction) -> Result<i64, ApiError> {
    alloc_counter(tx, "next_short_id", |cur| {
        format!("the short_id space is exhausted at {cur}; export, then import into a fresh store")
    })
}

/// D241: allocate the next note `short_id` from its own counter, never the
/// tasks' — the same never-recycle rule as [`alloc_short_id`].
pub(crate) fn alloc_note_short_id(tx: &Transaction) -> Result<i64, ApiError> {
    alloc_counter(tx, "next_note_short_id", |cur| {
        format!("the note short_id space is exhausted at {cur}")
    })
}

/// D241: raise the note counter to at least `n`, as `store.import` brings
/// notes in with their own numbers. Never lowers it.
pub(crate) fn bump_note_short_id_floor(tx: &Transaction, n: i64) -> Result<(), ApiError> {
    tx.execute(
        "UPDATE meta SET value = ?1 WHERE key = 'next_note_short_id' AND value < ?1",
        params![n],
    )?;
    Ok(())
}

/// Ensure the monotonic `short_id` counter is at least `n` (used by
/// `store.import`, which carries its own short_ids in and must never later
/// re-mint one). Never lowers the counter.
pub(crate) fn bump_short_id_floor(tx: &Transaction, n: i64) -> Result<(), ApiError> {
    tx.execute(
        "UPDATE meta SET value = ?1 WHERE key = 'next_short_id' AND value < ?1",
        params![n],
    )?;
    Ok(())
}
