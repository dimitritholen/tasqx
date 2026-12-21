//! A mutation and its event land in one transaction, or neither does.

use crate::common::{count, engine};
use rusqlite::params;
use serde_json::json;
use tasqx_core::{storage, ErrorCode};

// ---- the same-transaction event-log invariant -------------------------------

/// Two handlers out of the twenty-three Engine methods that open a mutation
/// transaction. The name used to promise "every mutation", which is what let
/// `dependency.add` and `dependency.remove` ship with no event assertion
/// anywhere in the workspace — a test that claims a surface it never walks
/// stops anyone looking for the gap. The whole-surface floor lives in
/// `every_handler_that_opens_a_mutation_also_appends_an_event` in
/// `source_scans`, which now reaches all twenty-three; it read six of the eight
/// engine files until a doc audit found the comment claiming otherwise. The
/// per-op payload assertions live beside the behaviour they belong to.
#[test]
fn task_add_and_task_start_each_write_exactly_one_event() {
    let e = engine();
    assert_eq!(count(&e, "SELECT COUNT(*) FROM events"), 0);

    e.task_add(&json!({ "title": "t" })).unwrap();
    // task.add => exactly one event, of op 'add' on entity 'task'.
    assert_eq!(count(&e, "SELECT COUNT(*) FROM events"), 1);
    assert_eq!(
        count(
            &e,
            "SELECT COUNT(*) FROM events WHERE entity='task' AND op='add'"
        ),
        1
    );

    // A single start (no other active task) => exactly one more event.
    let sid = 1i64;
    e.task_start(&json!({ "ref": sid })).unwrap();
    assert_eq!(count(&e, "SELECT COUNT(*) FROM events"), 2);
    assert_eq!(count(&e, "SELECT COUNT(*) FROM events WHERE op='start'"), 1);
}

#[test]
fn failed_mutation_leaves_no_event() {
    let e = engine();
    let before = count(&e, "SELECT COUNT(*) FROM events");
    let tasks_before = count(&e, "SELECT COUNT(*) FROM tasks");

    // A mutation that fails validation (nonexistent ref) writes nothing.
    let err = e.task_start(&json!({ "ref": 999 })).unwrap_err();
    assert_eq!(err.code, ErrorCode::NotFound);

    assert_eq!(count(&e, "SELECT COUNT(*) FROM events"), before);
    assert_eq!(count(&e, "SELECT COUNT(*) FROM tasks"), tasks_before);
}

#[test]
fn rolled_back_transaction_couples_state_and_event() {
    // Directly demonstrate the coupling: within one transaction we insert a
    // task AND its event, then roll back (drop without commit). Both vanish.
    let e = engine();
    {
        let tx = e.conn().unchecked_transaction().unwrap();
        let short_id = storage::alloc_short_id(&tx).unwrap();
        tx.execute(
            "INSERT INTO tasks (id, short_id, title, status, urgency, tracked_seconds, rev, created, modified) \
             VALUES ('rollback-id', ?1, 'doomed', 'pending', 0, 0, 1, 'now', 'now')",
            params![short_id],
        )
        .unwrap();
        storage::insert_event(
            &tx,
            tasqx_core::Entity::Task,
            "rollback-id",
            "add",
            &json!({}),
        )
        .unwrap();
        // Both rows exist inside the tx...
        let n: i64 = tx
            .query_row("SELECT COUNT(*) FROM events", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 1);
        // ...tx dropped here without commit => rollback.
    }
    // Nothing survived: state and history rolled back together.
    assert_eq!(count(&e, "SELECT COUNT(*) FROM tasks"), 0);
    assert_eq!(count(&e, "SELECT COUNT(*) FROM events"), 0);

    // And a committed transaction keeps exactly one of each.
    e.task_add(&json!({ "title": "kept" })).unwrap();
    assert_eq!(count(&e, "SELECT COUNT(*) FROM tasks"), 1);
    assert_eq!(count(&e, "SELECT COUNT(*) FROM events"), 1);
}

#[test]
fn engine_mutation_rolls_back_state_and_event_together() {
    // Force a fault AFTER the first write *inside* an engine mutation: task_add
    // advances the meta counter (alloc_short_id) and then INSERTs the task. By
    // rewinding the counter to a short_id that already exists, the task INSERT
    // trips UNIQUE(short_id) *after* the counter write — proving the whole
    // mutation (counter + state + event) rolls back as one unit, against real
    // engine code rather than hand-written SQL.
    let e = engine();
    e.task_add(&json!({ "title": "first" })).unwrap(); // short_id 1, counter -> 2

    let tasks_before = count(&e, "SELECT COUNT(*) FROM tasks");
    let events_before = count(&e, "SELECT COUNT(*) FROM events");

    // Rewind so the next add re-mints short_id 1 => UNIQUE clash mid-transaction.
    e.conn()
        .execute("UPDATE meta SET value = 1 WHERE key = 'next_short_id'", [])
        .unwrap();

    let err = e.task_add(&json!({ "title": "doomed" })).unwrap_err();
    assert_eq!(err.code, ErrorCode::Internal); // UNIQUE violation => storage error

    // Nothing partial survived: no new task, no new event, and the counter
    // itself rolled back to 1 (not the incremented 2).
    assert_eq!(count(&e, "SELECT COUNT(*) FROM tasks"), tasks_before);
    assert_eq!(count(&e, "SELECT COUNT(*) FROM events"), events_before);
    let counter: i64 = e
        .conn()
        .query_row(
            "SELECT value FROM meta WHERE key = 'next_short_id'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(counter, 1);
}
