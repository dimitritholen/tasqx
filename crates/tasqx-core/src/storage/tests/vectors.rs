//! The semantic index: its triggers, its generation, and the sweep of stale models.

use super::vector_index::migrate_vectors;
use super::*;

/// D196: a vector row for `owner` under `model`, chunk `chunk`.
fn put_vector(conn: &Connection, kind: &str, owner: &str, model: &str, chunk: i64) {
    conn.execute(
        "INSERT INTO memory_vectors (kind, owner_id, model, chunk, vec) \
         VALUES (?1, ?2, ?3, ?4, zeroblob(260))",
        params![kind, owner, model, chunk],
    )
    .unwrap();
}

fn vector_rows(conn: &Connection, owner: &str) -> i64 {
    conn.query_row(
        "SELECT COUNT(*) FROM memory_vectors WHERE owner_id = ?1",
        params![owner],
        |r| r.get(0),
    )
    .unwrap()
}

const VECTOR_OBJECTS: [&str; 15] = [
    "memory_vectors",
    "memory_vector_models",
    "memory_generation",
    "memory_vectors_docs_au",
    "memory_vectors_docs_ad",
    "memory_vectors_annotations_au",
    "memory_vectors_annotations_ad",
    "memory_generation_docs_ai",
    "memory_generation_docs_au",
    "memory_generation_docs_ad",
    "memory_generation_annotations_ai",
    "memory_generation_annotations_au",
    "memory_generation_annotations_ad",
    "memory_generation_tasks_au",
    "memory_generation_tasks_ad",
];

fn drop_vector_objects(conn: &Connection) {
    for name in &VECTOR_OBJECTS[3..] {
        conn.execute_batch(&format!("DROP TRIGGER {name};"))
            .unwrap();
    }
    for name in &VECTOR_OBJECTS[..3] {
        conn.execute_batch(&format!("DROP TABLE {name};")).unwrap();
    }
}

/// A store written before D196 has none of the index's tables or
/// triggers; the upgrade creates every one, and a re-run is a no-op.
#[test]
fn migration_creates_the_vector_tables_and_triggers_on_a_legacy_store() {
    let conn = fresh();
    drop_vector_objects(&conn);
    let present = |name: &str| -> i64 {
        conn.query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE name = ?1",
            params![name],
            |r| r.get(0),
        )
        .unwrap()
    };
    for n in VECTOR_OBJECTS {
        assert_eq!(present(n), 0, "precondition: {n} absent");
    }
    migrate_in_tx(&conn).unwrap();
    for n in VECTOR_OBJECTS {
        assert_eq!(present(n), 1, "{n} must exist after the upgrade");
    }
    put_vector(&conn, "doc", "d1", crate::embed::MODEL_ID, 0);
    migrate_in_tx(&conn).unwrap();
    assert_eq!(vector_rows(&conn, "d1"), 1, "a re-run keeps the rows");
    assert_eq!(generation(&conn), 0, "and bumps nothing");
}

fn generation(conn: &Connection) -> i64 {
    conn.query_row("SELECT gen FROM memory_generation", [], |r| r.get(0))
        .unwrap()
}

fn record_model(conn: &Connection, model: &str, last_used: i64) {
    conn.execute(
        "INSERT OR REPLACE INTO memory_vector_models (model, last_used) VALUES (?1, ?2)",
        params![model, last_used],
    )
    .unwrap();
}

fn model_rows(conn: &Connection, model: &str) -> i64 {
    conn.query_row(
        "SELECT COUNT(*) FROM memory_vectors WHERE model = ?1",
        params![model],
        |r| r.get(0),
    )
    .unwrap()
}

