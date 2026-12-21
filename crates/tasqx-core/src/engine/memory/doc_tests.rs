//! A doc by its id, the order of the list, and the project of a session.

use super::*;

/// #229 item 4: a malformed identifier was `bad_request` for a task
/// `ref` (`resolve_ref_value_on`) but `not_found` for a memory id — a
/// script that retries on `not_found` (transient/wrong id) and gives up
/// on `bad_request` (malformed input) got the opposite treatment
/// depending only on which entity it asked about, contradicting
/// DESIGN.md's stated exit-code-per-class contract. `notauuid` cannot be
/// a UUID, so it is the same failure as a malformed task ref.
#[test]
fn a_malformed_memory_id_is_bad_request_not_not_found() {
    let e = crate::Engine::open_in_memory().unwrap();

    let get_err = e
        .memory_get(&json!({ "id": "notauuid" }))
        .expect_err("a non-UUID id must be refused");
    assert_eq!(
        get_err.code,
        crate::ErrorCode::BadRequest,
        "shape is wrong, not merely absent: {}",
        get_err.message
    );
    assert!(
        get_err.message.contains("UUID"),
        "must say what shape was expected: {}",
        get_err.message
    );

    let rm_err = e
        .memory_remove(&json!({ "id": "notauuid" }))
        .expect_err("a non-UUID id must be refused");
    assert_eq!(
        rm_err.code,
        crate::ErrorCode::BadRequest,
        "{}",
        rm_err.message
    );

    // A well-formed but nonexistent UUID is still genuinely not_found —
    // only the SHAPE check moved, not the "no such doc" answer.
    let real_uuid = crate::clock::uuid_v7().to_string();
    let missing = e.memory_get(&json!({ "id": real_uuid })).unwrap_err();
    assert_eq!(
        missing.code,
        crate::ErrorCode::NotFound,
        "{}",
        missing.message
    );
}

/// `n` docs titled `doc {i}` with body `body {i}`, returned as ids in
/// write order — UUIDv7, so id order is write order.
fn add_docs(e: &crate::Engine, n: usize) -> Vec<String> {
    let mut ids = Vec::new();
    for i in 0..n {
        let out = e
            .memory_add(&json!({ "title": format!("doc {i}"), "body": format!("body {i}") }))
            .unwrap();
        ids.push(out["id"].as_str().unwrap().to_string());
    }
    ids
}

/// Stamp each `id` with its paired `modified` text directly — writing it
/// this way is the only way to reproduce a specific spelling without
/// racing a clock.
fn stamp_docs(e: &crate::Engine, ids: &[String], stamps: &[&str]) {
    assert_eq!(ids.len(), stamps.len());
    for (i, (id, ts)) in ids.iter().zip(stamps.iter()).enumerate() {
        let n = e
            .conn
            .execute(
                "UPDATE docs SET modified = ?1 WHERE id = ?2",
                params![ts, id],
            )
            .unwrap();
        assert_eq!(n, 1, "doc {i} must exist exactly once to be stamped");
    }
}

