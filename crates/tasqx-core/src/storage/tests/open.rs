//! Opening an up-to-date store writes nothing and waits for nobody.

use super::*;
use crate::storage::open::BUSY_TIMEOUT_MS;

/// #12: opening a store already at [`SCHEMA_VERSION`] runs no statement
/// that writes. Each traced statement is re-prepared on a second
/// connection and asked `sqlite3_stmt_readonly`, which is true only for a
/// statement that cannot change the database file. `BEGIN` reads as
/// read-only there, so an IMMEDIATE or EXCLUSIVE one is refused by name:
/// it takes the write lock without writing anything.
#[test]
fn opening_an_up_to_date_store_runs_no_write_statement() {
    let path = stamped_store_with("trace", EMPTY_FRONTMATTER_DOC);
    assert_eq!(crate::frontmatter::flatten("---\n---\n"), "");

    let (statements, changes) = traced_prepare(&path);

    assert!(!statements.is_empty(), "the trace hook saw nothing");
    let probe = Connection::open(&path).unwrap();
    let writes: Vec<&String> = statements
        .iter()
        .filter(|sql| {
            let upper = sql.trim_start().to_ascii_uppercase();
            // A per-connection setting, not a change to the file; and
            // the journal-mode GETTER, which `sqlite3_stmt_readonly`
            // calls a write only because the same pragma has a setter.
            // The lock test below is what proves neither needs the
            // write lock.
            if upper.starts_with("PRAGMA FOREIGN_KEYS") || upper == "PRAGMA JOURNAL_MODE" {
                return false;
            }
            upper.starts_with("BEGIN IMMEDIATE")
                || upper.starts_with("BEGIN EXCLUSIVE")
                || !probe.prepare(sql).map(|s| s.readonly()).unwrap_or(false)
        })
        .collect();
    assert!(writes.is_empty(), "open wrote: {writes:#?}");
    assert_eq!(changes, 0, "open changed rows");
    let _ = std::fs::remove_file(&path);
}

/// #15: every read-write connection carries the page cache and the
/// memory map, on a fresh store (full migrate) and on a stamped one
/// (drift repairs only), since both are per-connection settings.
/// Reading the map size back is what proves the platform honours it:
/// a build whose `SQLITE_MAX_MMAP_SIZE` is 0 answers 0 here.
#[test]
fn open_sets_the_page_cache_and_the_memory_map() {
    let path = scratch_path("pragmas");
    for pass in ["fresh", "stamped"] {
        let conn = open(&path).unwrap();
        let cache: i64 = conn
            .pragma_query_value(None, "cache_size", |r| r.get(0))
            .unwrap();
        let mmap: i64 = conn
            .pragma_query_value(None, "mmap_size", |r| r.get(0))
            .unwrap();
        assert_eq!(cache, -65_536, "{pass}: cache_size");
        assert_eq!(mmap, 256 * 1024 * 1024, "{pass}: mmap_size");
    }
    let mem = open_in_memory().unwrap();
    let cache: i64 = mem
        .pragma_query_value(None, "cache_size", |r| r.get(0))
        .unwrap();
    assert_eq!(cache, -65_536, "in-memory: cache_size");
    let _ = std::fs::remove_file(&path);
}

/// #12: the property the trace stands for. While another connection
/// holds the write lock, opening an up-to-date store neither waits out
/// the busy timeout nor fails: under WAL a reader never needs that lock.
#[test]
fn opening_an_up_to_date_store_does_not_wait_for_a_writer() {
    let path = stamped_store_with("locked", EMPTY_FRONTMATTER_DOC);
    let writer = Connection::open(&path).unwrap();
    writer.execute_batch("BEGIN IMMEDIATE").unwrap();

    let started = std::time::Instant::now();
    let reader = open(&path);
    let waited = started.elapsed();

    assert!(reader.is_ok(), "{:?}", reader.err());
    assert!(
        waited < std::time::Duration::from_millis(BUSY_TIMEOUT_MS as u64 / 3),
        "open waited {waited:?} on the writer"
    );
    let n: i64 = reader
        .unwrap()
        .query_row("SELECT COUNT(*) FROM tasks", [], |r| r.get(0))
        .unwrap();
    assert_eq!(n, 0);
    writer.execute_batch("ROLLBACK").unwrap();
    let _ = std::fs::remove_file(&path);
}

