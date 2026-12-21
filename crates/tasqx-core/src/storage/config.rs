//! The `config` table: string settings, and the repair of a stale default project.

use rusqlite::{params, Connection, OptionalExtension, Transaction};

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