/// The `docs` array's `id` strings, in order.
fn listed_ids(out: &serde_json::Value) -> Vec<String> {
    out["docs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["id"].as_str().unwrap().to_string())
        .collect()
}

/// memory.list is newest-modified first, and the variable-length `modified`
/// text may not decide it (D142's defect, on docs).
///
/// `util::now` prints a jiff Timestamp whose fractional second is trimmed —
/// entirely absent on a whole second — and under SQLite's BINARY collation
/// 'Z' (0x5A) sorts above '.' and above every digit, so `...10Z` >
/// `...10.1Z` > `...10.12Z` > `...10.123Z` while each is later than the
/// last. Ordering by that text put a doc stamped on a whole second above
/// every doc written after it in the same second; the paging test in
/// tests/memory/list.rs failed once under load for exactly this reason.
#[test]
fn memory_list_orders_by_modified_instant_not_the_variable_length_text() {
    let e = crate::Engine::open_in_memory().unwrap();
    let ids = add_docs(&e, 4);

    // Chronological, and deliberately fully INVERTED in BINARY text
    // order: 'Z' beats '1', '2' and '3'.
    let stamps = [
        "2026-01-01T00:00:10Z",
        "2026-01-01T00:00:10.1Z",
        "2026-01-01T00:00:10.12Z",
        "2026-01-01T00:00:10.123Z",
    ];
    stamp_docs(&e, &ids, &stamps);

    let out = e.memory_list(&json!({})).unwrap();
    let listed = listed_ids(&out);
    let expected: Vec<String> = ids.iter().rev().cloned().collect();
    assert_eq!(
        listed, expected,
        "the newest-modified doc must come first regardless of how its stamp's text sorts"
    );

    let page = e.memory_list(&json!({ "limit": 1 })).unwrap();
    let page_ids = listed_ids(&page);
    assert_eq!(
        page_ids,
        vec![ids[3].clone()],
        "the first page must hold the doc modified last, not the whole-second one"
    );
}

/// memory.list is newest-MODIFIED first, not newest-created (D115 #133,
/// D144): a `memory.update` moves a doc to the top even though its UUIDv7
/// id stays where it was minted. Ordering by `id` alone would read as
/// correct on every fresh store and only lie once a doc is edited.
#[test]
fn memory_list_puts_an_updated_doc_first_even_though_its_id_is_the_oldest() {
    let e = crate::Engine::open_in_memory().unwrap();
    let ids = add_docs(&e, 3);

    // Strictly increasing, and in write order, so the baseline (before
    // the update below) is unambiguous regardless of how fast the
    // machine that runs this test is.
    let stamps = [
        "2026-01-01T00:00:10Z",
        "2026-01-01T00:00:11Z",
        "2026-01-01T00:00:12Z",
    ];
    stamp_docs(&e, &ids, &stamps);

    // Update the OLDEST id (doc 0) — memory.update sets util::now(),
    // which is later than the crafted stamps, but this pins it
    // explicitly so the test does not depend on the wall clock.
    e.memory_update(&json!({ "id": ids[0], "body": "edited" }))
        .unwrap();
    stamp_docs(&e, &ids[..1], &["2026-01-01T00:00:13Z"]);

    let out = e.memory_list(&json!({})).unwrap();
    let listed = listed_ids(&out);
    assert_eq!(
        listed,
        vec![ids[0].clone(), ids[2].clone(), ids[1].clone()],
        "the edited doc surfaces first; the rest stay newest-modified first"
    );

    let page = e.memory_list(&json!({ "limit": 1 })).unwrap();
    let page_ids = listed_ids(&page);
    assert_eq!(page_ids, vec![ids[0].clone()]);
}

/// PR #48 review: `session_rulings` must not trust a default naming a
/// project the non-archived set no longer contains. `project.archive`
/// clears a default it owns (D22) and the storage-open repair fixes a
/// stale one, so reaching this state needs writing `config` directly —
/// the way a store predating either safeguard would carry it.
#[test]
fn session_rulings_ignores_a_default_project_that_no_longer_exists() {
    let e = crate::Engine::open_in_memory().unwrap();
    e.project_create(&json!({ "name": "alpha" })).unwrap();
    e.memory_add(&json!({
        "title": "alpha rule", "body": "scoped", "project": "alpha", "standing": true
    }))
    .unwrap();
    e.project_archive(&json!({ "name": "alpha" })).unwrap();
    e.conn
        .execute(
            "INSERT INTO config (key, value) VALUES ('default_project', 'alpha') \
             ON CONFLICT(key) DO UPDATE SET value = 'alpha'",
            [],
        )
        .unwrap();

    let r = e.session_rulings(None).unwrap();
    assert!(r.project.is_none(), "stale default must not be trusted");
    assert!(r.standing.is_empty());
    // The cheap lookup the @working addendum uses agrees (D235).
    assert!(e.session_project(None).unwrap().is_none());
}
