//! The stamp in `user_version`: which stores migrate, and what bumps it.

use super::*;

/// D308: a migration that fails at its last step leaves the file exactly
/// as it was — the stamp still 0, the schema untouched, the legacy
/// `dependencies` table not yet rebuilt — and the next open, with the
/// fault gone, finishes it. The fault is a trigger that refuses the seed
/// row `migrate_vectors` inserts into `memory_generation`, long after the
/// rebuild and the DDL batch have run. Before, each step committed on its
/// own, so the same fault left a half-migrated store behind.
#[test]
fn a_migration_that_fails_late_rolls_back_the_stamp_and_the_schema() {
    let path = scratch_path("rollback");
    let schema = |conn: &Connection| -> Vec<(String, String, Option<String>)> {
        conn.prepare("SELECT type, name, sql FROM sqlite_master ORDER BY type, name")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    };
    let legacy = Connection::open(&path).unwrap();
    legacy
        .execute_batch(
            "CREATE TABLE tasks (id TEXT PRIMARY KEY, short_id INTEGER NOT NULL UNIQUE, \
               title TEXT NOT NULL, status TEXT NOT NULL, priority TEXT, project TEXT, \
               due TEXT, scheduled TEXT, wait TEXT, estimate TEXT, recurrence TEXT, \
               urgency REAL NOT NULL DEFAULT 0, active_since TEXT, \
               tracked_seconds INTEGER NOT NULL DEFAULT 0, rev INTEGER NOT NULL DEFAULT 0, \
               created TEXT NOT NULL, modified TEXT NOT NULL, completed TEXT);
                 CREATE TABLE dependencies (
                    task_id TEXT NOT NULL, depends_on_id TEXT NOT NULL,
                    PRIMARY KEY (task_id, depends_on_id));
                 INSERT INTO tasks (id, short_id, title, status, created, modified)
                    VALUES ('a',1,'blocker','pending','t','t'), ('b',2,'dependent','pending','t','t');
                 INSERT INTO dependencies VALUES ('b','a'), ('b','gone');
                 CREATE TABLE memory_generation (
                    id INTEGER PRIMARY KEY CHECK (id = 1), gen INTEGER NOT NULL);
                 CREATE TRIGGER late_fault BEFORE INSERT ON memory_generation BEGIN
                    SELECT RAISE(ABORT, 'injected late fault');
                 END;",
        )
        .unwrap();
    let schema_before = schema(&legacy);
    drop(legacy);

    let err = open(&path).map(drop).unwrap_err();

    assert!(err.message.contains("injected late fault"), "{err:?}");
    let conn = Connection::open(&path).unwrap();
    assert_eq!(user_version(&conn), 0, "the stamp is untouched");
    assert_eq!(schema(&conn), schema_before, "the schema is untouched");
    assert_eq!(fk_count(&conn), 0, "the rebuild rolled back with the rest");
    let edges: i64 = conn
        .query_row("SELECT COUNT(*) FROM dependencies", [], |r| r.get(0))
        .unwrap();
    assert_eq!(edges, 2, "the dangling edge is still there to drop");

    conn.execute_batch("DROP TRIGGER late_fault").unwrap();
    drop(conn);
    drop(open(&path).expect("with the fault gone the next open migrates"));
    let conn = Connection::open(&path).unwrap();
    assert_eq!(user_version(&conn), SCHEMA_VERSION);
    assert_eq!(fk_count(&conn), 2);
    drop(conn);
    let _ = std::fs::remove_file(&path);
}

/// The pre-D12 file the oldest migration test starts from: the tables a
/// first release wrote, with none of the later columns, tables or
/// triggers.
const OLDEST_SHAPE: &str = "CREATE TABLE tasks (id TEXT PRIMARY KEY, \
    short_id INTEGER NOT NULL UNIQUE, title TEXT NOT NULL, status TEXT NOT NULL, \
    priority TEXT, project TEXT, due TEXT, scheduled TEXT, wait TEXT, estimate TEXT, \
    recurrence TEXT, urgency REAL NOT NULL DEFAULT 0, active_since TEXT, \
    tracked_seconds INTEGER NOT NULL DEFAULT 0, rev INTEGER NOT NULL DEFAULT 0, \
    created TEXT NOT NULL, modified TEXT NOT NULL, completed TEXT); \
    CREATE TABLE dependencies (task_id TEXT NOT NULL, depends_on_id TEXT NOT NULL, \
    PRIMARY KEY (task_id, depends_on_id)); \
    INSERT INTO tasks (id, short_id, title, status, created, modified) \
    VALUES ('a', 1, 'kept', 'pending', 't', 't');";

