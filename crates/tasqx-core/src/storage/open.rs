//! Opening a store: read-write, read-only or in memory, and the pragmas each
//! connection gets.

use std::time::{Duration, Instant};

use rusqlite::{Connection, ErrorCode};

use super::upgrade::prepare;
use crate::error::ApiError;

/// Busy timeout for contended one-shot writers (DESIGN.md §2: ~3s).
pub(super) const BUSY_TIMEOUT_MS: u32 = 3000;
const BUSY_TIMEOUT: Duration = Duration::from_millis(BUSY_TIMEOUT_MS as u64);

/// Busy timeout for [`open_read_only`], two orders of magnitude below the
/// writer's. A reader on this path is inside somebody's keystroke and has a
/// wall-clock budget above it, so waiting out a contended write would spend the
/// whole budget on a lock and still produce nothing. Failing fast produces
/// nothing too, but instantly.
const READ_ONLY_BUSY_TIMEOUT_MS: u64 = 30;

/// Open (creating if needed) the store at `path`, apply pragmas, and migrate
/// it only when its `PRAGMA user_version` is below `SCHEMA_VERSION` (#12).
pub fn open(path: &str) -> Result<Connection, ApiError> {
    let conn = Connection::open(path)
        .map_err(|e| ApiError::internal(format!("cannot open store {path}: {e}")))?;
    prepare(&conn)?;
    Ok(conn)
}

/// Open an EXISTING store at `path` for reading only: no create, no migration,
/// no write lock, and a busy timeout measured in milliseconds rather than
/// seconds.
///
/// This is not a convenience twin of [`open`]; every difference from it is a
/// property some caller depends on, so none of them may be quietly restored:
///
///  * **No create.** [`open`] uses `Connection::open`, whose flags include
///    `SQLITE_OPEN_CREATE`, so it authors a database file for any path handed
///    to it. The caller this seam exists for is the shell-completion callback
///    (`tasqx-cli/src/complete.rs`), which runs on a Tab press. A keystroke that
///    did not run a command must not leave a database and a schema behind on a
///    machine that has never run tasqx, so an absent path is an `Err` here.
///  * **No migration.** `migrate` is DDL. Running it from a read path would
///    fail on the read-only connection anyway, but the deeper reason is that
///    upgrading a store's schema is a decision a command makes, never something
///    a completion lookup does on the user's behalf.
///
///    A code span and not a `[link]`, unlike [`open`] above, because `migrate`
///    is private: rustdoc resolves such a link only under
///    `--document-private-items` and 404s it for everyone who reads the
///    published page, so `-D rustdoc::private_intra_doc_links` rejects it. Naming
///    a private item in public prose is fine; linking to one is not. The repo
///    fixes this with the span rather than an `#[allow]` — see `ci.yml`'s rustdoc
///    step, which says so for the three earlier instances.
///  * **No `journal_mode = WAL`.** That pragma is a write to the database
///    header. Issuing it on a read-only connection fails, and "fixing" that by
///    dropping the read-only flag would undo the first two properties. WAL is
///    already persistent in the file the writer created, so a reader inherits
///    it without asking.
///  * **A short busy timeout.** [`open`]'s three seconds is right for a
///    one-shot writer that would otherwise report a spurious conflict. Here the
///    caller has its own wall-clock budget for the whole lookup and a long busy
///    wait inside a keystroke is precisely the stall this seam exists to avoid,
///    so contention degrades to "no candidates" almost immediately instead.
///
/// # What this does NOT promise: the `-shm`/`-wal` sidecars
///
/// **A read-only connection does create them.** This is the opposite of what
/// the obvious reading of `SQLITE_OPEN_READ_ONLY` suggests, and an earlier
/// version of this comment claimed the opposite. Measured, on a cleanly-closed
/// WAL store with no other connection open:
///
/// ```text
///   writer closed          ["tasks.db"]
///   opened read-only       ["tasks.db"]                  <- nothing yet
///   after one SELECT       ["tasks.db", "-shm", "-wal"]  <- both appear
///   reader dropped         ["tasks.db", "-shm", "-wal"]  <- both remain
/// ```
///
/// The flag governs the DATABASE FILE, not the WAL index. SQLite's shm layer
/// opens the `-shm` with `RDWR|CREATE` first and only falls back to a read-only
/// attempt if that fails, so a writable DIRECTORY is enough for both sidecars to
/// appear, whatever the connection flags say. They appear on first query rather
/// than at open, because that is when the WAL index is first needed.
///
/// They also stay. Deleting the pair on last-connection close is a write, and
/// this connection cannot perform one — so where an ordinary read-write reader
/// tidies up after itself, this one leaves them behind. An ordinary `tasqx list`
/// creates exactly the same two files during its run and then removes them
/// (measured: the directory holds only `tasks.db` after it exits).
///
/// So the honest promise is narrower than "nothing appears", and it is the one
/// the caller actually needs: **no database and no schema are created, and no
/// user data is written.** An absent path is still an `Err` with nothing left
/// behind, because the open fails before SQLite reaches the WAL layer at all.
/// What a completion callback can leave behind is two derived index files
/// belonging to a store that already existed, which the next writer reuses or
/// removes. It is not doing anything to the store that reading it normally does
/// not already do.
///
/// `immutable=1` would suppress the sidecars outright and is still rejected, but
/// on its own ground rather than on the false premise above: it *tells* SQLite
/// the file cannot change. Against a live writer that is a lie, and SQLite acts
/// on it — a concurrent write yields stale pages, garbage rows, or a spurious
/// "database disk image is malformed". Trading two harmless index files for
/// silently wrong query results, on a path whose entire job is to be harmless,
/// is not a trade worth making.
pub fn open_read_only(path: &str) -> Result<Connection, ApiError> {
    // Spelled out rather than `OpenFlags::default() - CREATE` because the flag
    // set is the whole security property of this function and subtraction from
    // a default hides what is actually being passed. `NO_MUTEX` and `URI` match
    // rusqlite's default so path handling is identical to [`open`]'s; `URI` is
    // safe to keep because SQLite refuses a `mode=` query parameter that is
    // LESS restrictive than the flags, so a crafted path cannot re-enable
    // writing or creation through it.
    let flags = rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY
        | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX
        | rusqlite::OpenFlags::SQLITE_OPEN_URI;
    let conn = Connection::open_with_flags(path, flags)
        .map_err(|e| ApiError::internal(format!("cannot open store {path}: {e}")))?;
    conn.busy_timeout(std::time::Duration::from_millis(READ_ONLY_BUSY_TIMEOUT_MS))?;
    Ok(conn)
}

