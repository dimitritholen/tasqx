//! What an open does to the file: the full migration below the current schema
//! version, only the drift repairs at it.

use rusqlite::{Connection, Transaction};

use super::config::{ensure_store_id, repair_stale_default_project};
use super::migrations::migrate;
use super::open::configure;
use super::search_body::{backfill_search_body, docs_needing_search_body};
use super::stale_models::{stale_models, sweep_stale_models};
use super::tags::normalize_stored_tags;
use crate::error::ApiError;

/// The schema generation `migrate` brings a store to, stamped into
/// `PRAGMA user_version` once it has (#12).
///
/// A store at this version or above skips `migrate` on open: the DDL batch,
/// the column probes and the index checks all ran when it was stamped, and
/// running them again took the write lock, so every read waited out any
/// writer's transaction and then failed. Bump it with ANY change to what
/// `migrate` does, a data-only step included; the schema-fingerprint test
/// catches the schema changes that forget to.
///
/// Every file written before the stamp existed reads 0.
pub(super) const SCHEMA_VERSION: i64 = 2;

/// Pragmas, then the schema: in full below [`SCHEMA_VERSION`], otherwise
/// only the drift repairs, each of which reads before it writes.
///
/// The full migration runs in one `BEGIN IMMEDIATE`, and the stamp is read
/// again once the lock is held (D308). Openers that all found the store
/// unstamped then wait for the lock once, and every one after the first
/// finds the stamp and writes nothing. Before, each of them ran every step
/// and took the lock again for each one, with its own busy timeout, so
/// eight openers of one old store could leave one statement waiting past it.
pub(super) fn prepare(conn: &Connection) -> Result<(), ApiError> {
    configure(conn)?;
    if schema_version(conn)? >= SCHEMA_VERSION {
        return repair_drift(conn);
    }
    let tx = Transaction::new_unchecked(conn, rusqlite::TransactionBehavior::Immediate)?;
    if schema_version(&tx)? >= SCHEMA_VERSION {
        tx.commit()?;
        return repair_drift(conn);
    }
    migrate(&tx)?;
    tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
    tx.commit()?;
    ensure_store_id(conn)
}

fn schema_version(conn: &Connection) -> Result<i64, ApiError> {
    Ok(conn.pragma_query_value(None, "user_version", |r| r.get(0))?)
}

/// The repairs a stamped store can still need, because a binary from before
/// the stamp keeps writing to it without knowing the rules newer code
/// enforces: a doc inserted with no `search_body`, a tag in its old spelling,
/// a default naming an archived project. The stale-model sweep is here
/// because it depends on the clock and the memory generation, not the
/// schema. Each one reads first and takes the write lock only when it has
/// something to change, so a healthy store opens without writing (#12).
fn repair_drift(conn: &Connection) -> Result<(), ApiError> {
    repair_stale_default_project(conn)?;
    ensure_store_id(conn)?;
    if docs_needing_search_body(conn)? {
        let tx = Transaction::new_unchecked(conn, rusqlite::TransactionBehavior::Immediate)?;
        backfill_search_body(&tx)?;
        tx.commit()?;
    }
    normalize_stored_tags(conn)?;
    let now = crate::clock::now().as_second();
    if !stale_models(conn, now)?.is_empty() {
        let tx = Transaction::new_unchecked(conn, rusqlite::TransactionBehavior::Immediate)?;
        sweep_stale_models(&tx, now)?;
        tx.commit()?;
    }
    Ok(())
}
