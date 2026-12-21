//! Which embedding models no longer search a store, and removing their vectors.

use rusqlite::{params, Connection, Transaction};

use crate::error::ApiError;

/// Every model other than this build's that both clocks call stale (#838).
///
/// Stale needs BOTH clocks to agree: the wall clock — last used a week ago,
/// or impossibly more than a day from now — AND memory's own clock, a
/// thousand changes since the model last searched. Either alone is wrong
/// under a skewed clock: a host running ahead would sweep a model in daily
/// use, one running behind would never sweep a retired one.
///
/// It reads the model table, a handful of rows: `memory_vectors` has no index
/// on `model`, and this runs on every open.
pub(super) fn stale_models(conn: &Connection, now: i64) -> Result<Vec<String>, ApiError> {
    let generation: i64 =
        conn.query_row("SELECT gen FROM memory_generation WHERE id = 1", [], |r| {
            r.get(0)
        })?;
    Ok(conn
        .prepare(
            "SELECT model FROM memory_vector_models WHERE model <> ?1 \
             AND ?2 - last_used_generation >= ?3 \
             AND (last_used <= ?4 OR last_used > ?5)",
        )?
        .query_map(
            params![
                crate::embed::MODEL_ID,
                generation,
                STALE_MODEL_GENERATIONS,
                now - STALE_MODEL_SECS,
                now + SKEW_SECS
            ],
            |r| r.get(0),
        )?
        .collect::<Result<_, _>>()?)
}

/// Delete every [`stale_models`] model's vectors and record, bumping the
/// generation when it deleted any. Re-reads the list itself, so a caller
/// that checked before taking the lock acts on what holds under it.
pub(super) fn sweep_stale_models(tx: &Transaction, now: i64) -> Result<(), ApiError> {
    let stale = stale_models(tx, now)?;
    for model in &stale {
        tx.execute(
            "DELETE FROM memory_vectors WHERE model = ?1",
            params![model],
        )?;
        tx.execute(
            "DELETE FROM memory_vector_models WHERE model = ?1",
            params![model],
        )?;
    }
    if !stale.is_empty() {
        tx.execute(
            "UPDATE memory_generation SET gen = gen + 1 WHERE id = 1",
            [],
        )?;
    }
    Ok(())
}

/// How long a model may go without searching a store before
/// [`sweep_stale_models`] deletes its vectors there: seven days.
pub(crate) const STALE_MODEL_SECS: i64 = 7 * 24 * 3600;

/// How many memory changes a model must have missed, as well as the week,
/// before it is swept (#838).
pub(crate) const STALE_MODEL_GENERATIONS: i64 = 1000;

/// How far ahead of this clock a `last_used` may be before it reads as a
/// clock that was wrong rather than one that is (#838).
const SKEW_SECS: i64 = 24 * 3600;
