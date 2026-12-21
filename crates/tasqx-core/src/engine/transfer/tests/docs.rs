//! Memory docs: the `_rev` guard, repeated sources and stamps.

use super::*;

/// #84: the doc-branch counterpart to the test in `rev_guard`. Restoring an OLDER
/// export over a store whose doc has since been edited used to silently
/// roll the doc's title, body and `rev` back to the stale snapshot — the
/// upsert wrote `rev=excluded.rev` with no rewind guard, reopening the
/// stale-`expected_rev` clobber D143 closed for `memory.import`. This
/// pins that a stale doc payload is refused by name instead, and that
/// the refusal writes NOTHING — the doc survives exactly as it was.
#[test]
fn store_import_refuses_a_stale_doc_rev_that_would_roll_back_its_body() {
    let e = Engine::open_in_memory().expect("open");
    let added = e
        .memory_add(&json!({ "title": "note", "body": "original text" }))
        .expect("add");
    let id = added["id"].as_str().expect("id").to_string();

    // The "monday" backup: rev 0 (just added).
    let monday = e.store_export(&json!({})).expect("export");
    assert_eq!(monday["docs"][0]["_rev"], json!(0), "{monday}");

    // Two edits happen, each bumping `rev` past what the backup carries.
    e.memory_update(&json!({ "id": id, "body": "edit one" }))
        .expect("update");
    e.memory_update(&json!({ "id": id, "body": "edit two" }))
        .expect("update");
    let live = e.store_export(&json!({})).expect("export");
    assert_eq!(live["docs"][0]["_rev"], json!(2), "{live}");
    assert_eq!(live["docs"][0]["body"], json!("edit two"), "{live}");

    // Restoring the older backup must be refused, not silently applied.
    let err = e
        .store_import(&monday)
        .expect_err("an older doc _rev must not overwrite a newer one");
    assert_eq!(err.code, ErrorCode::Conflict, "{}", err.message);
    for needle in ["_rev 0", "_rev 2"] {
        assert!(err.message.contains(needle), "{}: {}", needle, err.message);
    }

    // The refusal wrote NOTHING: the doc's body and rev are exactly as
    // they were.
    let after = e.store_export(&json!({})).expect("export");
    assert_eq!(after, live, "a refused import must not touch the store");
}

/// #84: an import at the SAME rev (re-importing a store's own export,
/// D12) or a HIGHER one (a merge-target export carrying more edits than
/// this store has seen) must still apply — the guard above only refuses
/// a rev that would go BACKWARDS.
#[test]
fn store_import_still_accepts_a_doc_at_the_same_or_a_higher_rev() {
    let e = Engine::open_in_memory().expect("open");
    let added = e
        .memory_add(&json!({ "title": "note", "body": "v1" }))
        .expect("add");
    let id = added["id"].as_str().expect("id").to_string();

    // Same rev: re-importing a store's own export is a no-op, D12's
    // round trip.
    let doc = e.store_export(&json!({})).expect("export");
    e.store_import(&doc)
        .expect("an import at the same rev must still apply");
    assert_eq!(
        e.store_export(&json!({})).expect("export"),
        doc,
        "export -> import -> export stays identity"
    );

    // Higher rev: a payload naming the SAME doc at a rev ahead of what
    // is stored (the merge-target case: it came from a branch of this
    // same store that has since moved on) must apply too, updating the
    // row in place.
    let ahead = json!({
        "tasks": [],
        "docs": [{ "id": id, "title": "note", "body": "v2", "_rev": 5 }],
    });
    e.store_import(&ahead)
        .expect("an import at a higher rev must still apply");
    let after = e.store_export(&json!({})).expect("export");
    assert_eq!(after["docs"][0]["_rev"], json!(5), "{after}");
    assert_eq!(after["docs"][0]["body"], json!("v2"), "{after}");
}

/// #800(a): a source names one doc (D174) — a payload `docs` array
/// naming it twice used to insert the first entry and merge the second
/// onto it (D183), so the document imported order-dependently. Refused
/// whole, the same rule `memory.import` already enforces for its own
/// `docs` array.
#[test]
fn store_import_refuses_a_duplicate_source_within_one_payload() {
    let e = Engine::open_in_memory().expect("open");
    let before = e.store_export(&json!({})).expect("export")["docs"]
        .as_array()
        .expect("docs")
        .len();

    let err = e
        .store_import(&json!({
            "tasks": [],
            "docs": [
                {
                    "id": "0193aaaa-0000-7000-8000-0000000000f1",
                    "source": "docs/a.md",
                    "title": "first",
                    "body": "v1",
                },
                {
                    "id": "0193aaaa-0000-7000-8000-0000000000f2",
                    "source": "docs/a.md",
                    "title": "second",
                    "body": "v2",
                },
            ],
        }))
        .expect_err("one source names one doc, so a payload cannot state it twice");
    assert_eq!(err.code, ErrorCode::BadRequest, "{}", err.message);
    assert!(
        err.message.contains("docs/a.md"),
        "the refusal must name the duplicated source: {}",
        err.message
    );
    assert_eq!(
        e.store_export(&json!({})).expect("export")["docs"]
            .as_array()
            .expect("docs")
            .len(),
        before,
        "a refused import writes nothing at all"
    );
}