/// #130: an open that finds the store unstamped and then waits behind
/// another connection's migration re-reads the stamp under the write
/// lock, finds it, and commits nothing. Before, each such opener ran the
/// whole migration after the first had finished it, taking the write
/// lock once per step and committing its own stamp, so eight openers of
/// one old store queued behind each other's synced commits until one
/// step waited past the busy timeout on a slow disk.
///
/// No sleep decides the order: the opener's profile hook reports when its
/// first `user_version` read has finished, which was certainly before the
/// migrator commits, so it read 0. The baseline `data_version` is taken
/// inside the migrator's transaction, before any write the opener could
/// make, and a connection's own commit never moves its `data_version`.
#[test]
fn an_open_that_waited_for_another_migration_writes_nothing() {
    let path = stamped_store_with("waited", "");
    let migrator = Connection::open(&path).unwrap();
    migrator.pragma_update(None, "user_version", 0).unwrap();
    migrator.execute_batch("BEGIN IMMEDIATE").unwrap();
    let before: i64 = migrator
        .pragma_query_value(None, "data_version", |r| r.get(0))
        .unwrap();

    let (read_stamp, stamp_read) = std::sync::mpsc::channel();
    let opener = {
        let path = path.clone();
        std::thread::spawn(move || {
            let mut conn = Connection::open(&path).unwrap();
            tell_when_run(&mut conn, "user_version", read_stamp);
            prepare(&conn)
        })
    };
    stamp_read
        .recv_timeout(std::time::Duration::from_secs(30))
        .expect("the opener read the stamp");
    migrator
        .pragma_update(None, "user_version", SCHEMA_VERSION)
        .unwrap();
    migrator.execute_batch("COMMIT").unwrap();

    opener.join().unwrap().expect("the waiting open succeeds");

    let after: i64 = migrator
        .pragma_query_value(None, "data_version", |r| r.get(0))
        .unwrap();
    assert_eq!(before, after, "the waiting open committed a write");
    drop(migrator);
    let _ = std::fs::remove_file(&path);
}

/// Send once when `conn` has run its first statement with `words` in it.
fn tell_when_run(conn: &mut Connection, words: &'static str, tell: std::sync::mpsc::Sender<()>) {
    let once = std::sync::Mutex::new(Some(tell));
    conn.trace_v2(
        rusqlite::trace::TraceEventCodes::SQLITE_TRACE_PROFILE,
        Some(move |e: rusqlite::trace::TraceEvent<'_>| {
            let rusqlite::trace::TraceEvent::Profile(stmt, _) = e else {
                return;
            };
            if stmt.sql().to_ascii_lowercase().contains(words) {
                if let Some(tell) = once.lock().unwrap().take() {
                    let _ = tell.send(());
                }
            }
        }),
    )
    .unwrap();
}

/// Task #552: two processes that open a new store at one moment both make it a
/// WAL one, and SQLite refuses the second at once, whatever its busy timeout is.
/// A daemon that lost this ended before it had served anybody. The other one lets
/// go only once this one has tried.
#[test]
fn an_open_of_a_new_store_waits_for_another_that_writes() {
    let dir = tasqx_scratch::dir("new-held");
    let path = dir.join("tasks.db");
    let holder = Connection::open(&path).unwrap();
    holder.execute_batch("BEGIN IMMEDIATE").unwrap();
    let (tell, tried) = std::sync::mpsc::channel();
    let opener = std::thread::spawn(move || {
        let mut conn = Connection::open(&path).unwrap();
        tell_when_run(&mut conn, "wal", tell);
        prepare(&conn)
    });
    tried
        .recv_timeout(std::time::Duration::from_secs(30))
        .expect("the opener tried");
    holder.execute_batch("COMMIT").unwrap();
    opener.join().unwrap().expect("the open waits");
}

/// The wait has an end, and what is said then is true. With a reader in the way
/// SQLite does wait by itself, for the 5 seconds that rusqlite gives each new
/// connection: that is not to come on top.
#[test]
fn an_open_of_a_new_store_gives_up_at_the_busy_timeout() {
    for holds in ["BEGIN IMMEDIATE", "BEGIN; SELECT * FROM sqlite_master"] {
        let dir = tasqx_scratch::dir("new-kept");
        let path = dir.join("tasks.db");
        let holder = Connection::open(&path).unwrap();
        holder.execute_batch(holds).unwrap();
        let began = std::time::Instant::now();
        let refused = open(path.to_str().unwrap()).unwrap_err();
        let took = began.elapsed();
        assert_eq!(refused.code, crate::error::ErrorCode::Conflict);
        let least = std::time::Duration::from_millis(BUSY_TIMEOUT_MS.into());
        assert!(took >= least, "{holds}: {took:?}");
        assert!(
            took < std::time::Duration::from_secs(5),
            "{holds}: {took:?}"
        );
    }
}
