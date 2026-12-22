//! D336: every store names itself with an id of its own, through
//! `core.capabilities`, so a client can tell two stores apart that share a
//! path, have none, or hold the same tasks.

mod common;

use std::path::{Path, PathBuf};
use std::sync::Barrier;
use std::time::{Duration, Instant};

use common::{add, call, engine, ok};
use rusqlite::Connection;
use serde_json::{json, Value};
use tasqx_core::Engine;

fn id_of(e: &Engine) -> Value {
    ok(e, "core.capabilities", json!({}))["store_id"].clone()
}

#[test]
fn an_in_memory_store_has_an_id_and_another_has_another() {
    let (one, two) = (engine(), engine());
    assert!(id_of(&one).is_string(), "{}", id_of(&one));
    assert_ne!(id_of(&one), id_of(&two));
}

#[test]
fn a_store_keeps_its_id_when_it_is_opened_again() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("tasks.db");
    let path = path.to_str().expect("utf-8 path");
    let first = id_of(&Engine::open(path).expect("open"));
    assert!(first.is_string());
    assert_eq!(id_of(&Engine::open(path).expect("open again")), first);
    assert_eq!(
        id_of(&Engine::open_read_only(path).expect("read only")),
        first
    );
}

#[test]
fn an_import_does_not_take_the_id_of_the_store_it_came_from() {
    let from = engine();
    add(&from, "shared");
    let export = call(&from, "store.export", json!({})).expect("export");
    let to = engine();
    let before = id_of(&to);
    call(
        &to,
        "store.import",
        json!({ "tasks": export["tasks"], "projects": export["projects"] }),
    )
    .expect("import");
    assert_eq!(id_of(&to), before);
    assert_ne!(id_of(&to), id_of(&from));
}

/// The id is a stable name for the store; it must not also say when the store
/// was made, so it is random through and through (UUID version 4).
#[test]
fn the_id_is_random_and_carries_no_time() {
    let id = id_of(&engine());
    let id = id.as_str().expect("an id");
    let parsed = uuid::Uuid::parse_str(id).expect("a uuid");
    assert_eq!(parsed.get_version_num(), 4, "{id}");
}

/// A store with one task and no id yet, as every store of 0.17.0 is, after
/// `sql` ran on it.
fn store_without_id(dir: &tempfile::TempDir, sql: &str) -> PathBuf {
    let path = dir.path().join("tasks.db");
    add(&open(&path), "kept");
    let conn = Connection::open(&path).expect("open raw");
    conn.execute_batch(&format!("DELETE FROM config WHERE key = 'store_id'; {sql}"))
        .expect("back to a store without an id");
    path
}

fn open(path: &Path) -> Engine {
    Engine::open(path.to_str().expect("utf-8 path")).expect("open")
}

fn assert_reads(e: &Engine) {
    assert_eq!(ok(e, "task.list", json!({}))["count"], 1);
}

/// A read never waits for a writer (D269), also not for the id (task #272).
#[test]
fn a_store_without_an_id_is_read_while_another_process_writes() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = store_without_id(&dir, "");
    let writer = Connection::open(&path).expect("open raw");
    writer.execute_batch("BEGIN IMMEDIATE").expect("hold");

    let started = Instant::now();
    let reader = open(&path);
    // The busy timeout is 3 seconds; an open that waits for it takes them all.
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "the open waited"
    );
    assert_reads(&reader);
    assert_eq!(id_of(&reader), Value::Null);

    writer.execute_batch("ROLLBACK").expect("let go");
    let id = id_of(&open(&path));
    assert!(id.is_string(), "the next open writes the id: {id}");
    assert_eq!(id_of(&reader), id);
}

/// The wait for a writer is put back after the id was skipped: a command that
/// writes still waits its turn.
#[test]
fn an_open_that_skipped_the_id_still_waits_to_write() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = store_without_id(&dir, "");
    let writer = Connection::open(&path).expect("open raw");
    writer.execute_batch("BEGIN IMMEDIATE").expect("hold");
    let engine = open(&path);
    let release = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        writer.execute_batch("ROLLBACK").expect("let go");
    });
    add(&engine, "written after the wait");
    release.join().expect("the writer ends");
}

#[test]
fn a_read_only_file_without_an_id_is_read_and_gets_its_id_once_writable() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = store_without_id(&dir, "");
    let writable = std::fs::metadata(&path).expect("metadata").permissions();
    let mut read_only = writable.clone();
    read_only.set_readonly(true);
    std::fs::set_permissions(&path, read_only).expect("make read-only");

    let reader = open(&path);
    assert_reads(&reader);
    assert_eq!(id_of(&reader), Value::Null);
    drop(reader);

    // On Unix SQLite gives the `-wal` and `-shm` it leaves behind the mode of
    // the store, so all of its files have to be writable again.
    for file in std::fs::read_dir(dir.path()).expect("list the store's files") {
        let file = file.expect("entry").path();
        std::fs::set_permissions(file, writable.clone()).expect("make writable again");
    }
    assert!(id_of(&open(&path)).is_string());
}

#[test]
fn processes_that_open_a_store_at_once_agree_on_one_id() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = store_without_id(&dir, "");
    let start = Barrier::new(8);
    let engines: Vec<Engine> = std::thread::scope(|s| {
        let openers: Vec<_> = (0..8)
            .map(|_| {
                s.spawn(|| {
                    start.wait();
                    open(&path)
                })
            })
            .collect();
        openers
            .into_iter()
            .map(|o| o.join().expect("opener"))
            .collect()
    });
    let id = id_of(&engines[0]);
    assert!(id.is_string(), "one of them wrote it: {id}");
    assert!(engines.iter().all(|e| id_of(e) == id));
}

/// Only busy and read-only are passed over. Any other refusal is a fault of
/// the store, and is said.
#[test]
fn another_failure_to_write_the_id_is_reported() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = store_without_id(
        &dir,
        "CREATE TRIGGER refuse BEFORE INSERT ON config WHEN NEW.key = 'store_id' \
         BEGIN SELECT RAISE(ABORT, 'refused by the test'); END;",
    );
    let Err(e) = Engine::open(path.to_str().expect("utf-8 path")) else {
        panic!("the open hid the failure");
    };
    assert!(e.message.contains("refused by the test"), "{}", e.message);
}