/// #801(a): the precheck above reports a duplicated source once even
/// when the payload repeats it MORE than twice, and names every
/// duplicated source in the payload, in first-seen order — the
/// `reported` set stops the naive `twice.contains()` scan from turning
/// three-or-more repeats into a per-repeat linear search.
#[test]
fn store_import_reports_every_duplicate_source_once_in_first_seen_order() {
    let e = Engine::open_in_memory().expect("open");
    let mk = |n: usize, source: &str| {
        json!({
            "id": format!("0193aaaa-0000-7000-8000-{n:012}"),
            "source": source,
            "title": "note",
            "body": "v",
        })
    };
    let err = e
        .store_import(&json!({
            "tasks": [],
            "docs": [
                mk(1, "docs/a.md"),
                mk(2, "docs/b.md"),
                mk(3, "docs/c.md"),
                mk(4, "docs/a.md"),
                mk(5, "docs/b.md"),
                mk(6, "docs/c.md"),
                mk(7, "docs/a.md"),
                mk(8, "docs/b.md"),
                mk(9, "docs/c.md"),
            ],
        }))
        .expect_err("a payload naming three sources three times each must be refused");
    assert_eq!(err.code, ErrorCode::BadRequest, "{}", err.message);
    assert_eq!(
        err.message,
        "store.import names the same source more than once: docs/a.md, docs/b.md, \
         docs/c.md — a source names one doc (D174), so send each file once",
        "each duplicated source names once, in first-seen order"
    );
}

/// A payload doc the store ALREADY holds under the SAME id is untouched by
/// D183 — it is not a second holder of anything, so #84's rewind guard is
/// still the rule that decides it.
#[test]
fn store_import_same_id_doc_still_goes_through_the_rev_guard() {
    const ID: &str = "0193aaaa-0000-7000-8000-0000000000a4";
    let e = Engine::open_in_memory().expect("open");
    e.store_import(&json!({
        "tasks": [],
        "docs": [{
            "id": ID,
            "source": "docs/a.md",
            "title": "note",
            "body": "v2",
            "modified": "2026-09-01T00:00:00Z",
            "_rev": 2,
        }],
    }))
    .expect("seed");

    let err = e
        .store_import(&json!({
            "tasks": [],
            "docs": [{
                "id": ID,
                "source": "docs/a.md",
                "title": "note",
                "body": "v1",
                "modified": "2026-09-09T00:00:00Z",
                "_rev": 1,
            }],
        }))
        .expect_err("a stale _rev on the doc's OWN id is still a conflict");
    assert_eq!(err.code, ErrorCode::Conflict, "{}", err.message);
    assert_eq!(
        e.store_export(&json!({})).expect("export")["docs"][0]["body"],
        json!("v2"),
        "the refusal wrote nothing"
    );
}

/// D243: a merge of a doc this store holds under the SAME id lets the
/// later `modified` decide, never `_rev` — the two stores minted their
/// counters independently (D185's reasoning, one table over). Seeds the
/// store at `_rev` 22 and merges a payload copy onto it.
fn merge_same_id_doc(payload_rev: i64, payload_modified: &str) -> (Engine, Value) {
    const ID: &str = "0193aaaa-0000-7000-8000-0000000000a6";
    let e = Engine::open_in_memory().expect("open");
    e.store_import(&json!({
        "tasks": [],
        "docs": [{
            "id": ID,
            "source": "docs/a.md",
            "title": "this store's title",
            "body": "this store's body",
            "modified": "2026-09-02T00:00:00Z",
            "_rev": 22,
        }],
    }))
    .expect("seed");
    let before = e.store_export(&json!({})).expect("export");
    let r = e
        .store_import(&json!({
            "merge": true,
            "tasks": [],
            "docs": [{
                "id": ID,
                "source": "docs/a.md",
                "title": "the other store's title",
                "body": "the other store's body",
                "modified": payload_modified,
                "_rev": payload_rev,
            }],
        }))
        .expect("a merge never refuses a doc over its `_rev`");
    assert_eq!(
        r["docs_merged"],
        json!([]),
        "one id is not two identities: {r}"
    );
    (e, before)
}

#[test]
fn store_import_merge_takes_a_later_same_id_doc_despite_a_lower_rev() {
    let (e, _) = merge_same_id_doc(21, "2026-09-03T00:00:00Z");
    let doc = &e.store_export(&json!({})).expect("export")["docs"][0];
    assert_eq!(doc["body"], json!("the other store's body"), "{doc}");
    assert_eq!(doc["title"], json!("the other store's title"), "{doc}");
    assert_eq!(
        doc["_rev"],
        json!(23),
        "the kept row's own counter, one past where it stood (D143): {doc}"
    );
}

#[test]
fn store_import_merge_keeps_a_newer_same_id_doc_against_a_higher_rev() {
    let (e, before) = merge_same_id_doc(99, "2026-09-01T00:00:00Z");
    assert_eq!(
        e.store_export(&json!({})).expect("export"),
        before,
        "an older payload must not overwrite a newer local edit, whatever its `_rev`"
    );
}

