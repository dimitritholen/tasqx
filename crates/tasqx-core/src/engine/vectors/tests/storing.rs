//! What a search embeds and stores, and what it never does twice.

use std::collections::HashMap;

use rusqlite::{params, Connection};
use serde_json::json;

use super::super::embedding::scan_missing;
use super::super::rank::Kind;
use super::fixtures::{
    add_doc, add_note, add_task, finds, found, id, rows, Scratch, GIRAFFE, VOLCANO,
};
use crate::embed::{self, MODEL_ID};
use crate::Engine;

#[test]
fn a_search_embeds_what_has_no_row_and_a_second_search_writes_nothing() {
    let e = Engine::open_in_memory().unwrap();
    let doc = add_doc(&e, "Wildlife", GIRAFFE);
    let task = add_task(&e, "field trip");
    let note = add_note(&e, &task, VOLCANO);
    assert_eq!(rows(&e.conn, &doc), 0, "an insert stores no vector");

    assert_eq!(finds(&e, GIRAFFE), [(Kind::Doc, doc.clone())]);
    assert!(rows(&e.conn, &doc) >= 1, "the doc's chunks are stored");
    assert_eq!(rows(&e.conn, &note), 1, "a short note is one chunk");

    let used: i64 = e
        .conn
        .query_row(
            "SELECT last_used FROM memory_vector_models WHERE model = ?1",
            params![MODEL_ID],
            |r| r.get(0),
        )
        .expect("the search recorded its model");
    assert!(crate::clock::now().as_second() - used < 60);

    let before = e.conn.total_changes();
    assert_eq!(finds(&e, VOLCANO), [(Kind::Annotation, note)]);
    assert_eq!(
        e.conn.total_changes(),
        before,
        "nothing is embedded or written twice"
    );
}

/// #838 review: the model's record is refreshed when the day changes OR
/// memory has moved 500 generations since, so a store busy within one day
/// still shows the model as in use by memory's own clock.
#[test]
fn the_model_record_follows_the_generation_as_well_as_the_day() {
    let s = Scratch::new("touch-gen");
    let e = Engine::open(&s.db()).unwrap();
    add_doc(&e, "Wildlife", GIRAFFE);
    finds(&e, GIRAFFE);
    let recorded = |c: &Connection| -> i64 {
        c.query_row(
            "SELECT last_used_generation FROM memory_vector_models WHERE model = ?1",
            params![MODEL_ID],
            |r| r.get(0),
        )
        .unwrap()
    };
    let first = recorded(&e.conn);
    let other = Connection::open(s.db()).unwrap();
    other
        .execute("UPDATE memory_generation SET gen = gen + 499", [])
        .unwrap();
    finds(&e, GIRAFFE);
    assert_eq!(recorded(&e.conn), first, "499 changes: not yet");
    other
        .execute("UPDATE memory_generation SET gen = gen + 1", [])
        .unwrap();
    finds(&e, GIRAFFE);
    assert_eq!(recorded(&e.conn), first + 500, "500: recorded again");
}

