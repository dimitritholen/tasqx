//! What the snapshot loader and the dependency readers take from the store.

use super::*;

#[test]
fn task_snapshot_statement_count_is_independent_of_task_count() {
    let statement_count = |task_count: usize| {
        let e = Engine::open_in_memory().unwrap();
        for n in 0..task_count {
            e.task_add(&json!({ "title": format!("task {n}"), "tags": ["shared"] }))
                .unwrap();
        }
        let (snapshots, statements) = e.load_task_snapshots_counted().unwrap();
        assert_eq!(snapshots.len(), task_count);
        statements
    };

    let empty = statement_count(0);
    assert_eq!(empty, SNAPSHOT_QUERY_COUNT);
    assert_eq!(statement_count(1), empty);
    assert_eq!(statement_count(32), empty);
}

/// `depends_on_ids` (the export reader) must agree with `is_blocked` /
/// `depends_on_short_ids` (the display readers, which INNER JOIN `tasks`).
/// A dangling edge contributes zero rows there, so it was invisible to the
/// user yet still exported — an export that referenced a task nobody could
/// see. The FOREIGN KEY makes this state unreachable going forward; legacy
/// stores are cleaned by the migration. This pins the reader itself.
#[test]
fn depends_on_ids_ignores_a_dangling_edge() {
    let e = Engine::open_in_memory().unwrap();
    let blocker = e.task_add(&json!({ "title": "blocker" })).unwrap();
    let dependent = e.task_add(&json!({ "title": "dependent" })).unwrap();
    e.dependency_add(&json!({
        "ref": dependent["short_id"].clone(),
        "depends_on": blocker["short_id"].clone()
    }))
    .unwrap();
    let (bid, did) = (
        blocker["id"].as_str().unwrap().to_string(),
        dependent["id"].as_str().unwrap().to_string(),
    );
    assert_eq!(e.depends_on_ids(&did).unwrap(), vec![bid.clone()]);

    // Forge the pre-FOREIGN-KEY state: orphan the edge behind SQLite's back.
    e.conn.pragma_update(None, "foreign_keys", "OFF").unwrap();
    e.conn
        .execute("DELETE FROM tasks WHERE id = ?1", params![bid])
        .unwrap();
    e.conn.pragma_update(None, "foreign_keys", "ON").unwrap();

    assert!(e.depends_on_short_ids(&did).unwrap().is_empty());
    assert!(!e.is_blocked(&did).unwrap());
    assert!(
        e.depends_on_ids(&did).unwrap().is_empty(),
        "the export reader must not see what no other reader can see"
    );
}
