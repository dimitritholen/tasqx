//! `task.brief`: its prerequisites, and the record that it was read.

use super::test_fixtures::{stamp_annotations, BusyStore};
use super::*;

/// `task.brief` picks the prerequisite's newest note by the same key
/// (D142): the two correlated subqueries order by `id` as well.
///
/// This is the surface where the wrong row is most expensive — the
/// prerequisite's LAST note is "what it concluded", and an older one in its
/// place reads as a conclusion that was since revised.
#[test]
fn brief_takes_the_prerequisites_newest_annotation_by_id() {
    let e = Engine::open_in_memory().unwrap();
    e.task_add(&json!({ "title": "blocker" })).unwrap();
    e.task_add(&json!({ "title": "dependent" })).unwrap();
    e.dependency_add(&json!({ "ref": 2, "depends_on": 1 }))
        .unwrap();
    for i in 0..3 {
        e.annotation_add(&json!({ "ref": 1, "body": format!("note {i}") }))
            .unwrap();
    }
    stamp_annotations(
        &e,
        &[
            "2026-01-01T00:00:10.1Z",
            "2026-01-01T00:00:10.12Z",
            "2026-01-01T00:00:10.123Z",
        ],
    );

    let out = e.task_brief(&json!({ "ref": 2 })).unwrap();
    let annotation = &out["neighbourhood"]["depends_on"][0]["annotation"];
    assert_eq!(
        annotation["body"],
        json!("note 2"),
        "the conclusion is the LAST note written, not the one whose text stamp sorts highest"
    );
    assert_eq!(
        annotation["created"],
        json!("2026-01-01T00:00:10.123Z"),
        "and its own stamp comes back with it — body and created must be the same row"
    );
}

fn briefed_events(conn: &Connection, task_id: &str) -> i64 {
    conn.query_row(
        "SELECT COUNT(*) FROM events \
         WHERE entity = 'task' AND entity_id = ?1 AND op = 'briefed'",
        params![task_id],
        |r| r.get(0),
    )
    .unwrap()
}

/// Task #18: another connection holds the write lock. The brief is a
/// read, so it answers at once and intact rather than waiting out the
/// busy timeout for D227's record; the record it could not write is
/// counted, and the connection's busy timeout is left as it was.
#[test]
fn a_held_write_lock_neither_stalls_nor_breaks_a_brief() {
    let s = BusyStore::new("held");
    let e = Engine::open(&s.db()).unwrap();
    e.task_add(&json!({ "title": "warm the engine" })).unwrap();
    e.task_add(&json!({ "title": "briefed under the lock" }))
        .unwrap();
    e.task_brief(&json!({ "ref": 1 })).unwrap();
    let id = e.resolve_ref_value(&json!(2)).unwrap().id;

    let holder = Connection::open(s.db()).unwrap();
    holder.execute_batch("BEGIN IMMEDIATE").unwrap();
    let started = std::time::Instant::now();
    let out = e
        .task_brief(&json!({ "ref": 2 }))
        .expect("the brief answers");
    let took = started.elapsed();
    assert!(
        took < std::time::Duration::from_millis(50),
        "the brief waited on the lock: {took:?}"
    );
    assert_eq!(out["task"], e.task_get(&json!({ "ref": 2 })).unwrap());
    assert_eq!(e.unrecorded_briefs(), 1, "the skipped record is counted");
    let timeout: i64 = e
        .conn
        .pragma_query_value(None, "busy_timeout", |r| r.get(0))
        .unwrap();
    assert_eq!(timeout, 3000, "the busy timeout is put back");
    holder.execute_batch("ROLLBACK").unwrap();
    assert_eq!(briefed_events(&e.conn, &id), 0, "nothing written under it");
}

/// The record a held lock skipped is written by the next one that gets
/// through, so a long-lived engine (the daemon, an MCP server) still
/// counts the task as briefed.
#[test]
fn a_skipped_brief_record_is_written_by_the_next_one_that_gets_through() {
    let s = BusyStore::new("retry");
    let e = Engine::open(&s.db()).unwrap();
    e.task_add(&json!({ "title": "briefed under the lock" }))
        .unwrap();
    e.task_add(&json!({ "title": "briefed after it" })).unwrap();
    let first = e.resolve_ref_value(&json!(1)).unwrap().id;
    let second = e.resolve_ref_value(&json!(2)).unwrap().id;

    let holder = Connection::open(s.db()).unwrap();
    holder.execute_batch("BEGIN IMMEDIATE").unwrap();
    let reader = Some("mcp:reader".to_string());
    crate::storage::as_actor(reader, || e.task_brief(&json!({ "ref": 1 }))).unwrap();
    holder.execute_batch("ROLLBACK").unwrap();
    assert_eq!(e.unrecorded_briefs(), 1);

    e.task_brief(&json!({ "ref": 2 })).unwrap();
    assert_eq!(e.unrecorded_briefs(), 0);
    assert_eq!(briefed_events(&e.conn, &first), 1);
    assert_eq!(briefed_events(&e.conn, &second), 1);
    let sql = "SELECT actor FROM events WHERE op = 'briefed' AND entity_id = ?1";
    let by = |id: &str| -> String { e.conn.query_row(sql, [id], |r| r.get(0)).unwrap() };
    assert_eq!(by(&first), "mcp:reader", "the one that read it");
    assert_ne!(by(&second), "mcp:reader");
}

/// A queued record whose task is gone by the time a lock comes free (an
/// undone add deletes the row) is dropped, not written as an orphan.
#[test]
fn a_queued_brief_record_for_a_task_since_deleted_writes_nothing() {
    let s = BusyStore::new("gone");
    let e = Engine::open(&s.db()).unwrap();
    e.task_add(&json!({ "title": "deleted after its brief" }))
        .unwrap();
    e.task_add(&json!({ "title": "briefed after it" })).unwrap();
    let gone = e.resolve_ref_value(&json!(1)).unwrap().id;

    let holder = Connection::open(s.db()).unwrap();
    holder.execute_batch("BEGIN IMMEDIATE").unwrap();
    e.task_brief(&json!({ "ref": 1 })).unwrap();
    holder
        .execute("DELETE FROM tasks WHERE id = ?1", params![gone])
        .unwrap();
    holder.execute_batch("COMMIT").unwrap();

    e.task_brief(&json!({ "ref": 2 })).unwrap();
    assert_eq!(e.unrecorded_briefs(), 0);
    assert_eq!(briefed_events(&e.conn, &gone), 0);
}

/// A read-only store refuses the record outright; the brief answers and
/// the record is counted rather than dropped.
#[test]
fn a_read_only_store_counts_the_brief_it_could_not_record() {
    let s = BusyStore::new("ro");
    Engine::open(&s.db())
        .unwrap()
        .task_add(&json!({ "title": "a task" }))
        .unwrap();
    let r = Engine::open_read_only(&s.db()).unwrap();
    r.task_brief(&json!({ "ref": 1 }))
        .expect("the brief answers");
    assert_eq!(r.unrecorded_briefs(), 1);
}