/// #838 review: a doc whose id changes (a raw `UPDATE docs SET id`)
/// takes its vectors with it rather than leaving them under the old id,
/// on a new store and on one migrated under the earlier trigger.
#[test]
fn a_doc_id_change_drops_its_vectors() {
    for old_trigger in [false, true] {
        let conn = fresh();
        if old_trigger {
            conn.execute_batch(
                "DROP TRIGGER memory_vectors_docs_au;
                     CREATE TRIGGER memory_vectors_docs_au AFTER UPDATE ON docs
                     WHEN old.title IS NOT new.title OR old.search_body IS NOT new.search_body BEGIN
                         DELETE FROM memory_vectors WHERE kind = 'doc' AND owner_id = old.id;
                     END;",
            )
            .unwrap();
            migrate_in_tx(&conn).unwrap();
        }
        conn.execute(
            "INSERT INTO docs (id, title, body, search_body, created, modified) \
             VALUES ('d1', 't', 'b', 'b', 't', 't')",
            [],
        )
        .unwrap();
        put_vector(&conn, "doc", "d1", crate::embed::MODEL_ID, 0);
        conn.execute("UPDATE docs SET id = 'd2' WHERE id = 'd1'", [])
            .unwrap();
        assert_eq!(vector_rows(&conn, "d1"), 0, "old trigger: {old_trigger}");
    }
}

fn set_generation(conn: &Connection, gen: i64) {
    conn.execute("UPDATE memory_generation SET gen = ?1", params![gen])
        .unwrap();
}

fn record_model_at(conn: &Connection, model: &str, last_used: i64, gen: i64) {
    conn.execute(
        "INSERT OR REPLACE INTO memory_vector_models (model, last_used, last_used_generation) \
         VALUES (?1, ?2, ?3)",
        params![model, last_used, gen],
    )
    .unwrap();
}

/// #838 review: a model's staleness needs BOTH a clock that says it is
/// old (or impossibly new) AND a thousand memory changes since it last
/// searched. A retired model stamped in the future by a clock that ran
/// ahead is still swept, once memory has moved on without it.
#[test]
fn a_future_dated_retired_model_is_swept_by_generation_distance() {
    let conn = fresh();
    let now = crate::clock::now().as_second();
    put_vector(&conn, "doc", "d1", "retired", 0);
    record_model_at(&conn, "retired", now + 365 * 24 * 3600, 0);
    set_generation(&conn, 999);
    migrate_in_tx(&conn).unwrap();
    assert_eq!(model_rows(&conn, "retired"), 1, "999 changes: not yet");
    set_generation(&conn, 1000);
    migrate_in_tx(&conn).unwrap();
    assert_eq!(model_rows(&conn, "retired"), 0, "a thousand: swept");
}

/// A clock thirty days ahead of the one that recorded a model does not
/// sweep it while it is in use: memory has hardly moved since.
#[test]
fn a_clock_ahead_does_not_sweep_a_model_in_active_use() {
    let conn = fresh();
    let now = crate::clock::now().as_second();
    put_vector(&conn, "doc", "d1", "busy", 0);
    set_generation(&conn, 5000);
    record_model_at(&conn, "busy", now - 30 * 24 * 3600, 4990);
    migrate_in_tx(&conn).unwrap();
    assert_eq!(model_rows(&conn, "busy"), 1);
}

