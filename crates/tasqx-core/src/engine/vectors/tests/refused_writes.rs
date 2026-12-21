//! Races, held locks, open transactions and read-only stores: a search answers
//! through all of them.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use rusqlite::{params, Connection};
use serde_json::json;

use super::super::embedding::scan_missing;
use super::super::persist::persist;
use super::super::rank::Kind;
use super::fixtures::{
    add_doc, add_note, add_task, finds, found, moved, rows, Scratch, GIRAFFE, ORCHARD, VOLCANO,
};
use crate::Engine;

/// The race D196 closes: this engine reads v1 and embeds it, another
/// connection commits v2, and only then does this one write. The guard
/// finds the text changed and inserts nothing, so no vector describes text
/// the row no longer holds, and the next search embeds v2.
#[test]
fn a_write_that_lost_a_race_with_an_edit_stores_nothing() {
    let s = Scratch::new("race");
    let a = Engine::open(&s.db()).unwrap();
    let b = Engine::open(&s.db()).unwrap();
    let doc = add_doc(&a, "Notes", GIRAFFE);
    let task = add_task(&a, "t");
    let note = add_note(&a, &task, GIRAFFE);

    let pending = scan_missing(&a.conn, true, &mut HashMap::new()).unwrap().0;
    assert_eq!(pending.len(), 2, "both read at v1");
    b.memory_update(&json!({ "id": doc, "body": VOLCANO }))
        .unwrap();
    b.annotation_update(&json!({ "ref": task, "annotation_id": note, "body": VOLCANO }))
        .unwrap();

    assert_eq!(
        persist(&a.conn, &pending, None, &Default::default()).unwrap(),
        0,
        "the guard refused both"
    );
    assert_eq!(rows(&a.conn, &doc), 0, "no v1 vector for the doc");
    assert_eq!(rows(&a.conn, &note), 0, "no v1 vector for the note");

    moved(&a, Kind::Doc, &doc, GIRAFFE, VOLCANO);
    moved(&a, Kind::Annotation, &note, GIRAFFE, VOLCANO);
    assert!(
        rows(&a.conn, &doc) >= 1 && rows(&a.conn, &note) == 1,
        "v2 stored"
    );
}

/// The same race for a note removed in between: the guard's
/// `removed IS NULL` refuses it.
#[test]
fn a_note_removed_between_read_and_write_stores_nothing() {
    let s = Scratch::new("race-rm");
    let a = Engine::open(&s.db()).unwrap();
    let b = Engine::open(&s.db()).unwrap();
    let task = add_task(&a, "t");
    let note = add_note(&a, &task, GIRAFFE);
    let pending = scan_missing(&a.conn, true, &mut HashMap::new()).unwrap().0;
    b.annotation_remove(&json!({ "ref": task, "annotation_id": note }))
        .unwrap();
    assert_eq!(
        persist(&a.conn, &pending, None, &Default::default()).unwrap(),
        0
    );
    assert_eq!(rows(&a.conn, &note), 0);
    assert!(!found(&a, GIRAFFE, Kind::Annotation, &note));
}

/// Three docs on a file store, and a second connection to it.
fn three_docs(s: &Scratch) -> (Engine, Connection, [String; 3]) {
    let a = Engine::open(&s.db()).unwrap();
    let docs = [
        add_doc(&a, "One", GIRAFFE),
        add_doc(&a, "Two", GIRAFFE),
        add_doc(&a, "Three", GIRAFFE),
    ];
    (a, Connection::open(s.db()).unwrap(), docs)
}

