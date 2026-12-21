//! Tables and indexes a store from an older build lacks, or has in another shape.

use super::*;

const ROUND1_GIT_REFS: &str = "CREATE TABLE task_git_refs (id TEXT PRIMARY KEY, \
    task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE, kind TEXT NOT NULL, \
    ref TEXT NOT NULL, url TEXT, state TEXT NOT NULL, created TEXT NOT NULL, \
    UNIQUE(task_id, kind, ref))";

fn git_refs_columns(conn: &Connection) -> Vec<String> {
    conn.prepare("SELECT name FROM pragma_table_info('task_git_refs')")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

/// D242: an empty `task_git_refs` in an unreleased shape is recreated.
#[test]
fn an_empty_round_one_task_git_refs_is_recreated() {
    let conn = open_in_memory().unwrap();
    conn.execute_batch(&format!("DROP TABLE task_git_refs; {ROUND1_GIT_REFS}"))
        .unwrap();

    migrate_in_tx(&conn).unwrap();

    let cols = git_refs_columns(&conn);
    assert!(cols.iter().any(|c| c == "modified") && cols.iter().any(|c| c == "noted"));
    assert!(!cols.iter().any(|c| c == "url"), "{cols:?}");
}

/// D242: one holding rows is refused, naming the table and the columns.
#[test]
fn a_round_one_task_git_refs_with_rows_is_refused_by_name() {
    let conn = open_in_memory().unwrap();
    conn.execute_batch(&format!(
        "DROP TABLE task_git_refs; {ROUND1_GIT_REFS};
             INSERT INTO tasks (id, short_id, title, status, created, modified)
                VALUES ('t',1,'x','pending','t','t');
             INSERT INTO task_git_refs VALUES ('g','t','branch','b',NULL,'open','x');"
    ))
    .unwrap();

    let err = migrate_in_tx(&conn).unwrap_err().message;

    assert!(err.contains("task_git_refs"), "{err}");
    assert!(err.contains("modified, noted"), "{err}");
    assert!(err.contains("pre-release"), "{err}");
}

/// A store created before D12 has a `dependencies` table with no FOREIGN
/// KEYs (and `CREATE TABLE IF NOT EXISTS` will not add them), possibly
/// holding edges that are already dangling. Migration must rebuild the table
/// with both constraints, keep every valid edge, and drop the dangling ones.
#[test]
fn migration_adds_dependency_foreign_keys_and_drops_dangling_edges() {
    let conn = Connection::open_in_memory().unwrap();
    configure(&conn).unwrap();
    // Hand-build the legacy shape (pre-D12): no FKs.
    conn.execute_batch(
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
             INSERT INTO dependencies VALUES ('b','a');   -- valid
             INSERT INTO dependencies VALUES ('b','gone'); -- dangling, invisible, unremovable",
    )
    .unwrap();
    assert_eq!(fk_count(&conn), 0, "legacy store has no constraints");

    migrate_in_tx(&conn).unwrap();

    assert_eq!(fk_count(&conn), 2, "both FOREIGN KEYs are now declared");
    let edges: Vec<(String, String)> = conn
        .prepare("SELECT task_id, depends_on_id FROM dependencies ORDER BY depends_on_id")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(edges, vec![("b".to_string(), "a".to_string())]);

    // The constraint is live, not merely declared.
    let err = conn.execute("INSERT INTO dependencies VALUES ('b','nope')", []);
    assert!(
        err.is_err(),
        "a dangling edge must now be rejected by SQLite"
    );

    // Idempotent: a second migrate is a no-op, not another rebuild.
    migrate_in_tx(&conn).unwrap();
    assert_eq!(fk_count(&conn), 2);
}

/// The index has to appear on a store created before it existed too — the
/// CREATE lives in the batch that reruns on every open, so an upgrade is
/// covered, but only as long as nobody moves it behind a version gate.
#[test]
fn migration_adds_events_op_index_to_a_legacy_store() {
    let conn = Connection::open_in_memory().unwrap();
    configure(&conn).unwrap();
    // Legacy shape: the events table with only the two entity indices.
    conn.execute_batch(
        "CREATE TABLE events (id TEXT PRIMARY KEY, entity TEXT NOT NULL, \
           entity_id TEXT NOT NULL, op TEXT NOT NULL, payload TEXT, \
           ts TEXT NOT NULL, actor TEXT);
             CREATE INDEX idx_events_entity ON events(entity, entity_id);
             CREATE INDEX idx_events_entity_id ON events(entity_id);",
    )
    .unwrap();

    migrate_in_tx(&conn).unwrap();

    let n: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master \
             WHERE type='index' AND name='idx_events_op'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        n, 1,
        "upgrading an existing store must create idx_events_op"
    );
}

