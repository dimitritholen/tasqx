//! Linking a tag, and folding the tags of an older store.

use super::*;

/// A `tags` row this function cannot *read* is a store fault, not "no such
/// tag". Folding the read error into `None` made the function mint a fresh
/// UUID and INSERT, so the operator was handed a UNIQUE-constraint failure on
/// a column they never touched while the actual fault went unmentioned.
///
/// The store is not STRICT and `tags.id` is a non-INTEGER PRIMARY KEY, so
/// SQLite accepts a NULL there — this is reachable on a healthy file that any
/// external writer has touched, not only on a corrupt one.
#[test]
fn ensure_tag_link_reports_a_read_fault_instead_of_a_duplicate_tag() {
    let mut conn = open_in_memory().unwrap();
    conn.execute("INSERT INTO tags (id, name) VALUES (NULL, 'work')", [])
        .unwrap();

    let tx = conn.transaction().unwrap();
    let err = ensure_tag_link(&tx, "task-1", "work")
        .expect_err("an unreadable tag row must surface as an error");

    assert!(
        !err.message.contains("UNIQUE constraint"),
        "the fault is the unreadable id column, not a duplicate name: {}",
        err.message
    );
    assert!(
        err.message.contains("Invalid column type"),
        "the underlying rusqlite fault must reach the operator: {}",
        err.message
    );
}

/// The absent-tag path must keep working: `.optional()` maps only
/// `QueryReturnedNoRows` to `None`, so a first-use tag is still created.
#[test]
fn ensure_tag_link_still_creates_a_missing_tag() {
    let mut conn = open_in_memory().unwrap();
    let tx = conn.transaction().unwrap();
    ensure_tag_link(&tx, "task-1", "work").unwrap();
    ensure_tag_link(&tx, "task-2", "work").unwrap();
    tx.commit().unwrap();

    let tags: Vec<String> = conn
        .prepare("SELECT name FROM tags")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(tags, vec!["work".to_string()], "the tag row is reused");
    assert_eq!(
        task_tags(&conn, "task-2").unwrap(),
        vec!["work".to_string()]
    );
}

/// D172: a store written before tags were normalised can hold `UPPER` and
/// `upper` as two tags, and a tag with a space in it. The migration folds
/// them into the lowercased, hyphenated form, re-points every link at the
/// surviving row, loses no task's tag, and logs what it changed on each
/// task it touched. A second run is a no-op.
#[test]
fn migration_lowercases_hyphenates_and_merges_tags_without_losing_a_link() {
    let conn = open_in_memory().unwrap();
    for (id, name) in [
        ("t1", "UPPER"),
        ("t2", "upper"),
        ("t3", "has  space"),
        ("t4", "ünïcödé"),
        ("t5", "Ünïcödé"),
    ] {
        conn.execute(
            "INSERT INTO tags (id, name) VALUES (?1, ?2)",
            params![id, name],
        )
        .unwrap();
    }
    for (task, tag) in [
        ("task-1", "t1"),
        ("task-1", "t2"),
        ("task-1", "t3"),
        ("task-1", "t4"),
        ("task-2", "t5"),
        ("task-2", "t1"),
    ] {
        conn.execute(
            "INSERT INTO task_tags (task_id, tag_id) VALUES (?1, ?2)",
            params![task, tag],
        )
        .unwrap();
    }

    migrate_in_tx(&conn).unwrap();

    let names: Vec<String> = conn
        .prepare("SELECT name FROM tags ORDER BY name")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(names, ["has-space", "upper", "ünïcödé"]);
    assert_eq!(
        task_tags(&conn, "task-1").unwrap(),
        ["has-space", "upper", "ünïcödé"]
    );
    assert_eq!(task_tags(&conn, "task-2").unwrap(), ["upper", "ünïcödé"]);

    let logged = |task: &str| -> Vec<String> {
        conn.prepare("SELECT payload FROM events WHERE entity_id = ?1 AND op = 'tag.normalize'")
            .unwrap()
            .query_map(params![task], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    };
    let one = logged("task-1");
    assert_eq!(one.len(), 1, "one event per task touched: {one:?}");
    for fixture in ["UPPER", "has  space"] {
        assert!(one[0].contains(fixture), "{fixture} missing from {one:?}");
    }
    assert!(logged("task-2")[0].contains("Ünïcödé"));

    let events = |c: &Connection| -> i64 {
        c.query_row("SELECT COUNT(*) FROM events", [], |r| r.get(0))
            .unwrap()
    };
    let before = events(&conn);
    migrate_in_tx(&conn).unwrap();
    assert_eq!(events(&conn), before, "a second run changes nothing");
}

/// A store with such a tag is older than the `step` column, which the event
/// that logs the change names (D390).
#[test]
fn a_store_without_steps_and_with_a_stale_tag_opens() {
    let conn = open_in_memory().unwrap();
    conn.execute_batch(
        "DROP INDEX idx_events_step; ALTER TABLE events DROP COLUMN step; \
         INSERT INTO tags (id, name) VALUES ('t1', 'UPPER'); \
         INSERT INTO task_tags (task_id, tag_id) VALUES ('task-1', 't1');",
    )
    .unwrap();
    migrate_in_tx(&conn).unwrap();
    assert_eq!(task_tags(&conn, "task-1").unwrap(), ["upper"]);
}
