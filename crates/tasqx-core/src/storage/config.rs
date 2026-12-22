//! The `config` table: string settings, and the repair of a stale default project.

use std::time::Duration;

use rusqlite::{params, Connection, ErrorCode, OptionalExtension, Transaction};

use crate::error::ApiError;

/// D23: drop a `default_project` key that names a project the store cannot show
/// — one that is archived or gone entirely.
///
/// Every *new* write already upholds "the default names a live project"
/// (`project.create`/`project.use` validate it, `project.archive` clears it per
/// D22), but a store written by older code could hold a default pointing at an
/// archived project: the old `create` let the newest project steal the key and
/// the old `archive` did not clear it. The invariant is therefore not enforced
/// by the writers alone — the file has to be repaired on the way in, once, or
/// the store keeps routing bare adds into a project no read surface lists while
/// `tasqx projects` shows no default at all.
///
/// Deliberately silent (no event row): this is a schema/consistency migration
/// like the `remind` ALTER in `migrate`, not a user mutation. It runs on every
/// open, and on a healthy store it only reads: a `DELETE` that matches no row
/// still takes the write lock (#12).
pub(super) fn repair_stale_default_project(conn: &Connection) -> Result<(), ApiError> {
    let stale: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM config WHERE key = 'default_project' \
         AND value NOT IN (SELECT name FROM projects WHERE archived = 0))",
        [],
        |r| r.get(0),
    )?;
    if !stale {
        return Ok(());
    }
    conn.execute(
        "DELETE FROM config WHERE key = 'default_project' \
         AND value NOT IN (SELECT name FROM projects WHERE archived = 0)",
        [],
    )?;
    Ok(())
}

/// The key of the store's own identity (D336): a random id written into the
/// store the first time it is opened for writing. An export does not carry
/// it, so a store imported from another is a store of its own; a copy of the
/// file does, so a client tells stores apart by the id and the path together.
/// A version 4 uuid, random through and through: unlike the v7 ids of
/// everything else it does not say when the store was first opened.
pub(crate) const STORE_ID_KEY: &str = "store_id";

/// Give the store its identity if it has none yet. It reads first, so a store
/// that has one opens without writing (#12). Two openers that race both try;
/// the first id stays.
///
/// Most opens only read, and a read neither waits for a writer nor needs a
/// writable file (D269). So a store that is busy or read-only is left without
/// an id, at once, and the next open that can write gives it one.
pub(super) fn ensure_store_id(conn: &Connection) -> Result<(), ApiError> {
    if get_config(conn, STORE_ID_KEY)?.is_some() {
        return Ok(());
    }
    let wait: i64 = conn.pragma_query_value(None, "busy_timeout", |r| r.get(0))?;
    conn.busy_timeout(Duration::ZERO)?;
    let written = conn.execute(
        "INSERT OR IGNORE INTO config (key, value) VALUES (?1, ?2)",
        params![STORE_ID_KEY, uuid::Uuid::new_v4().to_string()],
    );
    conn.busy_timeout(Duration::from_millis(wait.max(0).unsigned_abs()))?;
    match written {
        Err(e) if !busy_or_read_only(&e) => Err(e.into()),
        _ => Ok(()),
    }
}

fn busy_or_read_only(e: &rusqlite::Error) -> bool {
    matches!(
        e.sqlite_error_code(),
        Some(ErrorCode::DatabaseBusy | ErrorCode::ReadOnly)
    )
}

/// Read a string setting from the `config` table (None if unset).
///
/// Only an absent row is absence. A damaged schema, I/O failure, or unexpected
/// value is a store error and must stop the caller rather than silently steering
/// a write as though the setting had never existed.
pub(crate) fn get_config(conn: &Connection, key: &str) -> Result<Option<String>, ApiError> {
    Ok(conn
        .query_row(
            "SELECT value FROM config WHERE key = ?1",
            params![key],
            |r| r.get::<_, String>(0),
        )
        .optional()?)
}

/// Upsert a string setting inside `tx`.
pub(crate) fn set_config(tx: &Transaction, key: &str, value: &str) -> Result<(), ApiError> {
    tx.execute(
        "INSERT INTO config (key, value) VALUES (?1, ?2) \
         ON CONFLICT(key) DO UPDATE SET value = ?2",
        params![key, value],
    )?;
    Ok(())
}

/// Delete a setting inside `tx`, reporting whether a row was actually removed.
/// Used by `project.archive` to un-point a default aimed at the project it is
/// retiring (D22) — the caller reports that to the user rather than leaving the
/// store with a default the project list no longer shows.
pub fn clear_config(tx: &Transaction, key: &str) -> Result<bool, ApiError> {
    let n = tx.execute("DELETE FROM config WHERE key = ?1", params![key])?;
    Ok(n > 0)
}