/// A clock pinned in the past (this process's now well before the
/// model's last use) sweeps nothing in use, and open never rewrites
/// another model's row.
#[test]
fn a_past_clock_does_not_sweep_and_rewrites_nothing() {
    let conn = fresh();
    let now = crate::clock::now().as_second();
    let ahead = now + 10 * 24 * 3600;
    put_vector(&conn, "doc", "d1", "ahead", 0);
    set_generation(&conn, 3000);
    record_model_at(&conn, "ahead", ahead, 2900);
    migrate_in_tx(&conn).unwrap();
    assert_eq!(model_rows(&conn, "ahead"), 1);
    let (last, gen): (i64, i64) = conn
        .query_row(
            "SELECT last_used, last_used_generation FROM memory_vector_models \
             WHERE model = 'ahead'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((last, gen), (ahead, 2900), "never rewritten");
}

/// A store from before `last_used_generation` gains the column with the
/// current generation, so no model is swept by the upgrade itself.
#[test]
fn the_generation_column_is_added_at_the_current_generation() {
    let conn = fresh();
    let now = crate::clock::now().as_second();
    conn.execute_batch(
        "DROP TABLE memory_vector_models;
             CREATE TABLE memory_vector_models (model TEXT PRIMARY KEY, last_used INTEGER NOT NULL) WITHOUT ROWID;",
    )
    .unwrap();
    put_vector(&conn, "doc", "d1", "old", 0);
    conn.execute(
        "INSERT INTO memory_vector_models (model, last_used) VALUES ('old', ?1)",
        params![now - 30 * 24 * 3600],
    )
    .unwrap();
    set_generation(&conn, 7000);
    migrate_in_tx(&conn).unwrap();
    assert_eq!(model_rows(&conn, "old"), 1, "not swept by the upgrade");
    let gen: i64 = conn
        .query_row(
            "SELECT last_used_generation FROM memory_vector_models WHERE model = 'old'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(gen, 7000);
}

/// Two binaries with different models on one store, opening in turn:
/// neither deletes the other's vectors while both are in use. Only a
/// model that has not searched for more than seven days is swept, and
/// the current model never is.
#[test]
fn open_sweeps_only_a_model_unused_for_seven_days() {
    let conn = fresh();
    let now = crate::clock::now().as_second();
    let day = 24 * 3600;
    for model in [
        crate::embed::MODEL_ID,
        "in-use",
        "six-days",
        "eight-days",
        "unrecorded",
    ] {
        put_vector(&conn, "doc", "d1", model, 0);
    }
    // Far enough from generation 0 that only the clock decides here.
    set_generation(&conn, 2000);
    record_model(&conn, "in-use", now);
    record_model(&conn, "six-days", now - 6 * day);
    record_model(&conn, "eight-days", now - 8 * day);
    record_model(&conn, crate::embed::MODEL_ID, now - 30 * day);
    for _ in 0..3 {
        migrate_in_tx(&conn).unwrap();
    }
    assert_eq!(model_rows(&conn, "in-use"), 1, "a model in use is kept");
    assert_eq!(model_rows(&conn, "six-days"), 1);
    assert_eq!(model_rows(&conn, "unrecorded"), 1);
    assert_eq!(model_rows(&conn, crate::embed::MODEL_ID), 1, "ours never");
    assert_eq!(model_rows(&conn, "eight-days"), 0, "swept");
    let records: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM memory_vector_models WHERE model = 'eight-days'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(records, 0, "with its record");
    assert_eq!(
        generation(&conn),
        2001,
        "a sweep is a change a cache must see"
    );
}

/// The sweep runs on every open, so with nothing stale it must read the
/// small model table alone and never `memory_vectors`. Proved by putting
/// a view where the table was: any statement against it that writes
/// would fail the open.
#[test]
fn an_open_with_nothing_stale_never_touches_the_vector_table() {
    let conn = fresh();
    let now = crate::clock::now().as_second();
    record_model(&conn, "in-use", now);
    conn.execute_batch(
        "DROP TABLE memory_vectors; \
         CREATE VIEW memory_vectors AS SELECT 'doc' AS kind, 'x' AS owner_id, \
         'm' AS model, 0 AS chunk, NULL AS vec;",
    )
    .unwrap();
    in_tx(&conn, migrate_vectors).expect("nothing stale: memory_vectors is not written");
    set_generation(&conn, 2000);
    record_model(&conn, "stale", now - 8 * 24 * 3600);
    assert!(
        in_tx(&conn, migrate_vectors).is_err(),
        "the guard bites: a stale model does reach the table"
    );
}

/// A store an earlier build of #837 wrote carries the obsolete partial
/// index and rows of models with no record. The upgrade drops the index
/// and records each such model as used now, so the seven-day rule
/// sweeps it later, never at once.
#[test]
fn an_unrecorded_model_is_recorded_not_deleted() {
    let conn = fresh();
    conn.execute_batch(
        "CREATE INDEX memory_vectors_foreign_model ON memory_vectors(model) \
         WHERE model <> 'x';",
    )
    .unwrap();
    put_vector(&conn, "doc", "d1", "unrecorded", 0);
    put_vector(&conn, "doc", "d1", crate::embed::MODEL_ID, 0);
    migrate_in_tx(&conn).unwrap();
    let present: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE name = 'memory_vectors_foreign_model'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(present, 0, "the obsolete index is gone");
    assert_eq!(model_rows(&conn, "unrecorded"), 1, "kept");
    let used: i64 = conn
        .query_row(
            "SELECT last_used FROM memory_vector_models WHERE model = 'unrecorded'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(
        crate::clock::now().as_second() - used < 60,
        "recorded as now"
    );
}

/// The generation moves on what a semantic list can see and on nothing
/// else.
#[test]
fn the_generation_moves_on_memory_changes_only() {
    let conn = fresh();
    let bumps = |sql: &str| -> i64 {
        let before = generation(&conn);
        conn.execute_batch(sql).unwrap();
        generation(&conn) - before
    };
    let task = "INSERT INTO tasks (id, short_id, title, status, created, modified) \
                VALUES ('t1', 1, 'T', 'pending', 't', 't');";
    assert_eq!(bumps(task), 0, "a task insert");
    assert_eq!(
        bumps("UPDATE tasks SET title = 'U', rev = 2, tracked_seconds = 5;"),
        0
    );
    assert_eq!(
        bumps("UPDATE tasks SET project = 'p';"),
        1,
        "a task's project"
    );
    insert_doc(&conn, "d1", "Title", "body");
    assert_eq!(
        bumps("UPDATE docs SET modified = 'x', rev = 3, standing = 1, body = 'raw';"),
        0
    );
    assert_eq!(bumps("UPDATE docs SET title = 'T2';"), 1);
    assert_eq!(bumps("UPDATE docs SET search_body = 'b2';"), 1);
    assert_eq!(bumps("UPDATE docs SET project = 'p';"), 1);
    assert_eq!(bumps("DELETE FROM docs;"), 1);
    assert_eq!(
        bumps(
            "INSERT INTO docs (id, title, body, search_body, created, modified) \
             VALUES ('d2', 't', 'b', 'b', 't', 't');"
        ),
        1
    );
    assert_eq!(
        bumps(
            "INSERT INTO annotations (id, task_id, body, created) \
             VALUES ('a1', 't1', 'n', 't');"
        ),
        1
    );
    assert_eq!(bumps("UPDATE annotations SET created = 'u';"), 0);
    assert_eq!(bumps("UPDATE annotations SET body = 'm';"), 1);
    assert_eq!(bumps("UPDATE annotations SET task_id = 't2';"), 1);
    assert_eq!(bumps("UPDATE annotations SET removed = 'r';"), 1);
    assert_eq!(bumps("UPDATE annotations SET id = 'a2';"), 1);
    assert_eq!(bumps("DELETE FROM annotations;"), 1);
    assert_eq!(bumps("DELETE FROM tasks;"), 1);
    let before = generation(&conn);
    put_vector(&conn, "doc", "d2", crate::embed::MODEL_ID, 0);
    assert_eq!(generation(&conn), before, "a vector insert is not a change");
}

/// The table refuses a kind it does not know, so a typo in a writer is an
/// error rather than a row no search ever reads.
#[test]
fn the_vector_table_accepts_only_doc_and_annotation() {
    let conn = fresh();
    let err = conn.execute(
        "INSERT INTO memory_vectors (kind, owner_id, model, chunk, vec) \
         VALUES ('task', 'x', 'm', 0, NULL)",
        [],
    );
    assert!(err.is_err(), "a third kind must be refused");
}

fn insert_doc(conn: &Connection, id: &str, title: &str, search_body: &str) {
    conn.execute(
        "INSERT INTO docs (id, title, body, search_body, created, modified) \
         VALUES (?1, ?2, ?3, ?3, 't', 't')",
        params![id, title, search_body],
    )
    .unwrap();
}

/// D196's doc triggers: a change to the embedded text drops the doc's
/// vectors under every model; a write that leaves that text as it was,
/// an upsert included, keeps them; an insert does nothing.
#[test]
fn doc_vectors_go_when_the_embedded_text_changes_and_only_then() {
    let conn = fresh();
    put_vector(&conn, "doc", "d1", crate::embed::MODEL_ID, 0);
    insert_doc(&conn, "d1", "Title", "body");
    assert_eq!(vector_rows(&conn, "d1"), 1, "an insert does nothing");

    let seed = |conn: &Connection| {
        conn.execute("DELETE FROM memory_vectors", []).unwrap();
        put_vector(conn, "doc", "d1", crate::embed::MODEL_ID, 0);
        put_vector(conn, "doc", "d1", crate::embed::MODEL_ID, 1);
        put_vector(conn, "doc", "d1", "other-model", 0);
    };

    seed(&conn);
    conn.execute(
        "UPDATE docs SET modified = 'u', rev = rev + 1, body = 'raw', project = 'p' \
         WHERE id = 'd1'",
        [],
    )
    .unwrap();
    assert_eq!(vector_rows(&conn, "d1"), 3, "other columns keep them");

    conn.execute(
        "INSERT INTO docs (id, title, body, search_body, created, modified) \
         VALUES ('d1', 'Title', 'b', 'body', 't', 'v') \
         ON CONFLICT(id) DO UPDATE SET title = excluded.title, \
         search_body = excluded.search_body, modified = excluded.modified",
        [],
    )
    .unwrap();
    assert_eq!(
        vector_rows(&conn, "d1"),
        3,
        "an unchanged upsert keeps them"
    );

    conn.execute("UPDATE docs SET title = 'New' WHERE id = 'd1'", [])
        .unwrap();
    assert_eq!(vector_rows(&conn, "d1"), 0, "a title change drops all");

    seed(&conn);
    conn.execute("UPDATE docs SET search_body = 'other' WHERE id = 'd1'", [])
        .unwrap();
    assert_eq!(
        vector_rows(&conn, "d1"),
        0,
        "a search_body change drops all"
    );

    seed(&conn);
    put_vector(&conn, "annotation", "d1", crate::embed::MODEL_ID, 0);
    conn.execute("DELETE FROM docs WHERE id = 'd1'", [])
        .unwrap();
    assert_eq!(
        vector_rows(&conn, "d1"),
        1,
        "a delete drops the doc's rows and not an annotation's that shares its id"
    );
}

/// D196's annotation triggers: `body`, `id` and `removed` are what the
/// vector depends on; a change to any drops the OLD id's rows, a change
/// to anything else keeps them, and a delete drops them.
#[test]
fn annotation_vectors_go_when_body_id_or_removed_changes_and_only_then() {
    let conn = fresh();
    conn.execute_batch(
        "INSERT INTO tasks (id, short_id, title, status, priority, urgency, \
         tracked_seconds, rev, created, modified) \
         VALUES ('t1', 1, 'T', 'pending', 'M', 0, 0, 0, 't', 't'), \
                ('t2', 2, 'U', 'pending', 'M', 0, 0, 0, 't', 't');",
    )
    .unwrap();
    put_vector(&conn, "annotation", "a1", crate::embed::MODEL_ID, 0);
    conn.execute(
        "INSERT INTO annotations (id, task_id, body, created) VALUES ('a1', 't1', 'note', 't')",
        [],
    )
    .unwrap();
    assert_eq!(vector_rows(&conn, "a1"), 1, "an insert does nothing");

    let seed = |conn: &Connection, id: &str| {
        conn.execute("DELETE FROM memory_vectors", []).unwrap();
        put_vector(conn, "annotation", id, crate::embed::MODEL_ID, 0);
        put_vector(conn, "annotation", id, "other-model", 0);
    };

    seed(&conn, "a1");
    conn.execute("UPDATE annotations SET task_id = 't2' WHERE id = 'a1'", [])
        .unwrap();
    conn.execute("UPDATE annotations SET body = 'note' WHERE id = 'a1'", [])
        .unwrap();
    assert_eq!(vector_rows(&conn, "a1"), 2, "unchanged text keeps them");

    conn.execute(
        "UPDATE annotations SET body = 'changed' WHERE id = 'a1'",
        [],
    )
    .unwrap();
    assert_eq!(vector_rows(&conn, "a1"), 0, "a body change drops all");

    seed(&conn, "a1");
    conn.execute("UPDATE annotations SET id = 'a2' WHERE id = 'a1'", [])
        .unwrap();
    assert_eq!(
        vector_rows(&conn, "a1"),
        0,
        "a rekey drops the old id's rows"
    );

    seed(&conn, "a2");
    conn.execute("UPDATE annotations SET removed = 'r' WHERE id = 'a2'", [])
        .unwrap();
    assert_eq!(vector_rows(&conn, "a2"), 0, "a removal drops all");

    seed(&conn, "a2");
    conn.execute("UPDATE annotations SET removed = NULL WHERE id = 'a2'", [])
        .unwrap();
    assert_eq!(vector_rows(&conn, "a2"), 0, "a restore drops all");

    seed(&conn, "a2");
    conn.execute("DELETE FROM annotations WHERE id = 'a2'", [])
        .unwrap();
    assert_eq!(vector_rows(&conn, "a2"), 0, "a delete drops all");
}