#[test]
fn text_with_no_known_token_is_stored_once_as_a_sentinel() {
    assert!(
        embed::embed("🙂🙂").is_none(),
        "precondition: no known token"
    );
    let e = Engine::open_in_memory().unwrap();
    let doc = add_doc(&e, "🙂", "🙂🙂");
    let task = add_task(&e, "t");
    let note = add_note(&e, &task, "🙂🙂");
    assert!(finds(&e, GIRAFFE).is_empty());
    for owner in [&doc, &note] {
        let (chunk, vec): (i64, Option<Vec<u8>>) = e
            .conn
            .query_row(
                "SELECT chunk, vec FROM memory_vectors WHERE owner_id = ?1",
                params![owner],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!((chunk, vec), (-1, None), "one sentinel row for {owner}");
    }
    let before = e.conn.total_changes();
    // A different engine on the same store would also skip them: the scan
    // itself no longer lists them.
    assert!(scan_missing(&e.conn, true, &mut HashMap::new())
        .unwrap()
        .0
        .is_empty());
    finds(&e, VOLCANO);
    assert_eq!(e.conn.total_changes(), before, "never re-embedded");
}

#[test]
fn a_removed_or_empty_note_is_not_embedded() {
    let e = Engine::open_in_memory().unwrap();
    let task = add_task(&e, "t");
    let note = add_note(&e, &task, GIRAFFE);
    e.annotation_remove(&json!({ "ref": task, "annotation_id": note }))
        .unwrap();
    assert!(finds(&e, GIRAFFE).is_empty());
    assert_eq!(rows(&e.conn, &note), 0, "no row, not even a sentinel");
}

/// Another model's rows are never read, and never deleted by a search or
/// by an open while that model is in use: a CLI and an MCP server built
/// with different models share a store without deleting each other's work.
/// Once the other model has not searched for over seven days, open sweeps
/// it.
#[test]
fn another_model_s_rows_are_ignored_and_swept_only_once_unused() {
    let s = Scratch::new("model");
    let e = Engine::open(&s.db()).unwrap();
    let doc = add_doc(&e, "Geology", VOLCANO);
    // A row under another model that would match GIRAFFE exactly.
    let giraffe = embed::quantize(&embed::embed(GIRAFFE).unwrap());
    let now = crate::clock::now().as_second();
    e.conn
        .execute(
            "INSERT INTO memory_vectors (kind, owner_id, model, chunk, vec) \
             VALUES ('doc', ?1, 'another-model', 0, ?2)",
            params![doc, &giraffe[..]],
        )
        .unwrap();
    e.conn
        .execute(
            "INSERT INTO memory_vector_models (model, last_used) VALUES ('another-model', ?1)",
            params![now],
        )
        .unwrap();
    assert!(finds(&e, GIRAFFE).is_empty(), "another model is never read");
    assert!(
        found(&e, VOLCANO, Kind::Doc, &doc),
        "and does not count as ours"
    );
    let others = |c: &Connection| -> i64 {
        c.query_row(
            "SELECT COUNT(*) FROM memory_vectors WHERE model = 'another-model'",
            [],
            |r| r.get(0),
        )
        .unwrap()
    };
    assert_eq!(others(&e.conn), 1, "a search deletes nobody's rows");
    drop(e);
    for _ in 0..2 {
        let reopened = Engine::open(&s.db()).unwrap();
        assert_eq!(
            others(&reopened.conn),
            1,
            "nor does an open, while it is in use"
        );
    }
    let e = Engine::open(&s.db()).unwrap();
    e.conn
        .execute(
            "UPDATE memory_vector_models SET last_used = ?1 WHERE model = 'another-model'",
            params![now - 8 * 24 * 3600],
        )
        .unwrap();
    // And a thousand memory changes behind: both clocks agree (#838).
    e.conn
        .execute("UPDATE memory_generation SET gen = gen + 1000", [])
        .unwrap();
    drop(e);
    let reopened = Engine::open(&s.db()).unwrap();
    assert_eq!(others(&reopened.conn), 0, "unused for eight days: swept");
    assert!(rows(&reopened.conn, &doc) >= 1, "and ours kept");
}

/// #838 adversarial review: `task.brief` reads inside its own snapshot. It
/// reconciles first, so the vectors are stored, and inside the snapshot it
/// answers from the warm copy rather than reloading and re-embedding.
#[test]
fn a_brief_stores_the_vectors_and_stays_warm() {
    let s = Scratch::new("brief");
    let e = Engine::open(&s.db()).unwrap();
    let d = add_doc(&e, "Giraffes", GIRAFFE);
    e.task_add(&json!({ "title": "giraffes on the savanna" }))
        .unwrap();
    e.task_brief(&json!({ "ref": 1 })).unwrap();
    assert!(
        rows(&e.conn, &d) >= 1,
        "the brief's reconcile stored the vectors"
    );
    let (loads, embedded) = {
        let c = e.vectors.borrow();
        (c.loads, c.embedded)
    };
    for _ in 0..3 {
        e.task_brief(&json!({ "ref": 1 })).unwrap();
    }
    let c = e.vectors.borrow();
    assert_eq!(c.loads, loads, "no reload");
    assert_eq!(c.embedded, embedded, "nothing embedded again");
    assert!(c.key.is_some(), "the warm copy was kept");
}

/// D237: `memory.add` stores the new doc's vectors with it, so the next add
/// compares against it at once, and a search afterwards finds both docs
/// from those stored rows without embedding either again.
#[test]
fn a_doc_s_vectors_stored_at_add_serve_the_next_add_and_the_next_search() {
    let e = Engine::open_in_memory().unwrap();
    let a = id(&e
        .memory_add(&json!({ "title": "Wildlife", "body": GIRAFFE }))
        .unwrap());
    assert!(rows(&e.conn, &a) >= 1, "stored at add");
    let again = e
        .memory_add(&json!({ "title": "Wildlife", "body": GIRAFFE }))
        .unwrap();
    assert_eq!(again["similar"][0]["id"], a.as_str(), "{again}");
    let before = e.vectors.borrow().embedded;
    let hits = finds(&e, GIRAFFE);
    assert!(hits.contains(&(Kind::Doc, a.clone())), "{hits:?}");
    assert!(hits.contains(&(Kind::Doc, id(&again))), "{hits:?}");
    assert_eq!(
        e.vectors.borrow().embedded,
        before,
        "nothing embedded again"
    );
}

/// D237: the vectors `memory.add` stores record their model as used, as a
/// search's write does, so the sweep of unused models leaves them alone.
#[test]
fn a_doc_added_records_its_model_as_used() {
    let e = Engine::open_in_memory().unwrap();
    e.memory_add(&json!({ "title": "Wildlife", "body": GIRAFFE }))
        .unwrap();
    let models: Vec<String> = e
        .conn
        .prepare("SELECT model FROM memory_vector_models")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(models, [MODEL_ID]);
}