#[test]
fn store_import_merge_keeps_the_stored_same_id_doc_on_a_modified_tie() {
    let (e, before) = merge_same_id_doc(30, "2026-09-02T00:00:00Z");
    assert_eq!(
        e.store_export(&json!({})).expect("export"),
        before,
        "a tie keeps the store's copy"
    );
}

/// #88: a lowercase-`z` stamp must sort by instant, not by bytes.
#[test]
fn store_import_normalises_a_foreign_doc_stamp_so_memory_list_orders_by_instant() {
    let e = Engine::open_in_memory().expect("open");
    e.store_import(&json!({
        "tasks": [],
        "docs": [
            {
                "id": "0193aaaa-0000-7000-8000-00000000000a",
                "title": "earlier, lowercase z",
                "body": "a",
                "modified": "2026-01-01T00:00:10z",
            },
            {
                "id": "0193aaaa-0000-7000-8000-00000000000b",
                "title": "later, canonical",
                "body": "b",
                "modified": "2026-01-01T00:00:10.1Z",
            },
        ],
    }))
    .expect("import");

    let listed = e.memory_list(&json!({})).expect("list");
    let ids: Vec<&str> = listed["docs"]
        .as_array()
        .expect("docs")
        .iter()
        .map(|d| d["id"].as_str().expect("id"))
        .collect();
    assert_eq!(
        ids,
        vec![
            "0193aaaa-0000-7000-8000-00000000000b",
            "0193aaaa-0000-7000-8000-00000000000a",
        ],
        "the doc modified later must list first, regardless of the imported stamp's case: \
         {listed}"
    );
}

/// #88: an offset stamp (`+00:00` rather than `Z`) is unambiguous —
/// `parse_when`'s RFC3339 branch reads it and re-serializes to the
/// canonical form, the same as a task's `created`/`modified` already do.
#[test]
fn store_import_normalises_a_doc_stamp_carrying_an_explicit_offset() {
    let e = Engine::open_in_memory().expect("open");
    e.store_import(&json!({
        "tasks": [],
        "docs": [{
            "id": "0193aaaa-0000-7000-8000-00000000000c",
            "title": "offset stamp",
            "body": "c",
            "created": "2026-01-01T02:00:10+02:00",
            "modified": "2026-01-01T02:00:10+02:00",
        }],
    }))
    .expect("import");

    let after = e.store_export(&json!({})).expect("export");
    assert_eq!(
        after["docs"][0]["created"],
        json!("2026-01-01T00:00:10Z"),
        "an offset stamp must normalise to the UTC instant it names: {after}"
    );
    assert_eq!(after["docs"][0]["modified"], json!("2026-01-01T00:00:10Z"));
}

/// #88: unparsable is refused the same way a task's `created`/`modified`
/// already are (`import_field`) — not silently stored and not silently
/// replaced with `now`.
#[test]
fn store_import_refuses_a_doc_with_an_unparsable_modified_stamp() {
    let e = Engine::open_in_memory().expect("open");
    let err = e
        .store_import(&json!({
            "tasks": [],
            "docs": [{ "title": "bad stamp", "body": "d", "modified": "not-a-date" }],
        }))
        .expect_err("an unparsable modified stamp must be refused");
    assert_eq!(err.code, ErrorCode::BadRequest, "{}", err.message);
    assert!(
        err.message.contains("modified"),
        "must name the field: {}",
        err.message
    );
    let after = e.store_export(&json!({})).expect("export");
    assert_eq!(
        after["docs"].as_array().map(Vec::len),
        Some(0),
        "a refused import must write nothing: {after}"
    );
}

/// #179: a document with no `docs` section at all (a pre-D41 export, or a
/// typo that moved the array under the wrong key) used to import
/// indistinguishably from one that declared an EMPTY `docs` section — both
/// answered `docs_imported: 0`, silently. `docs_declared` is the signal a
/// human surface (verbs.rs::run_import) needs to tell the two apart.
#[test]
fn store_import_reports_whether_the_document_declared_a_docs_section() {
    let no_section = Engine::open_in_memory().expect("open");
    let r = no_section
        .store_import(&json!({ "tasks": [] }))
        .expect("import with no docs key");
    assert_eq!(r["docs_imported"], json!(0), "{r}");
    assert_eq!(
        r["docs_declared"],
        json!(false),
        "no `docs` key at all must be reported as undeclared: {r}"
    );
    // D181: a document written before the `links` section existed carries
    // no such key either, and imports exactly as it did — the counter is
    // present and zero, never absent.
    assert_eq!(
        r["links_imported"],
        json!(0),
        "a legacy document restores no links, and says so: {r}"
    );

    let empty_section = Engine::open_in_memory().expect("open");
    let r = empty_section
        .store_import(&json!({ "tasks": [], "docs": [] }))
        .expect("import with an empty docs array");
    assert_eq!(r["docs_imported"], json!(0), "{r}");
    assert_eq!(
        r["docs_declared"],
        json!(true),
        "an explicit empty `docs` array must be reported as declared: {r}"
    );
}
