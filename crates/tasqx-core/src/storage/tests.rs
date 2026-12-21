//! The storage tests, one file per topic. This one holds the helpers more than
//! one topic uses.
//!
//! Each module says `#[cfg(test)]` again, because the guard that reads these
//! sources takes a file for test code only where its parent says so.

use rusqlite::{params, Connection, Transaction};

use super::migrations::migrate;
use super::open::configure;
use super::upgrade::{prepare, SCHEMA_VERSION};
use super::*;
use crate::error::ApiError;

#[cfg(test)]
mod drift;
#[cfg(test)]
mod events;
#[cfg(test)]
mod legacy_tables;
#[cfg(test)]
mod memory_index;
#[cfg(test)]
mod open;
#[cfg(test)]
mod schema_version;
#[cfg(test)]
mod tags;
#[cfg(test)]
mod vectors;

fn fk_count(conn: &Connection) -> usize {
    conn.prepare("PRAGMA foreign_key_list(dependencies)")
        .unwrap()
        .query_map([], |_| Ok(()))
        .unwrap()
        .count()
}

fn fresh() -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    configure(&conn).unwrap();
    migrate_in_tx(&conn).unwrap();
    conn
}

fn scratch_path(tag: &str) -> String {
    std::env::temp_dir()
        .join(format!(
            "tasqx-open-{tag}-{}-{}.db",
            std::process::id(),
            crate::clock::uuid_v7()
        ))
        .to_string_lossy()
        .into_owned()
}

/// A migration step under the `BEGIN IMMEDIATE` [`prepare`] gives it.
fn in_tx(
    conn: &Connection,
    step: fn(&Transaction) -> Result<(), ApiError>,
) -> Result<(), ApiError> {
    let tx = Transaction::new_unchecked(conn, rusqlite::TransactionBehavior::Immediate)?;
    step(&tx)?;
    tx.commit()?;
    Ok(())
}

fn migrate_in_tx(conn: &Connection) -> Result<(), ApiError> {
    in_tx(conn, migrate)
}

fn user_version(conn: &Connection) -> i64 {
    conn.pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap()
}

/// Every statement `prepare` runs on `path`, as SQLite's trace hook saw it.
fn traced_prepare(path: &str) -> (Vec<String>, u64) {
    use std::sync::{Arc, Mutex};
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&seen);
    let mut conn = Connection::open(path).unwrap();
    conn.trace_v2(
        rusqlite::trace::TraceEventCodes::SQLITE_TRACE_STMT,
        Some(move |e: rusqlite::trace::TraceEvent<'_>| {
            if let rusqlite::trace::TraceEvent::Stmt(_, sql) = e {
                sink.lock().unwrap().push(sql.to_string());
            }
        }),
    )
    .unwrap();
    prepare(&conn).unwrap();
    let changes = conn.total_changes();
    let seen = seen.lock().unwrap().clone();
    (seen, changes)
}

/// #91: a valid doc whose body is only an empty frontmatter fence. Its
/// derived `search_body` is `''`, the same value the backfill looks for,
/// so a healthy stamped store holding one must still open without the
/// write lock.
const EMPTY_FRONTMATTER_DOC: &str = "INSERT INTO docs (id, title, body, created, modified) \
     VALUES ('fenced', 't', '---\n---\n', 't', 't');";

/// An up-to-date store, then the drift an older binary that never
/// heard of the stamp can still write into it.
fn stamped_store_with(tag: &str, drift: &str) -> String {
    let path = scratch_path(tag);
    drop(open(&path).unwrap());
    let conn = Connection::open(&path).unwrap();
    conn.execute_batch(drift).unwrap();
    assert_eq!(user_version(&conn), SCHEMA_VERSION);
    path
}