/// A store created before token accounting has no `token_usage` table, and
/// `CREATE TABLE IF NOT EXISTS` is the whole migration for a brand-new
/// table. This seeds the legacy shape directly (the same recipe as the
/// dependency-FK test above), proves the upgrade creates the table with a
/// LIVE foreign key and its task index, and proves a second migrate is a
/// no-op that keeps existing measurement rows.
#[test]
fn migration_creates_the_token_usage_table_on_a_legacy_store() {
    let conn = Connection::open_in_memory().unwrap();
    configure(&conn).unwrap();
    // Hand-build a pre-token-accounting store: tasks exist, token_usage
    // does not.
    conn.execute_batch(
        "CREATE TABLE tasks (id TEXT PRIMARY KEY, short_id INTEGER NOT NULL UNIQUE, \
           title TEXT NOT NULL, status TEXT NOT NULL, priority TEXT, project TEXT, \
           due TEXT, scheduled TEXT, wait TEXT, estimate TEXT, recurrence TEXT, \
           urgency REAL NOT NULL DEFAULT 0, active_since TEXT, \
           tracked_seconds INTEGER NOT NULL DEFAULT 0, rev INTEGER NOT NULL DEFAULT 0, \
           created TEXT NOT NULL, modified TEXT NOT NULL, completed TEXT);
             INSERT INTO tasks (id, short_id, title, status, created, modified)
                VALUES ('a', 1, 'carrier', 'pending', 't', 't');",
    )
    .unwrap();

    migrate_in_tx(&conn).unwrap();

    let table_count = |name: &str| -> i64 {
        conn.query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE name = ?1",
            params![name],
            |r| r.get(0),
        )
        .unwrap()
    };
    assert_eq!(table_count("token_usage"), 1, "the table must exist");
    assert_eq!(table_count("idx_token_usage_task"), 1, "and its index");

    // The FOREIGN KEY is live, not merely declared: a measurement against
    // a task that is not there must be refused by SQLite itself.
    conn.execute(
        "INSERT INTO token_usage (id, task_id, tool, source, confidence, created) \
         VALUES ('m1', 'a', 'claude-code', 'self-report', 'medium', 't')",
        [],
    )
    .unwrap();
    let err = conn.execute(
        "INSERT INTO token_usage (id, task_id, tool, source, confidence, created) \
         VALUES ('m2', 'gone', 'claude-code', 'self-report', 'medium', 't')",
        [],
    );
    assert!(err.is_err(), "a dangling task_id must be rejected");

    // Idempotent, and it does not eat data: a second migrate keeps the row.
    migrate_in_tx(&conn).unwrap();
    let rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM token_usage", [], |r| r.get(0))
        .unwrap();
    assert_eq!(rows, 1, "a re-run migration must not touch measurements");
}

/// A store created before the OTLP receiver (#18) has no `otlp_samples`
/// table; `CREATE TABLE IF NOT EXISTS` is the whole migration for it. Model a
/// pre-#18 store as an otherwise-current one with exactly that table dropped,
/// prove the upgrade re-creates the table + its session index, and prove a
/// second migrate is a no-op that keeps buffered rows.
#[test]
fn migration_creates_the_otlp_samples_table_on_a_legacy_store() {
    let conn = Connection::open_in_memory().unwrap();
    configure(&conn).unwrap();
    migrate_in_tx(&conn).unwrap();

    let object_count = |name: &str| -> i64 {
        conn.query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE name = ?1",
            params![name],
            |r| r.get(0),
        )
        .unwrap()
    };

    // Simulate a pre-#18 store: drop exactly the table this migration adds
    // (dropping the table drops its index with it).
    conn.execute_batch("DROP TABLE otlp_samples;").unwrap();
    assert_eq!(
        object_count("otlp_samples"),
        0,
        "precondition: table absent"
    );

    // The upgrade re-creates the table and its session index.
    migrate_in_tx(&conn).unwrap();
    assert_eq!(object_count("otlp_samples"), 1, "the table must exist");
    assert_eq!(
        object_count("idx_otlp_samples_session"),
        1,
        "and its session index"
    );

    // A buffered row (no task foreign key: raw telemetry, not attributed).
    conn.execute(
        "INSERT INTO otlp_samples (id, session_id, tool, ts, created) \
         VALUES ('s1', 'sess-x', 'claude_code', 't', 't')",
        [],
    )
    .unwrap();

    // Idempotent, and it does not eat data: a second migrate keeps the row.
    migrate_in_tx(&conn).unwrap();
    let rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM otlp_samples", [], |r| r.get(0))
        .unwrap();
    assert_eq!(
        rows, 1,
        "a re-run migration must not touch buffered samples"
    );
}