/// `(type, name)` of every schema object a store holds, sorted.
fn schema_objects(conn: &Connection) -> Vec<(String, String)> {
    conn.prepare("SELECT type, name FROM sqlite_master ORDER BY type, name")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

/// #12: a store stamped with any version below [`SCHEMA_VERSION`] —
/// every file written before the stamp existed reads 0 — is migrated
/// in full on open and stamped current, ending with exactly the schema
/// objects a fresh store has and its rows intact.
#[test]
fn a_store_at_every_older_schema_version_is_migrated_and_stamped() {
    let fresh = open_in_memory().unwrap();
    let want = schema_objects(&fresh);
    for version in 0..SCHEMA_VERSION {
        let path = scratch_path(&format!("v{version}"));
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(OLDEST_SHAPE).unwrap();
            conn.pragma_update(None, "user_version", version).unwrap();
        }

        let conn = open(&path).unwrap();

        assert_eq!(user_version(&conn), SCHEMA_VERSION, "from v{version}");
        assert_eq!(schema_objects(&conn), want, "from v{version}");
        assert_eq!(fk_count(&conn), 2, "from v{version}");
        let title: String = conn
            .query_row("SELECT title FROM tasks WHERE short_id = 1", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(title, "kept", "from v{version}");
        drop(conn);
        let _ = std::fs::remove_file(&path);
    }
}

/// #30: a v1 store carries the task_id-only annotations index; opening it
/// swaps that for annotations(task_id, id), which also serves task_id
/// alone, so the old one is dropped and not kept beside it.
#[test]
fn a_v1_store_trades_its_task_id_annotations_index_for_task_id_and_id() {
    let path = scratch_path("v1-annotations-index");
    {
        let conn = open(&path).unwrap();
        conn.execute_batch(
            "DROP INDEX idx_annotations_task_id; \
             CREATE INDEX idx_annotations_task ON annotations(task_id);",
        )
        .unwrap();
        conn.pragma_update(None, "user_version", 1).unwrap();
    }

    let conn = open(&path).unwrap();
    let indexes: Vec<String> = conn
        .prepare(
            "SELECT name FROM sqlite_master WHERE type = 'index' \
             AND tbl_name = 'annotations' AND sql IS NOT NULL ORDER BY name",
        )
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(indexes, ["idx_annotations_task_id"]);
    drop(conn);
    let _ = std::fs::remove_file(&path);
}

/// The task columns the desktop release smoke test strips to fake a
/// store from an older tasqx (`release.test.tsx`, `LATER_TASK_COLUMNS`).
const LATER_TASK_COLUMNS: &[&str] = &[
    "remind",
    "budget_tokens",
    "delivered_annotation_id",
    "tracked_adjustment_seconds",
    "spawned_from",
    "claimed_by",
    "claim_expires",
];

/// #12: the older store the desktop release smoke test builds: a fresh
/// store with tasks in it, the later task columns dropped with the
/// indexes and claim triggers that name them, and the stamp a file
/// from before it carries, 0. Open adds the columns back, stamps it,
/// and the task SELECT every read path runs works again. Left at this
/// build's stamp instead, the same file skips `migrate` and that
/// SELECT fails on `remind`: a fake older store has to reset
/// `user_version` as well as the columns.
#[test]
fn a_store_from_before_the_later_task_columns_is_migrated() {
    let fresh = open_in_memory().unwrap();
    let want = schema_objects(&fresh);
    let path = scratch_path("older-columns");
    {
        let conn = open(&path).unwrap();
        conn.execute_batch(
            "INSERT INTO tasks (id, short_id, title, status, created, modified) \
             VALUES ('a', 1, 'Alpha', 'pending', 't', 't'), \
                    ('b', 2, 'Beta', 'pending', 't', 't');",
        )
        .unwrap();
        let indexes: Vec<String> = conn
            .prepare(
                "SELECT name FROM sqlite_master WHERE type = 'index' \
                 AND tbl_name = 'tasks' AND sql IS NOT NULL",
            )
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        for index in indexes {
            let named: Vec<String> = conn
                .prepare(&format!("PRAGMA index_info({index})"))
                .unwrap()
                .query_map([], |r| r.get(2))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap();
            if named
                .iter()
                .any(|c| LATER_TASK_COLUMNS.contains(&c.as_str()))
            {
                conn.execute_batch(&format!("DROP INDEX {index}")).unwrap();
            }
        }
        conn.execute_batch(
            "DROP TRIGGER IF EXISTS tasks_claim_ends_on_close; \
             DROP TRIGGER IF EXISTS tasks_claim_ends_on_closed_insert;",
        )
        .unwrap();
        for column in LATER_TASK_COLUMNS {
            conn.execute_batch(&format!("ALTER TABLE tasks DROP COLUMN {column}"))
                .unwrap();
        }
        conn.pragma_update(None, "user_version", 0).unwrap();
    }

    let conn = open(&path).unwrap();

    assert_eq!(user_version(&conn), SCHEMA_VERSION);
    assert_eq!(schema_objects(&conn), want);
    let titles: Vec<String> = conn
        .prepare(&format!("SELECT {TASK_COLS} FROM tasks ORDER BY short_id"))
        .unwrap()
        .query_map([], |r| r.get(2))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(titles, ["Alpha", "Beta"]);
    drop(conn);
    let _ = std::fs::remove_file(&path);
}

/// #12: a store stamped by a NEWER build is not migrated backwards and
/// keeps its stamp: this build's `migrate` knows less than the file.
#[test]
fn a_store_stamped_by_a_newer_build_keeps_its_stamp() {
    let path = scratch_path("newer");
    drop(open(&path).unwrap());
    {
        let conn = Connection::open(&path).unwrap();
        conn.pragma_update(None, "user_version", SCHEMA_VERSION + 1)
            .unwrap();
    }

    let (statements, changes) = traced_prepare(&path);

    assert_eq!(changes, 0);
    assert!(
        !statements.iter().any(|s| s.contains("CREATE TABLE")),
        "{statements:#?}"
    );
    let conn = Connection::open(&path).unwrap();
    assert_eq!(user_version(&conn), SCHEMA_VERSION + 1);
    let _ = std::fs::remove_file(&path);
}

/// FNV-1a over every schema object a fresh store holds, FTS5's own
/// shadow tables left out (SQLite writes their SQL, quoted, and a
/// libsqlite3-sys bump may reword it).
fn schema_fingerprint(conn: &Connection) -> u64 {
    let rows: Vec<(String, String, Option<String>)> = conn
        .prepare(
            "SELECT type, name, sql FROM sqlite_master \
             WHERE sql IS NULL OR sql NOT LIKE 'CREATE TABLE ''%' \
             ORDER BY type, name",
        )
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for (kind, name, sql) in rows {
        let line = format!("{kind}\0{name}\0{}\n", sql.unwrap_or_default());
        for b in line.bytes() {
            hash ^= u64::from(b);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
    }
    hash
}

/// The fresh schema's fingerprint at each [`SCHEMA_VERSION`], oldest
/// first. Append, never edit: see the test below.
const SCHEMA_FINGERPRINTS: &[u64] = &[
    0x0a8d_76bf_1f86_d62b,
    0x9093_f10b_217a_9096,
    0x367b_276d_4aea_ed16,
    0xcd93_0126_7fde_57e4,
];

/// #12: a stamped store skips `migrate`, so a schema change that does not
/// bump [`SCHEMA_VERSION`] would never reach an existing store. A change
/// to the fresh schema changes its fingerprint; the fix is to bump
/// `SCHEMA_VERSION` and APPEND the new fingerprint, which the length
/// check makes the only way to pass.
#[test]
fn a_schema_change_bumps_the_schema_version() {
    let actual = schema_fingerprint(&open_in_memory().unwrap());
    assert_eq!(
        SCHEMA_FINGERPRINTS.len() as i64,
        SCHEMA_VERSION,
        "one fingerprint per schema version"
    );
    assert_eq!(
        SCHEMA_FINGERPRINTS.last().copied(),
        Some(actual),
        "the fresh schema changed: bump SCHEMA_VERSION in storage/upgrade.rs and append \
         {actual:#x} to SCHEMA_FINGERPRINTS, so every stamped store runs migrate again"
    );
}