/// Another writer changes memory while this engine embeds: the search
/// answers from the snapshot it read, what it embedded is written (the
/// guard refuses only the changed entry), and the next search embeds the
/// one change instead of everything again.
#[test]
fn a_change_during_the_scan_does_not_throw_the_embedding_away() {
    let s = Scratch::new("mid-scan");
    let (a, b, docs) = three_docs(&s);
    let first = docs[0].clone();
    let mut fired = false;
    a.vectors.borrow_mut().after_scan = Some(Box::new(move || {
        if !std::mem::replace(&mut fired, true) {
            b.execute(
                "UPDATE docs SET search_body = ?1 WHERE id = ?2",
                params![VOLCANO, first],
            )
            .unwrap();
        }
    }));
    let hits = finds(&a, GIRAFFE);
    assert!(hits.contains(&(Kind::Doc, docs[1].clone())), "{hits:?}");
    assert_eq!(
        rows(&a.conn, &docs[0]),
        0,
        "the changed entry's guard refused it"
    );
    assert!(rows(&a.conn, &docs[1]) >= 1 && rows(&a.conn, &docs[2]) >= 1);
    assert_eq!(a.vectors.borrow().embedded, 3);
    let hits = finds(&a, GIRAFFE);
    assert!(
        !hits.contains(&(Kind::Doc, docs[0].clone())),
        "it holds the volcano now"
    );
    for d in &docs {
        assert!(rows(&a.conn, d) >= 1, "{d} stored");
    }
    assert_eq!(a.vectors.borrow().embedded, 4, "three, then the one change");
}

/// #838 adversarial review: writers bumping the generation on every search
/// used to exhaust the retries and answer with no semantic hits at all. A
/// reconcile reads one consistent snapshot, so a search always answers.
#[test]
fn a_writer_that_never_stops_does_not_silence_meaning() {
    let s = Scratch::new("no-settle");
    let (a, b, docs) = three_docs(&s);
    let first = docs[0].clone();
    let mut n = 0;
    a.vectors.borrow_mut().after_scan = Some(Box::new(move || {
        n += 1;
        b.execute(
            "UPDATE docs SET title = ?1 WHERE id = ?2",
            params![format!("One {n}"), first],
        )
        .unwrap();
    }));
    for round in 0..5 {
        assert!(
            found(&a, GIRAFFE, Kind::Doc, &docs[1]),
            "round {round}: meaning answered"
        );
    }
    assert!(rows(&a.conn, &docs[1]) >= 1 && rows(&a.conn, &docs[2]) >= 1);
}

/// A search inside a transaction that is then rolled back: another commit
/// can bring the generation back to the value that search saw (ABA), so a
/// copy read inside a transaction is never kept under a key.
#[test]
fn a_rolled_back_search_is_not_remembered() {
    let s = Scratch::new("aba");
    let a = Engine::open(&s.db()).unwrap();
    let b = Engine::open(&s.db()).unwrap();
    let doc = add_doc(&a, "Notes", GIRAFFE);
    assert!(found(&a, GIRAFFE, Kind::Doc, &doc));
    a.conn.execute_batch("BEGIN").unwrap();
    a.conn
        .execute(
            "UPDATE docs SET search_body = ?1 WHERE id = ?2",
            params![VOLCANO, doc],
        )
        .unwrap();
    assert!(
        found(&a, VOLCANO, Kind::Doc, &doc),
        "sees its own transaction"
    );
    a.conn.execute_batch("ROLLBACK").unwrap();
    add_doc(&b, "Other", ORCHARD); // the generation is where the rollback left it
    assert!(
        found(&a, GIRAFFE, Kind::Doc, &doc),
        "the rolled-back text is gone"
    );
    assert!(!found(&a, VOLCANO, Kind::Doc, &doc));
}

/// A read-only store keeps the vectors it computed, and nothing else: no
/// copy of the texts waiting for a write that can never happen, and no
/// second embedding on the next search.
#[test]
fn a_read_only_store_keeps_vectors_but_no_pending_writes() {
    let s = Scratch::new("ro-pending");
    let doc = {
        let w = Engine::open(&s.db()).unwrap();
        add_doc(&w, "Wildlife", GIRAFFE)
    };
    let r = Engine::open_read_only(&s.db()).unwrap();
    assert!(found(&r, GIRAFFE, Kind::Doc, &doc));
    assert!(r.vectors.borrow().unpersisted.is_empty());
    let embedded = r.vectors.borrow().embedded;
    assert!(found(&r, GIRAFFE, Kind::Doc, &doc));
    assert_eq!(r.vectors.borrow().embedded, embedded, "not embedded twice");
    assert_eq!(r.vectors.borrow().touched, None, "no last-used bookkeeping");
}