/// Open an in-memory store (used by tests).
pub fn open_in_memory() -> Result<Connection, ApiError> {
    let conn = Connection::open_in_memory()?;
    prepare(&conn)?;
    Ok(conn)
}

pub(super) fn configure(conn: &Connection) -> Result<(), ApiError> {
    use_wal(conn)?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    conn.busy_timeout(BUSY_TIMEOUT)?;
    // D273: both are ceilings, not allocations, and both last only as long
    // as this connection, so a small store costs what it did before.
    conn.pragma_update(None, "cache_size", -PAGE_CACHE_KIB)?;
    conn.pragma_update(None, "mmap_size", MMAP_BYTES)?;
    Ok(())
}

/// WAL: concurrent readers never block; writers serialized by SQLite.
///
/// SQLite does not always wait to make a file a WAL one: beside a writer it
/// answers "locked" at once, whatever the busy timeout is. So of two processes
/// that opened a new store at one moment, one failed, and a daemon ended (task
/// #552). The wait is here instead, and SQLite's own is off for as long, so that
/// the two do not add up.
fn use_wal(conn: &Connection) -> Result<(), ApiError> {
    let began = Instant::now();
    conn.busy_timeout(Duration::ZERO)?;
    while let Err(e) = try_wal(conn) {
        let is_busy = e.sqlite_error_code() == Some(ErrorCode::DatabaseBusy);
        if !is_busy || began.elapsed() >= BUSY_TIMEOUT {
            return Err(e.into());
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    Ok(())
}

/// Read first: the mode persists in the file, and setting it again is a
/// statement that writes (#12).
fn try_wal(conn: &Connection) -> rusqlite::Result<()> {
    let mode: String = conn.pragma_query_value(None, "journal_mode", |r| r.get(0))?;
    if mode.eq_ignore_ascii_case("wal") {
        return Ok(());
    }
    conn.pragma_update(None, "journal_mode", "WAL")
}

/// Ceiling on this connection's page cache, in KiB (D273).
/// SQLite's default of 2,000 KiB holds a fraction of a store with stored
/// vectors, so one scan evicted the pages the next join needed.
/// Pages are allocated as they are read, so a store smaller than this
/// never reaches it.
const PAGE_CACHE_KIB: i64 = 64 * 1024;

/// Bytes of the database file read through a memory map instead of a
/// copy into the page cache (D273).
/// SQLite maps no more of the file than exists, and the bundled build's
/// limit (`SQLITE_MAX_MMAP_SIZE`, 2 GiB on Linux, macOS and Windows) is
/// above this, which `open_sets_the_page_cache_and_the_memory_map` checks.
const MMAP_BYTES: i64 = 256 * 1024 * 1024;