/// A busy timeout the guard could not put back is put back on the next
/// search, before anything is written.
#[test]
fn a_lost_busy_timeout_is_restored_on_the_next_search() {
    let e = Engine::open_in_memory().unwrap();
    add_doc(&e, "Wildlife", GIRAFFE);
    e.conn.busy_timeout(Duration::ZERO).unwrap();
    e.vectors
        .borrow()
        .lost_timeout
        .set(Some(Duration::from_millis(3000)));
    finds(&e, GIRAFFE);
    let timeout: i64 = e
        .conn
        .pragma_query_value(None, "busy_timeout", |r| r.get(0))
        .unwrap();
    assert_eq!(timeout, 3000);
    assert_eq!(e.vectors.borrow().lost_timeout.get(), None);
}

/// Another writer holds the lock: the search does not wait out the busy
/// timeout, still answers from vectors it computed for the call, stores
/// nothing, and leaves the connection's timeout as it found it.
#[test]
fn a_held_write_lock_neither_blocks_nor_breaks_a_search() {
    let s = Scratch::new("busy");
    let a = Engine::open(&s.db()).unwrap();
    let doc = add_doc(&a, "Wildlife", GIRAFFE);
    let holder = Connection::open(s.db()).unwrap();
    holder.execute_batch("BEGIN IMMEDIATE").unwrap();

    let started = Instant::now();
    assert!(found(&a, GIRAFFE, Kind::Doc, &doc), "answered from memory");
    assert!(
        started.elapsed() < Duration::from_millis(1500),
        "did not wait on the lock: {:?}",
        started.elapsed()
    );
    let timeout: i64 = a
        .conn
        .pragma_query_value(None, "busy_timeout", |r| r.get(0))
        .unwrap();
    assert_eq!(timeout, 3000, "the busy timeout is restored");
    assert_eq!(rows(&holder, &doc), 0, "nothing stored under the lock");

    let embedded = a.vectors.borrow().embedded;
    assert!(found(&a, GIRAFFE, Kind::Doc, &doc), "still answered");
    assert_eq!(
        a.vectors.borrow().embedded,
        embedded,
        "a second search under the lock embeds nothing again"
    );

    holder.execute_batch("ROLLBACK").unwrap();
    assert!(found(&a, GIRAFFE, Kind::Doc, &doc));
    assert!(rows(&a.conn, &doc) >= 1, "stored once the lock is free");
    assert_eq!(a.vectors.borrow().embedded, embedded, "from what it kept");
}

/// #838 review: what a reconcile embedded but could not store survives a
/// generation that moves under a held lock, so a busy writer costs the
/// changed entry alone, not everything again.
#[test]
fn unstored_embeddings_survive_a_moving_generation() {
    let s = Scratch::new("busy-moving");
    let (a, holder, docs) = three_docs(&s);
    holder.execute_batch("BEGIN IMMEDIATE").unwrap();
    assert!(found(&a, GIRAFFE, Kind::Doc, &docs[1]));
    assert_eq!(a.vectors.borrow().embedded, 3);
    holder
        .execute(
            "UPDATE docs SET search_body = ?1 WHERE id = ?2",
            params![VOLCANO, docs[0]],
        )
        .unwrap();
    holder.execute_batch("COMMIT; BEGIN IMMEDIATE").unwrap();
    assert!(found(&a, GIRAFFE, Kind::Doc, &docs[1]));
    assert_eq!(
        a.vectors.borrow().embedded,
        4,
        "only the changed entry was embedded again"
    );
    holder.execute_batch("ROLLBACK").unwrap();
    assert!(found(&a, GIRAFFE, Kind::Doc, &docs[1]));
    for d in &docs {
        assert!(rows(&a.conn, d) >= 1, "{d} stored once the lock is free");
    }
    assert_eq!(a.vectors.borrow().embedded, 4);
}

/// #838 review: a search inside a caller's transaction reuses what was
/// embedded and not yet stored, so it embeds only what changed.
#[test]
fn a_search_in_a_transaction_reuses_unstored_embeddings() {
    let s = Scratch::new("tx-reuse");
    let (a, holder, docs) = three_docs(&s);
    holder.execute_batch("BEGIN IMMEDIATE").unwrap();
    assert!(found(&a, GIRAFFE, Kind::Doc, &docs[1]));
    assert_eq!(a.vectors.borrow().embedded, 3);
    holder
        .execute(
            "UPDATE docs SET search_body = ?1 WHERE id = ?2",
            params![VOLCANO, docs[0]],
        )
        .unwrap();
    holder.execute_batch("COMMIT").unwrap();
    a.conn.execute_batch("BEGIN").unwrap();
    assert!(found(&a, GIRAFFE, Kind::Doc, &docs[1]));
    a.conn.execute_batch("ROLLBACK").unwrap();
    assert_eq!(a.vectors.borrow().embedded, 4, "only the changed entry");
}

#[test]
fn a_read_only_store_still_answers() {
    let s = Scratch::new("ro");
    let (doc, note) = {
        let w = Engine::open(&s.db()).unwrap();
        let doc = add_doc(&w, "Wildlife", GIRAFFE);
        let task = add_task(&w, "t");
        (doc, add_note(&w, &task, VOLCANO))
    };
    let r = Engine::open_read_only(&s.db()).unwrap();
    assert!(found(&r, GIRAFFE, Kind::Doc, &doc));
    assert!(found(&r, VOLCANO, Kind::Annotation, &note));
    assert_eq!(rows(&r.conn, &doc), 0, "nothing written");
    // Twice: the cache is not marked complete by what it could not store.
    assert!(found(&r, GIRAFFE, Kind::Doc, &doc));
}

/// A read-only open runs no migration, so a store an older binary wrote
/// has no `memory_vectors` at all. Search still works, from memory.
#[test]
fn a_read_only_store_without_the_table_still_answers() {
    let s = Scratch::new("ro-legacy");
    let doc = {
        let w = Engine::open(&s.db()).unwrap();
        let doc = add_doc(&w, "Wildlife", GIRAFFE);
        w.conn
            .execute_batch(
                "DROP TRIGGER memory_vectors_docs_au; DROP TRIGGER memory_vectors_docs_ad; \
                 DROP TRIGGER memory_vectors_annotations_au; \
                 DROP TRIGGER memory_vectors_annotations_ad; DROP TABLE memory_vectors;",
            )
            .unwrap();
        doc
    };
    let r = Engine::open_read_only(&s.db()).unwrap();
    assert!(found(&r, GIRAFFE, Kind::Doc, &doc));
}

/// A search from inside a transaction the caller owns stores nothing and
/// does not disturb the transaction.
#[test]
fn a_search_inside_an_open_transaction_does_not_write() {
    let e = Engine::open_in_memory().unwrap();
    let doc = add_doc(&e, "Wildlife", GIRAFFE);
    e.conn.execute_batch("BEGIN").unwrap();
    assert!(found(&e, GIRAFFE, Kind::Doc, &doc));
    assert!(!e.conn.is_autocommit(), "still the caller's transaction");
    assert_eq!(rows(&e.conn, &doc), 0);
    e.conn.execute_batch("COMMIT").unwrap();
}

/// Opening one store from many processes at once: the vector migration
/// takes the write lock for its checks and its DDL together, so no open
/// fails on another's half-done work.
#[test]
fn concurrent_opens_of_one_store_all_succeed() {
    for round in 0..3 {
        let s = Scratch::new(&format!("open-{round}"));
        // The store exists: the first-ever open of a new file switches it to
        // WAL, which is not what this test is about.
        let e = Engine::open(&s.db()).unwrap();
        if round > 0 {
            // A store that predates the index. Such a store also predates
            // the schema stamp, so it reads 0 (#12) and every opener finds
            // it unstamped; the first to take the write lock upgrades it and
            // the rest find the stamp under the lock (D308).
            e.conn
                .execute_batch(
                    "DROP TRIGGER memory_vectors_docs_au; DROP TABLE memory_vectors; \
                     DROP TABLE memory_vector_models; PRAGMA user_version = 0;",
                )
                .unwrap();
        }
        drop(e);
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(8));
        let handles: Vec<_> = (0..8)
            .map(|_| {
                let (db, barrier) = (s.db(), barrier.clone());
                std::thread::spawn(move || {
                    barrier.wait();
                    Engine::open(&db).map(|_| ())
                })
            })
            .collect();
        for h in handles {
            h.join().unwrap().expect("every concurrent open succeeds");
        }
    }
}
