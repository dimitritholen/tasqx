//! Tests for the D41 memory subsystem: `memory.add` / `memory.search` /
//! `memory.remove` over FTS5, driven through `dispatch` so the D33 params gate
//! is exercised along with the engine.

mod common;

use common::{call, engine};
use serde_json::{json, Value};
use tasqx_core::{Engine, ErrorCode};

/// D235: a doc hit and `memory.get` carry `stale_refs`, the cited paths and
/// symbols gone from the caller's `workdir` checkout — an array on a doc,
/// empty when nothing is missing; null on an annotation hit or with no
/// `workdir`.
#[test]
fn search_hits_and_get_carry_stale_refs_for_cited_code_that_is_gone() {
    // The engine's own process directory is this crate, inside the tasqx
    // checkout; the caller's `workdir` is a different checkout, and it alone
    // decides (D235, never the engine's cwd).
    let base = std::env::temp_dir().join(format!("tasqx-stale-refs-{}", std::process::id()));
    let root = base.join("staleproj");
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(root.join(".git")).unwrap();
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("src/live.rs"), "pub fn kept() {}").unwrap();
    // Exists in the engine's cwd checkout, not in the caller's: under the
    // engine's cwd this ref would pass.
    assert!(std::path::Path::new("src/engine/memory.rs").exists());
    let e = engine();
    call(&e, "project.create", json!({ "name": "staleproj" })).unwrap();
    let add = |e: &Engine, title: &str, body: &str| {
        call(
            e,
            "memory.add",
            json!({ "title": title, "body": body, "project": "staleproj" }),
        )
        .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string()
    };
    let stale = add(
        &e,
        "zebra ruling",
        "zebra lives in `src/gone.rs`, `src/live.rs::removed` and `src/engine/memory.rs`",
    );
    let fine = add(&e, "yak ruling", "yak lives in `src/live.rs::kept`");
    let task = call(&e, "task.add", json!({ "title": "t" })).unwrap();
    call(
        &e,
        "annotation.add",
        json!({ "ref": task["short_id"], "body": "walrus note in `src/gone.rs`" }),
    )
    .unwrap();

    let workdir = root.join("src").to_string_lossy().to_string();
    let want = json!([
        "src/gone.rs",
        "src/engine/memory.rs",
        "src/live.rs::removed"
    ]);
    let get = |id: &str, wd: Option<&str>| {
        let mut p = json!({ "id": id });
        if let Some(wd) = wd {
            p["workdir"] = json!(wd);
        }
        call(&e, "memory.get", p).unwrap()["stale_refs"].clone()
    };
    assert_eq!(get(&stale, Some(&workdir)), want);
    assert_eq!(get(&fine, Some(&workdir)), json!([]));
    // No `workdir`, no check: null, never the engine's own directory.
    assert!(get(&stale, None).is_null());

    let search = |q: &str, wd: Option<&str>| {
        let mut p = json!({ "query": q, "mode": "lexical" });
        if let Some(wd) = wd {
            p["workdir"] = json!(wd);
        }
        call(&e, "memory.search", p).unwrap()["hits"][0].clone()
    };
    assert_eq!(search("zebra", Some(&workdir))["stale_refs"], want);
    assert_eq!(search("yak", Some(&workdir))["stale_refs"], json!([]));
    assert!(search("zebra", None)["stale_refs"].is_null());
    let note = search("walrus", Some(&workdir));
    assert_eq!(note["kind"], "annotation");
    assert!(note["stale_refs"].is_null(), "{note}");

    // A relative `workdir` would resolve against the engine's directory.
    let err = call(&e, "memory.get", json!({ "id": stale, "workdir": "src" })).unwrap_err();
    assert_eq!(err.code, ErrorCode::BadRequest);
    // ...and it is the request's fault before the store is asked: a bad
    // `workdir` beside an id nobody holds is bad_request, not not_found.
    let err = call(
        &e,
        "memory.get",
        json!({ "id": "00000000-0000-7000-8000-000000000000", "workdir": "src" }),
    )
    .unwrap_err();
    assert_eq!(err.code, ErrorCode::BadRequest);
    let _ = std::fs::remove_dir_all(&base);
}

/// Rows the FTS index itself holds for `term` — read directly, not through
/// `memory.search`'s rowid join, which is what hides a stale entry.
fn fts_hits(e: &Engine, table: &str, term: &str) -> i64 {
    let sql = format!("SELECT COUNT(*) FROM {table} WHERE {table} MATCH ?1");
    e.conn()
        .query_row(&sql, [format!("\"{}\"", term.replace('"', "\"\""))], |r| {
            r.get(0)
        })
        .unwrap()
}

/// FTS5's own external-content audit: `integrity-check` with `rank = 1`
/// compares the index against the content table (here the `docs_search`
/// view / `annotations`) and raises SQLITE_CORRUPT on any disagreement —
/// every trigger half at once, including the insert halves. Without the
/// rank argument it only checks the index's internal structure and passes
/// silently over a stale entry.
fn assert_fts_intact(e: &Engine) {
    for table in ["docs_fts", "annotations_fts"] {
        let sql = format!("INSERT INTO {table}({table}, rank) VALUES ('integrity-check', 1)");
        e.conn()
            .execute(&sql, [])
            .unwrap_or_else(|err| panic!("{table} disagrees with its content table: {err}"));
    }
}

#[test]
fn add_search_remove_round_trip() {
    let e = engine();
    let added = call(
        &e,
        "memory.add",
        json!({
            "title": "Order concurrency decision",
            "body": "Orders are recomputed server-side. We chose SELECT FOR UPDATE over optimistic locking, see ADR-012.",
            "source": "docs/adr/012.md"
        }),
    )
    .expect("memory.add");
    let id = added["id"]
        .as_str()
        .expect("add returns the doc id")
        .to_string();

    let found = call(
        &e,
        "memory.search",
        json!({ "query": "optimistic locking" }),
    )
    .expect("memory.search");
    assert_eq!(found["count"], 1);
    let hit = &found["hits"][0];
    assert_eq!(hit["id"], id.as_str());
    assert_eq!(hit["kind"], "doc");
    assert_eq!(hit["title"], "Order concurrency decision");
    assert_eq!(hit["source"], "docs/adr/012.md");
    assert!(hit["rank"].is_number(), "rank is the bm25 score");
    let snippet = hit["snippet"].as_str().unwrap();
    assert!(
        snippet.contains("optimistic locking"),
        "snippet shows the match: {snippet}"
    );

    let removed = call(&e, "memory.remove", json!({ "id": id })).expect("memory.remove");
    assert_eq!(removed["removed"], true);
    let gone = call(
        &e,
        "memory.search",
        json!({ "query": "optimistic locking" }),
    )
    .unwrap();
    assert_eq!(gone["count"], 0, "a removed doc must leave the index too");
}

// ---- task #70: the delete half of the FTS triggers, checked directly -------
//
// `memory.search` joins the FTS tables back to their content tables by
// rowid. A stale entry left by a neutered delete trigger is therefore
// invisible after a DELETE (no row to join) and a false hit after an UPDATE
// (the row is live). The tests read the FTS tables directly through
// `e.conn()` so each trigger half has one assertion that names it, and
// finish with FTS5's own integrity-check.

/// `docs_fts_au`'s first statement — the 'delete' insert for the OLD row — is
/// the only thing that removes superseded text from the index. Without it
/// the old term stays indexed on the live rowid and `memory.search` would
/// answer the doc for text it no longer contains.
#[test]
fn memory_update_removes_the_old_body_from_the_fts_index_not_just_the_join() {
    let e = engine();
    let added = call(
        &e,
        "memory.add",
        json!({ "title": "runbook", "body": "the originalword step" }),
    )
    .unwrap();
    let id = added["id"].as_str().unwrap().to_string();

    assert_eq!(
        fts_hits(&e, "docs_fts", "originalword"),
        1,
        "the term must be indexed before the update, or the guard below is vacuous"
    );

    call(
        &e,
        "memory.update",
        json!({ "id": id, "body": "the replacementword step" }),
    )
    .expect("update");

    assert_eq!(
        fts_hits(&e, "docs_fts", "originalword"),
        0,
        "the old term must be OUT of the index, not just hidden by the join"
    );
    assert_eq!(fts_hits(&e, "docs_fts", "replacementword"), 1);

    let found = call(&e, "memory.search", json!({ "query": "replacementword" })).unwrap();
    assert_eq!(found["count"], 1, "{found}");

    assert_fts_intact(&e);
}

/// `docs_fts_ad` is the only writer of a doc's delete. A stale entry left on a
/// freed rowid is a confidentiality bug, not just a stale-data one: the next
/// doc inserted reuses that rowid and the dangling entry then ANSWERS a search
/// for the removed text under the new, unrelated doc's own title.
#[test]
fn memory_remove_scrubs_the_doc_from_the_fts_index_so_a_reused_rowid_cannot_inherit_it() {
    let e = engine();
    let added = call(
        &e,
        "memory.add",
        json!({ "title": "leaked key", "body": "rotate secretword now" }),
    )
    .unwrap();
    let id = added["id"].as_str().unwrap().to_string();

    assert_eq!(
        fts_hits(&e, "docs_fts", "secretword"),
        1,
        "the term must be indexed before the remove, or the guard below is vacuous"
    );

    call(&e, "memory.remove", json!({ "id": id })).expect("remove");

    call(
        &e,
        "memory.add",
        json!({ "title": "innocent doc", "body": "nothing to see, innocentword" }),
    )
    .unwrap();

    let found = call(
        &e,
        "memory.search",
        json!({ "query": "secretword", "mode": "lexical" }),
    )
    .unwrap();
    assert_eq!(
        found["count"], 0,
        "a hit here would be the innocent doc inheriting the removed text through a reused \
         rowid: {found}"
    );
    // The trap above relies on the removed row having held max(rowid), which
    // this direct count does not — keep both.
    assert_eq!(
        fts_hits(&e, "docs_fts", "secretword"),
        0,
        "…and the index itself must not hold the term either"
    );

    assert_fts_intact(&e);
}

/// `annotations_fts_ad` fires on the row DELETE that `event.revert` of an
/// `annotation.add` does (engine/undo.rs) and that `store.import` does
/// (engine/transfer/import/children/annotations.rs). A stale entry on the freed
/// rowid makes the NEXT note added to that task answer a search for the undone
/// one — the same axis D113 guards for the import path.
#[test]
fn undo_of_an_annotation_removes_its_body_from_the_fts_index() {
    let e = engine();
    let t = call(&e, "task.add", json!({ "title": "task one" })).unwrap();
    let sid = t["short_id"].clone();
    call(
        &e,
        "annotation.add",
        json!({ "ref": sid, "body": "mistakenword note" }),
    )
    .unwrap();

    assert_eq!(
        fts_hits(&e, "annotations_fts", "mistakenword"),
        1,
        "the term must be indexed before the undo, or the guard below is vacuous"
    );

    call(&e, "event.revert", json!({})).expect("undo the annotation.add");

    call(
        &e,
        "annotation.add",
        json!({ "ref": sid, "body": "corrected note" }),
    )
    .unwrap();

    let old = call(
        &e,
        "memory.search",
        json!({ "query": "mistakenword", "mode": "lexical" }),
    )
    .unwrap();
    assert_eq!(
        old["count"], 0,
        "the corrected note must not answer for the undone one: {old}"
    );
    // The trap above relies on the removed row having held max(rowid), which
    // this direct count does not — keep both.
    assert_eq!(
        fts_hits(&e, "annotations_fts", "mistakenword"),
        0,
        "…and the index itself must not hold the term either"
    );
    let new = call(&e, "memory.search", json!({ "query": "corrected" })).unwrap();
    assert_eq!(new["count"], 1, "{new}");

    assert_fts_intact(&e);
}

/// The verified FTS5 sharp edge: `-` and `.` are operators in its query
/// grammar, so a raw `server-side` is a SYNTAX ERROR against the index. The
/// default path phrase-escapes, so ordinary text just works.
#[test]
fn hyphenated_and_dotted_queries_are_phrases_not_syntax_errors() {
    let e = engine();
    call(
        &e,
        "memory.add",
        json!({ "title": "Pricing", "body": "Prices are recomputed server-side, per ADR-012." }),
    )
    .unwrap();

    for query in ["server-side", "ADR-012.", "recomputed server-side"] {
        let found = call(&e, "memory.search", json!({ "query": query }))
            .unwrap_or_else(|e| panic!("query {query:?} must not be a syntax error: {e:?}"));
        assert_eq!(found["count"], 1, "query {query:?} should hit");
    }
}

#[test]
fn raw_mode_passes_operators_through_and_refuses_bad_syntax_cleanly() {
    let e = engine();
    call(
        &e,
        "memory.add",
        json!({ "title": "Deploys", "body": "deploys go through the blue-green pipeline" }),
    )
    .unwrap();

    // Prefix search is an FTS5 operator: only reachable via raw mode.
    let found = call(
        &e,
        "memory.search",
        json!({ "query": "pipel*", "raw": true }),
    )
    .expect("valid raw syntax works");
    assert_eq!(found["count"], 1);

    // Broken raw syntax is the caller's error: bad_request, never a panic and
    // never an ok-empty answer.
    let err = call(
        &e,
        "memory.search",
        json!({ "query": "AND (", "raw": true }),
    )
    .expect_err("broken raw syntax must be refused");
    assert_eq!(err.code, ErrorCode::BadRequest);
}

/// #228.5: `--raw`'s own help advertises "columns" as part of the grammar it
/// hands the caller, but a `col:query` naming one this scope does not have
/// used to answer with sqlite's bare `no such column: title` — the raw
/// storage-engine text, never a `tasqx` message elsewhere refuses without
/// naming the valid set (`unknown scope`, `unknown setting "bogus.key"`, …).
#[test]
fn a_raw_query_against_an_unknown_column_names_the_real_ones() {
    let e = engine();
    // `annotations_fts` has no `title` column (only `docs_fts` does) — the
    // scope-`all` union hits that arm and it is FTS5, not this engine, that
    // refuses, so the annotations arm needs a row for FTS5 to reach it.
    let t = call(&e, "task.add", json!({ "title": "Ship" })).unwrap();
    call(
        &e,
        "annotation.add",
        json!({ "ref": t["short_id"], "body": "release notes" }),
    )
    .unwrap();

    let err = call(
        &e,
        "memory.search",
        json!({ "query": "title:release", "raw": true }),
    )
    .expect_err("`title` is not a column on the annotations_fts table");
    assert_eq!(err.code, ErrorCode::BadRequest);
    assert!(
        err.message.contains("title") && err.message.contains("body"),
        "the refusal must name the columns that DO exist, not just refuse: {}",
        err.message
    );
}

#[test]
fn annotations_are_searchable_and_hits_name_their_task() {
    let e = engine();
    let t = call(&e, "task.add", json!({ "title": "Ship the checkout" })).unwrap();
    let short_id = t["short_id"].as_i64().unwrap();
    call(
        &e,
        "annotation.add",
        json!({ "ref": short_id, "body": "Blocked on the idempotency-key review" }),
    )
    .unwrap();

    let found = call(
        &e,
        "memory.search",
        json!({ "query": "idempotency-key", "scope": "annotations" }),
    )
    .unwrap();
    assert_eq!(found["count"], 1);
    let hit = &found["hits"][0];
    assert_eq!(hit["kind"], "annotation");
    assert_eq!(
        hit["title"], "Ship the checkout",
        "hit carries the task title"
    );
    assert_eq!(
        hit["source"],
        format!("task:#{short_id}"),
        "an annotation hit names its task"
    );
}

#[test]
fn scope_filters_and_an_unknown_scope_is_refused() {
    let e = engine();
    call(
        &e,
        "memory.add",
        json!({ "title": "Doc", "body": "shared needle" }),
    )
    .unwrap();
    let t = call(&e, "task.add", json!({ "title": "Carrier" })).unwrap();
    call(
        &e,
        "annotation.add",
        json!({ "ref": t["short_id"], "body": "shared needle" }),
    )
    .unwrap();

    let all = call(&e, "memory.search", json!({ "query": "needle" })).unwrap();
    assert_eq!(all["count"], 2, "default scope covers docs and annotations");
    let docs = call(
        &e,
        "memory.search",
        json!({ "query": "needle", "scope": "docs" }),
    )
    .unwrap();
    assert_eq!(docs["count"], 1);
    assert_eq!(docs["hits"][0]["kind"], "doc");
    let ann = call(
        &e,
        "memory.search",
        json!({ "query": "needle", "scope": "annotations" }),
    )
    .unwrap();
    assert_eq!(ann["count"], 1);
    assert_eq!(ann["hits"][0]["kind"], "annotation");

    let err = call(
        &e,
        "memory.search",
        json!({ "query": "needle", "scope": "everything" }),
    )
    .expect_err("a scope outside the closed set is a caller error, not an empty answer");
    assert_eq!(err.code, ErrorCode::BadRequest);
    assert!(
        format!("{err:?}").contains("docs"),
        "the refusal should list the accepted scopes"
    );
}

#[test]
fn limit_caps_the_hits_and_best_rank_comes_first() {
    let e = engine();
    for n in 0..5 {
        call(
            &e,
            "memory.add",
            json!({ "title": format!("doc {n}"), "body": "needle ".repeat(n + 1) }),
        )
        .unwrap();
    }
    let found = call(
        &e,
        "memory.search",
        json!({ "query": "needle", "limit": 3 }),
    )
    .unwrap();
    assert_eq!(found["count"], 3);
    let ranks: Vec<f64> = found["hits"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| h["rank"].as_f64().unwrap())
        .collect();
    let mut sorted = ranks.clone();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
    assert_eq!(ranks, sorted, "hits are ordered best (lowest bm25) first");
}

#[test]
fn memory_writes_land_in_the_event_log() {
    let e = engine();
    let added = call(&e, "memory.add", json!({ "title": "T", "body": "B" })).unwrap();
    let id = added["id"].as_str().unwrap().to_string();
    call(&e, "memory.remove", json!({ "id": id })).unwrap();

    let events = call(&e, "event.list", json!({ "entity": "doc" })).unwrap();
    let ops: Vec<&str> = events["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|ev| ev["op"].as_str().unwrap())
        .collect();
    assert!(ops.contains(&"memory.add"), "add is audited: {ops:?}");
    assert!(ops.contains(&"memory.remove"), "remove is audited: {ops:?}");
}

#[test]
fn removing_an_unknown_id_is_not_found_and_unknown_params_are_refused() {
    let e = engine();
    let err = call(
        &e,
        "memory.remove",
        json!({ "id": "018f0000-0000-7000-8000-000000000000" }),
    )
    .expect_err("removing a doc that does not exist is not_found");
    assert_eq!(err.code, ErrorCode::NotFound);

    // The D33 gate applies to the new methods like every other.
    let err = call(
        &e,
        "memory.add",
        json!({ "title": "T", "body": "B", "bogus": 1 }),
    )
    .expect_err("an unknown param is refused, not ignored");
    assert_eq!(err.code, ErrorCode::BadRequest);

    let err = call(&e, "memory.add", json!({ "title": "T" })).expect_err("body is required");
    assert_eq!(err.code, ErrorCode::BadRequest);
}

// ---- review findings (adversarial pass on D41) --------------------------------

/// Confirmed by three independent review lenses: `store.import` wrote
/// annotations with `INSERT OR REPLACE`, and SQLite's REPLACE deletes the old
/// row WITHOUT firing the delete trigger (recursive_triggers is off), leaving
/// the external-content FTS index holding a dangling entry, so a rewritten
/// annotation answered searches with a stale or unrelated hit — silently,
/// forever.
///
/// The payload that used to reach that path moved an annotation id to another
/// task; task #802 refuses that outright, one annotation belonging to exactly
/// one task. What still reaches the upsert's UPDATE arm is a merge (D185)
/// rewriting a note the destination already holds, so that is what this
/// guards with.
#[test]
fn import_rewriting_an_annotation_through_a_merge_keeps_the_index_in_sync() {
    let e = engine();
    let a = call(&e, "task.add", json!({ "title": "task alpha" })).unwrap();
    call(
        &e,
        "annotation.add",
        json!({ "ref": a["short_id"], "body": "the original searchable needle" }),
    )
    .unwrap();

    // A merge does not DELETE the task's annotations first, so the payload's
    // copy of annotation X collides with the stored row and the upsert must
    // handle the PK collision itself. With `INSERT OR REPLACE`, SQLite deletes
    // the old row WITHOUT firing the delete trigger, leaving a dangling FTS
    // entry on X's freed rowid.
    let mut doc = call(&e, "store.export", json!({})).unwrap();
    let doc_for_clear = {
        let mut d2 = doc.clone();
        d2["tasks"][0]["annotations"] = json!([]);
        // The merge below moves the task's `_rev`, and this second import is
        // an ordinary wholesale one — it has to be ahead of what it replaces.
        d2["tasks"][0]["_rev"] = json!(99);
        d2
    };
    doc["merge"] = json!(true);
    // A note both sides hold follows the task-level winner (#802), so the
    // payload has to be the later write for its body to land at all.
    doc["tasks"][0]["modified"] = json!("2099-01-01T00:00:00Z");
    doc["tasks"][0]["annotations"][0]["body"] = json!("the relocated searchable needle");
    call(&e, "store.import", doc).expect("merge the rewritten note");

    let new = call(&e, "memory.search", json!({ "query": "relocated" })).unwrap();
    assert_eq!(new["count"], 1, "the rewritten body must be findable");
    assert_eq!(
        new["hits"][0]["title"], "task alpha",
        "hit names the task that holds it"
    );

    // Surface a dangling index entry through the public API: clear the task's
    // annotations (freeing the current max rowid) so the next insert reuses
    // the slot a dangling entry would still point at. With the broken
    // REPLACE, the bystander answered a search for ORIGINAL (the row REPLACE
    // deleted without firing annotations_fts_ad); with an emptied
    // annotations_fts_ad it answers RELOCATED (the row the clear-import
    // DELETE removed). Both stay guarded.
    call(&e, "store.import", doc_for_clear).expect("clear the task's annotations");
    call(
        &e,
        "annotation.add",
        json!({ "ref": a["short_id"], "body": "innocent bystander note" }),
    )
    .unwrap();

    for term in ["original", "relocated"] {
        let hit = call(&e, "memory.search", json!({ "query": term })).unwrap();
        assert_eq!(
            hit["count"], 0,
            "`{term}` must be OUT of the index — a hit here is a dangling entry resolving to \
             the bystander: {hit}"
        );
    }

    assert_fts_intact(&e);
}

/// Review finding: the export document promised to be the self-contained
/// backup (D12/D37) while silently omitting every memory doc — the exact
/// omission shape D37 fixed for projects, reintroduced for docs.
#[test]
fn export_import_round_trip_carries_memory_docs() {
    let e1 = engine();
    call(
        &e1,
        "memory.add",
        json!({ "title": "Runbook", "body": "the backup needle", "source": "rb.md" }),
    )
    .unwrap();
    let doc = call(&e1, "store.export", json!({})).unwrap();
    assert_eq!(
        doc["docs"].as_array().map(Vec::len),
        Some(1),
        "export carries docs"
    );

    let e2 = engine();
    call(&e2, "store.import", doc).expect("import into a fresh store");
    let found = call(&e2, "memory.search", json!({ "query": "backup" })).unwrap();
    assert_eq!(found["count"], 1, "restored docs are searchable");
    assert_eq!(found["hits"][0]["title"], "Runbook");
}

/// Review finding: the CLI import looped over files calling memory.add per
/// file — a mid-directory failure committed a partial import, and re-running
/// duplicated every already-imported doc. memory.import is one transactional
/// call with replace-by-source semantics.
#[test]
fn memory_import_replaces_by_source_and_is_all_or_nothing() {
    let e = engine();
    let first = call(
        &e,
        "memory.import",
        json!({ "docs": [{ "title": "A", "body": "the import needle", "source": "s.md" }] }),
    )
    .unwrap();
    assert_eq!(first["imported"], 1);

    // Re-import from the same source: replaced, not duplicated.
    call(
        &e,
        "memory.import",
        json!({ "docs": [{ "title": "A2", "body": "the import needle again", "source": "s.md" }] }),
    )
    .unwrap();
    let found = call(&e, "memory.search", json!({ "query": "import needle" })).unwrap();
    assert_eq!(found["count"], 1, "same source must replace, not duplicate");
    assert_eq!(found["hits"][0]["title"], "A2");

    // One bad doc rejects the whole batch: nothing from it lands.
    let err = call(
        &e,
        "memory.import",
        json!({ "docs": [
            { "title": "B", "body": "fresh batch needle", "source": "b.md" },
            { "title": "C", "body": "" }
        ] }),
    )
    .expect_err("an invalid doc refuses the whole batch");
    assert_eq!(err.code, ErrorCode::BadRequest);
    let after = call(&e, "memory.search", json!({ "query": "fresh batch" })).unwrap();
    assert_eq!(after["count"], 0, "a refused batch must write nothing");
}

/// #178/#198: a re-import that replaces a doc sharing its `source` used to
/// DELETE the old row and mint a fresh UUIDv7 for the new one, every single
/// time — so `memory show <id>` (and any annotation or MCP `tasqx_get_memory`
/// call citing that id) 404'd after ANY re-run, and the result line
/// ("Imported 1 doc(s) into memory") never said a replacement had even
/// happened. This pins both halves of the fix: the id and creation date
/// survive a source-replace, and the engine reports how many rows it
/// replaced.
#[test]
fn memory_import_keeps_the_doc_id_stable_across_a_source_replace_and_reports_it() {
    let e = engine();
    let first = call(
        &e,
        "memory.import",
        json!({ "docs": [{ "title": "Runbook", "body": "ORIGINAL: hard won", "source": "runbook.md" }] }),
    )
    .unwrap();
    assert_eq!(first["imported"], 1);
    assert_eq!(
        first["replaced"], 0,
        "a brand-new doc replaces nothing: {first}"
    );
    let id = first["docs"][0]["id"].as_str().unwrap().to_string();
    let created = call(&e, "memory.get", json!({ "id": id.clone() })).expect("memory.get")
        ["created"]
        .as_str()
        .unwrap()
        .to_string();

    // The file is regenerated (e.g. truncated) and the import re-run.
    let second = call(
        &e,
        "memory.import",
        json!({ "docs": [{ "title": "Runbook", "body": "TODO", "source": "runbook.md" }] }),
    )
    .unwrap();
    assert_eq!(second["imported"], 1);
    assert_eq!(
        second["replaced"], 1,
        "the re-run must say it replaced a doc: {second}"
    );
    assert_eq!(
        second["docs"][0]["replaced"], true,
        "and name which entry: {second}"
    );
    let id_after = second["docs"][0]["id"].as_str().unwrap();
    assert_eq!(
        id_after, id,
        "the id must survive a source-replace, so a citation to it does not 404"
    );

    // The OLD id still resolves — to the NEW content, not a 404.
    let doc =
        call(&e, "memory.get", json!({ "id": id.clone() })).expect("memory.get by the same id");
    assert_eq!(doc["body"], "TODO");
    assert_eq!(
        doc["created"], created,
        "a source-replace updates the doc, it does not recreate it"
    );

    // And it still does not duplicate: one row for that source, not two.
    let found = call(&e, "memory.search", json!({ "query": "TODO" })).unwrap();
    assert_eq!(found["count"], 1, "{found}");
}

/// D143 (task #67): a re-import that replaces a doc by `source` used to leave
/// `rev` untouched, so a `memory.update` carrying the PRE-import `expected_rev`
/// passed the optimistic-concurrency guard and silently overwrote the freshly
/// imported text — the exact clobber that guard exists to refuse.
/// `store.import` already carried `rev`; `memory.import` now bumps it too.
#[test]
fn memory_import_bumps_rev_on_a_source_replace_so_a_stale_expected_rev_conflicts() {
    let e = engine();
    let added = call(
        &e,
        "memory.add",
        json!({ "title": "Deploy", "body": "v1 of the deploy steps", "source": "deploy.md" }),
    )
    .unwrap();
    let id = added["id"].as_str().unwrap().to_string();
    let before = call(&e, "memory.get", json!({ "id": id.clone() })).unwrap();
    assert_eq!(before["_rev"], 0, "{before}");

    // The file is edited on disk and the directory import re-run.
    let imported = call(
        &e,
        "memory.import",
        json!({ "docs": [{ "title": "Deploy", "body": "v2 from the re-import", "source": "deploy.md" }] }),
    )
    .unwrap();
    assert_eq!(imported["replaced"], 1, "{imported}");
    assert_eq!(imported["docs"][0]["id"], id, "{imported}");
    assert_eq!(
        imported["docs"][0]["_rev"], 1,
        "the per-doc result must carry the new revision: {imported}"
    );

    let after = call(&e, "memory.get", json!({ "id": id.clone() })).unwrap();
    assert_eq!(after["body"], "v2 from the re-import");
    assert_eq!(after["_rev"], 1, "a source-replace is a revision: {after}");

    // A writer still holding the pre-import rev must be refused, not let
    // through to clobber the import.
    let err = call(
        &e,
        "memory.update",
        json!({ "id": id.clone(), "body": "stale text from before the import", "expected_rev": 0 }),
    )
    .expect_err("a stale expected_rev must conflict after an import");
    assert_eq!(err.code, ErrorCode::Conflict, "{err:?}");
    assert_eq!(err.data.as_ref().unwrap()["expected"], 0, "{err:?}");
    assert_eq!(err.data.as_ref().unwrap()["current"], 1, "{err:?}");
    let untouched = call(&e, "memory.get", json!({ "id": id })).unwrap();
    assert_eq!(
        untouched["body"], "v2 from the re-import",
        "the refused update must write nothing"
    );
}

/// #657: `memory.import` gains a batch-level `project`, scoping every doc it
/// lands — the JSON op an executor's CLI-only `tasqx memory import --project`
/// reaches (#640) — refused for an unknown name the same way every other
/// project-taking write is (D23). A doc imported with no `project` at all
/// stays global, the same default `memory.add` gives.
#[test]
fn memory_import_project_scopes_new_docs_and_refuses_an_unknown_one() {
    let e = engine();
    call(&e, "project.create", json!({ "name": "ledger" })).expect("project");

    let err = call(
        &e,
        "memory.import",
        json!({ "docs": [{ "title": "A", "body": "runbook body" }], "project": "nosuchproject" }),
    )
    .expect_err("an unknown project is refused, the same as every other project-taking write");
    assert_eq!(err.code, ErrorCode::NotFound, "{err:?}");

    let scoped = call(
        &e,
        "memory.import",
        json!({ "docs": [{ "title": "A", "body": "runbook body", "source": "a.md" }], "project": "ledger" }),
    )
    .unwrap();
    assert_eq!(scoped["docs"][0]["project"], "ledger", "{scoped}");
    let id = scoped["docs"][0]["id"].as_str().unwrap().to_string();
    let doc = call(&e, "memory.get", json!({ "id": id })).unwrap();
    assert_eq!(doc["project"], "ledger", "{doc}");

    let unscoped = call(
        &e,
        "memory.import",
        json!({ "docs": [{ "title": "B", "body": "other runbook body", "source": "b.md" }] }),
    )
    .unwrap();
    assert_eq!(
        unscoped["docs"][0]["project"],
        Value::Null,
        "no `project` in the request is the same default `memory.add` gives: {unscoped}"
    );
}

/// #657/D168: an import that names NO `project` carries no opinion about
/// scope, the same rule `standing` already has for a re-import — so a doc's
/// existing scope survives a re-run that never mentions `--project`, rather
/// than being silently cleared back to global.
#[test]
fn memory_import_omitting_project_on_a_reimport_keeps_the_docs_existing_scope() {
    let e = engine();
    call(&e, "project.create", json!({ "name": "ledger" })).expect("project");
    call(
        &e,
        "memory.import",
        json!({ "docs": [{ "title": "A", "body": "v1", "source": "a.md" }], "project": "ledger" }),
    )
    .unwrap();

    let out = call(
        &e,
        "memory.import",
        json!({ "docs": [{ "title": "A", "body": "v2", "source": "a.md" }] }),
    )
    .unwrap();
    assert_eq!(out["docs"][0]["replaced"], true, "{out}");
    let id = out["docs"][0]["id"].as_str().unwrap().to_string();
    let doc = call(&e, "memory.get", json!({ "id": id })).unwrap();
    assert_eq!(
        doc["project"], "ledger",
        "an import naming no project carries no opinion, so the prior scope survives: {doc}"
    );
}

/// #657/D168: an import that DOES name a project has an opinion, and a
/// re-import naming a DIFFERENT one MOVES the doc's scope there — a directory
/// re-pointed at `--project other` after landing in `ledger` is meant to land
/// in `other`, not stay stuck at its first import's answer.
#[test]
fn memory_import_naming_a_different_project_on_a_reimport_moves_the_scope() {
    let e = engine();
    call(&e, "project.create", json!({ "name": "ledger" })).expect("project");
    call(&e, "project.create", json!({ "name": "other" })).expect("project");
    call(
        &e,
        "memory.import",
        json!({ "docs": [{ "title": "A", "body": "v1", "source": "a.md" }], "project": "ledger" }),
    )
    .unwrap();

    let out = call(
        &e,
        "memory.import",
        json!({ "docs": [{ "title": "A", "body": "v2", "source": "a.md" }], "project": "other" }),
    )
    .unwrap();
    let id = out["docs"][0]["id"].as_str().unwrap().to_string();
    let doc = call(&e, "memory.get", json!({ "id": id })).unwrap();
    assert_eq!(
        doc["project"], "other",
        "naming a different project on re-import MOVES the scope (D168): {doc}"
    );
}

/// Review finding: `limit as i64` wrapped a u64 above i64::MAX negative, and
/// SQLite treats a negative LIMIT as unlimited — the opposite of what the
/// caller bounded.
#[test]
fn a_limit_beyond_i64_is_refused_not_unlimited() {
    let e = engine();
    let err = call(
        &e,
        "memory.search",
        json!({ "query": "x", "limit": u64::MAX }),
    )
    .expect_err("an unrepresentable limit is a caller error");
    assert_eq!(err.code, ErrorCode::BadRequest);
}

/// `memory.search` echoes the FTS5 expression it actually ran.
///
/// Every word of a plain query becomes a required quoted phrase, so a question
/// asked the way an agent would ask it is thirteen AND terms and comes back
/// `count: 0` — byte-identical to the answer for a subject nobody wrote down.
/// The echo is what tells those two apart.
#[test]
fn search_echoes_the_expression_that_produced_the_result() {
    let e = Engine::open_in_memory().expect("open");
    e.memory_add(&json!({
        "title": "the daemon transport",
        "body": "the dashboard talks to the tasqx daemon over the local socket / named pipe",
    }))
    .expect("doc");

    let hit = e
        .memory_search(&json!({ "query": "named pipe", "mode": "lexical" }))
        .expect("search");
    assert_eq!(hit["count"], json!(1));
    assert_eq!(hit["matched"], json!("\"named\" \"pipe\""));
    assert_eq!(hit["relaxed"], json!(false));

    // The same store, the same subject, asked as a sentence. Before D193 this
    // was the zero the echo explained; now no entry holds every word, so the
    // any-word fallback answers it, and the echo is the OR it ran.
    let relaxed = e
        .memory_search(
            &json!({ "query": "why did we choose a named pipe instead of TCP", "mode": "lexical" }),
        )
        .expect("search");
    assert_eq!(relaxed["count"], json!(1));
    assert_eq!(relaxed["relaxed"], json!(true));
    let matched = relaxed["matched"].as_str().expect("the expression");
    assert!(
        matched.contains("\"why\" OR ") && matched.contains(" OR \"TCP\""),
        "the echo is the any-word expression that produced the hit: {matched}"
    );

    // A single word has nothing to relax, so its miss is still the AND echo.
    let miss = e
        .memory_search(&json!({ "query": "zeppelin", "mode": "lexical" }))
        .expect("search");
    assert_eq!(miss["count"], json!(0));
    assert_eq!(miss["matched"], json!("\"zeppelin\""));
    assert_eq!(miss["relaxed"], json!(false));

    // In raw mode the caller owns the syntax, so the echo is their expression.
    let raw = e
        .memory_search(&json!({ "query": "named OR nothingmatchesthis", "raw": true }))
        .expect("search");
    assert_eq!(raw["matched"], json!("named OR nothingmatchesthis"));
}

// ---- D193: a plain query with no all-words hit falls back to any word ------

fn hit_titles(v: &Value) -> Vec<String> {
    let mut s: Vec<String> = v["hits"]
        .as_array()
        .expect("hits")
        .iter()
        .map(|h| h["title"].as_str().expect("title").to_string())
        .collect();
    s.sort();
    s
}

/// The field report: an agent asked `SDK 3.0 release` and got 0 hits, because
/// the store held a doc saying "SDK release" and an annotation saying "3.0
/// release" and neither holds all three words. It did not retry. The AND
/// still runs first; when it finds nothing, the same phrase terms joined with
/// OR answer instead, and the result says so.
#[test]
fn a_plain_query_with_no_all_words_hit_falls_back_to_any_word() {
    let e = engine();
    call(
        &e,
        "memory.add",
        json!({ "title": "sdk notes", "body": "The SDK release is cut from the tag." }),
    )
    .unwrap();
    let t = call(&e, "task.add", json!({ "title": "Version bump" })).unwrap();
    call(
        &e,
        "annotation.add",
        json!({ "ref": t["short_id"], "body": "the 3.0 release waits on the migration" }),
    )
    .unwrap();

    let out = call(
        &e,
        "memory.search",
        json!({ "query": "SDK 3.0 release", "mode": "lexical" }),
    )
    .unwrap();
    assert_eq!(out["count"], 2, "{out}");
    assert_eq!(out["total"], 2, "{out}");
    assert_eq!(hit_titles(&out), ["Version bump", "sdk notes"]);
    assert_eq!(out["relaxed"], true, "{out}");
    assert_eq!(
        out["matched"], "\"SDK\" OR \"3.0\" OR \"release\"",
        "`matched` is the expression that produced the hits"
    );
}

/// An all-words hit is the answer, even where OR would find more.
#[test]
fn an_all_words_hit_never_falls_back() {
    let e = engine();
    for (title, body) in [
        ("both", "the SDK release is cut from the tag"),
        ("one", "the release train leaves on Monday"),
    ] {
        call(&e, "memory.add", json!({ "title": title, "body": body })).unwrap();
    }
    let out = call(
        &e,
        "memory.search",
        json!({ "query": "SDK release", "mode": "lexical" }),
    )
    .unwrap();
    assert_eq!(hit_titles(&out), ["both"], "{out}");
    assert_eq!(out["relaxed"], false);
    assert_eq!(out["matched"], "\"SDK\" \"release\"");
}

/// `raw` hands the caller the grammar, so tasqx never rewrites it.
#[test]
fn a_raw_query_never_falls_back() {
    let e = engine();
    call(
        &e,
        "memory.add",
        json!({ "title": "sdk notes", "body": "The SDK release is cut from the tag." }),
    )
    .unwrap();
    let out = call(
        &e,
        "memory.search",
        json!({ "query": "SDK AND canary", "raw": true }),
    )
    .unwrap();
    assert_eq!(out["count"], 0, "{out}");
    assert_eq!(out["relaxed"], false);
    assert_eq!(out["matched"], "SDK AND canary");
}

/// One word has no weaker form: its miss is a miss.
#[test]
fn a_single_word_miss_does_not_fall_back() {
    let e = engine();
    call(
        &e,
        "memory.add",
        json!({ "title": "sdk notes", "body": "The SDK release is cut from the tag." }),
    )
    .unwrap();
    let out = call(
        &e,
        "memory.search",
        json!({ "query": "canary", "mode": "lexical" }),
    )
    .unwrap();
    assert_eq!(out["count"], 0);
    assert_eq!(out["relaxed"], false);
    assert_eq!(out["matched"], "\"canary\"");
}

/// When no entry holds even one of the words, the answer names the widest
/// expression that ran — the OR — so the caller sees that dropping words
/// cannot help, rather than being told every word was required.
#[test]
fn a_miss_on_every_word_reports_the_any_word_expression() {
    let e = engine();
    call(
        &e,
        "memory.add",
        json!({ "title": "sdk notes", "body": "The SDK release is cut from the tag." }),
    )
    .unwrap();
    let out = call(
        &e,
        "memory.search",
        json!({ "query": "zeppelin canary", "mode": "lexical" }),
    )
    .unwrap();
    assert_eq!(out["count"], 0);
    assert_eq!(out["total"], 0);
    assert_eq!(out["relaxed"], true, "{out}");
    assert_eq!(out["matched"], "\"zeppelin\" OR \"canary\"");
}

/// Review of D193: a filler word in the query is in nearly every entry, so
/// an OR that kept it answered a miss with noise and lost D69's "nothing is
/// stored about this". The fallback drops the stopwords the brief's derived
/// query drops, and on a store with nothing on the subject still finds nothing.
#[test]
fn the_fallback_drops_filler_words_so_a_miss_stays_a_miss() {
    let e = engine();
    for (title, body) in [
        ("deploy", "the deploy runs on the main branch"),
        ("review", "the reviewer signs off on the diff"),
    ] {
        call(&e, "memory.add", json!({ "title": title, "body": body })).unwrap();
    }
    let out = call(
        &e,
        "memory.search",
        json!({ "query": "the zeppelin hangar", "mode": "lexical" }),
    )
    .unwrap();
    assert_eq!(out["count"], 0, "filler words became noise: {out}");
    assert_eq!(out["relaxed"], true, "{out}");
    assert_eq!(out["matched"], "\"zeppelin\" OR \"hangar\"");

    // One content word left is still a different search from the AND that
    // also required "the", so it runs, and `matched` is exactly that.
    let out = call(
        &e,
        "memory.search",
        json!({ "query": "the zeppelin", "mode": "lexical" }),
    )
    .unwrap();
    assert_eq!(out["count"], 0, "{out}");
    assert_eq!(out["relaxed"], true, "{out}");
    assert_eq!(out["matched"], "\"zeppelin\"");
}

/// Nothing to relax: a word repeated (in any case), or nothing but filler,
/// leaves no any-word search that differs from the AND that ran.
#[test]
fn no_fallback_when_the_any_word_terms_are_the_and_terms_or_none() {
    let e = engine();
    call(
        &e,
        "memory.add",
        json!({ "title": "deploy", "body": "the deploy runs on the main branch" }),
    )
    .unwrap();
    for (query, matched) in [
        ("release Release", "\"release\" \"Release\""),
        ("of the with", "\"of\" \"the\" \"with\""),
    ] {
        let out = call(
            &e,
            "memory.search",
            json!({ "query": query, "mode": "lexical" }),
        )
        .unwrap();
        assert_eq!(out["relaxed"], false, "{query}: {out}");
        assert_eq!(out["matched"], matched, "{query}");
        assert_eq!(out["count"], 0, "{query}: {out}");
    }
}

/// Words FTS5 folds together are one term in the OR, not two.
#[test]
fn the_fallback_dedupes_words_case_insensitively() {
    let e = engine();
    call(
        &e,
        "memory.add",
        json!({ "title": "sdk notes", "body": "the SDK release is cut from the tag" }),
    )
    .unwrap();
    let out = call(
        &e,
        "memory.search",
        json!({ "query": "SDK sdk canary", "mode": "lexical" }),
    )
    .unwrap();
    assert_eq!(out["relaxed"], true, "{out}");
    assert_eq!(out["matched"], "\"SDK\" OR \"canary\"");
    assert_eq!(hit_titles(&out), ["sdk notes"]);
}

/// The fallback widens the words, never the scope: a project scope and a
/// `scope` both hold, and hits outside them stay out.
#[test]
fn the_fallback_keeps_the_scope_it_was_asked_for() {
    let e = engine();
    for (title, project) in [("alpha sdk", Some("alpha")), ("beta sdk", Some("beta"))] {
        let mut params = json!({ "title": title, "body": "the SDK is versioned" });
        if let Some(p) = project {
            params["project"] = json!(p);
        }
        call(&e, "memory.add", params).unwrap();
    }
    call(
        &e,
        "memory.add",
        json!({ "title": "global release", "body": "every release is tagged" }),
    )
    .unwrap();
    let t = call(&e, "task.add", json!({ "title": "Carrier" })).unwrap();
    call(
        &e,
        "annotation.add",
        json!({ "ref": t["short_id"], "body": "SDK release notes pending" }),
    )
    .unwrap();

    let out = call(
        &e,
        "memory.search",
        json!({ "query": "SDK 3.0", "project": "alpha", "mode": "lexical" }),
    )
    .unwrap();
    assert_eq!(out["relaxed"], true, "{out}");
    assert_eq!(hit_titles(&out), ["alpha sdk"], "{out}");

    let out = call(
        &e,
        "memory.search",
        json!({ "query": "SDK 3.0", "scope": "docs", "mode": "lexical" }),
    )
    .unwrap();
    assert_eq!(out["relaxed"], true, "{out}");
    assert_eq!(hit_titles(&out), ["alpha sdk", "beta sdk"], "{out}");
}

// ---- D71: the document a search finds can be read ---------------------------

/// The body a hit only excerpts comes back whole.
///
/// The failure: `memory.search` returns a `snippet()` excerpt — 60 to 88
/// characters on real documents — plus an id no verb accepted. A doc written
/// in the morning was, by the afternoon, findable and unreadable, and the
/// nearest thing to a recovery was `store.export`, which dumps every task,
/// project and doc in the store to get one of them back.
#[test]
fn a_doc_a_search_finds_can_be_read_whole() {
    let e = engine();
    let body = "ING exports CAMT.053 under camt.053.001.02 and Rabobank under \
                camt.053.001.08. Matching on the qualified name works against whichever \
                bank you tested with and fails silently against the other: zero entries \
                parsed, no error, a statement that foots to zero.";
    let added = call(
        &e,
        "memory.add",
        json!({ "title": "namespace versions differ per bank", "body": body, "source": "acme #1" }),
    )
    .expect("add");
    let id = added["id"].as_str().expect("an id");

    let hit = &call(&e, "memory.search", json!({ "query": "camt" })).expect("search")["hits"][0];
    let snippet = hit["snippet"].as_str().expect("a snippet");
    assert!(
        snippet.len() < body.len() / 2,
        "the premise: a hit is an excerpt, not the document ({} of {} chars)",
        snippet.len(),
        body.len()
    );

    let doc = call(&e, "memory.get", json!({ "id": hit["id"] })).expect("get");
    assert_eq!(doc["id"], json!(id));
    assert_eq!(doc["body"], json!(body), "the whole body, verbatim");
    assert_eq!(doc["title"], json!("namespace versions differ per bank"));
    assert_eq!(doc["source"], json!("acme #1"));
    assert!(doc["created"].is_string() && doc["modified"].is_string());
}

/// An annotation id is refused with the route that works, not a bare miss.
///
/// `memory.search` returns docs AND annotations, so half the ids it hands back
/// are not docs. Annotations already have a read path — the hit names the task
/// as `task:#<short_id>` and `task.get` returns the bodies — and serving them
/// here too would be a second spelling of a reachable behaviour (D30).
#[test]
fn an_annotation_id_is_refused_by_naming_the_task_it_belongs_to() {
    let e = engine();
    e.task_add(&json!({ "title": "parse the statements" }))
        .expect("add");
    let annotated = e
        .annotation_add(&json!({ "ref": 1, "body": "matching on the qualified name fails" }))
        .expect("annotate");
    let ann_id = annotated["annotation"]["id"].clone();

    let err = call(&e, "memory.get", json!({ "id": ann_id })).expect_err("not a doc");
    assert_eq!(err.code, ErrorCode::NotFound);
    assert!(
        err.message.contains("annotation") && err.message.contains("task.get"),
        "the refusal has to name the route that does work: {}",
        err.message
    );
    assert!(
        err.message.contains("#1"),
        "and which task to use it on: {}",
        err.message
    );
}

/// An id that is nothing at all is a plain miss.
#[test]
fn an_unknown_memory_id_is_a_plain_not_found() {
    let e = engine();
    let err = call(
        &e,
        "memory.get",
        json!({ "id": "01a05499-db0a-7d52-81b1-b8633edaf598" }),
    )
    .expect_err("nothing there");
    assert_eq!(err.code, ErrorCode::NotFound);
    assert!(err.message.contains("no memory doc"), "{}", err.message);
}

/// The reader is read scope: a read-only agent may consult knowledge (D41),
/// and after D71 "consult" means the document rather than an excerpt of it.
#[test]
fn get_memory_is_reachable_from_a_read_only_server() {
    use tasqx_core::{McpServer, Scope};
    let e = engine();
    let added = call(
        &e,
        "memory.add",
        json!({ "title": "the runbook", "body": "deploys go through blue-green" }),
    )
    .expect("add");
    let server = McpServer::new(&e, Scope::Read);
    let result = server
        .handle_message(&json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": { "name": "tasqx_get_memory", "arguments": { "id": added["id"] } }
        }))
        .expect("a response");
    assert_eq!(
        result["result"]["isError"].as_bool(),
        Some(false),
        "a read tool must not be fenced out of a read scope: {result}"
    );
    let text = result["result"]["content"][0]["text"]
        .as_str()
        .expect("text");
    let doc: Value = serde_json::from_str(text).expect("json");
    assert_eq!(doc["body"], json!("deploys go through blue-green"));
}

// ---- #128: stemming --------------------------------------------------------

/// The porter tokenizer stems each term before matching, so "reviewing" finds
/// a doc that only ever says "review" — the exact miss the review finding
/// reported (default AND-of-literal-tokens had zero tolerance for a single
/// absent inflection).
#[test]
fn a_stemmed_query_matches_an_unrelated_inflection_of_the_same_word() {
    let e = engine();
    call(
        &e,
        "memory.add",
        json!({ "title": "PR checklist", "body": "review the diff before merging" }),
    )
    .expect("add");

    let hits = call(&e, "memory.search", json!({ "query": "reviewing" })).expect("search");
    assert_eq!(
        hits["count"], 1,
        "the porter tokenizer should stem \"reviewing\" to match \"review\": {hits}"
    );

    // And the reverse direction, so the guard is not a coincidence of one
    // particular pair of inflections.
    let hits2 = call(&e, "memory.search", json!({ "query": "reviewed" })).expect("search");
    assert_eq!(
        hits2["count"], 1,
        "\"reviewed\" should stem-match too: {hits2}"
    );
}

// ---- #132: total / has_more -------------------------------------------------

/// `total` counts every match before `limit` truncates, and `has_more` is
/// that comparison already done — a query matching more docs than `limit`
/// must say so instead of coming back looking complete.
#[test]
fn search_total_and_has_more_survive_a_limit_narrower_than_the_match_set() {
    let e = engine();
    for i in 0..5 {
        call(
            &e,
            "memory.add",
            json!({ "title": format!("doc {i}"), "body": "shared keyword everywhere" }),
        )
        .expect("add");
    }

    let narrow = call(
        &e,
        "memory.search",
        json!({ "query": "keyword", "limit": 2 }),
    )
    .expect("search");
    assert_eq!(narrow["count"], 2, "{narrow}");
    assert_eq!(narrow["total"], 5, "{narrow}");
    assert_eq!(narrow["has_more"], true, "{narrow}");

    let wide = call(
        &e,
        "memory.search",
        json!({ "query": "keyword", "limit": 10 }),
    )
    .expect("search");
    assert_eq!(wide["count"], 5, "{wide}");
    assert_eq!(wide["total"], 5, "{wide}");
    assert_eq!(wide["has_more"], false, "{wide}");
}

// ---- #133: memory.list ------------------------------------------------------

/// `memory.list` browses without a query, newest-modified first, and pages
/// the same way `task.list` does: `total`, and a `next_offset` that is null
/// once nothing is left and otherwise walks the rest.
#[test]
fn list_pages_newest_first_and_next_offset_walks_to_the_end() {
    let e = engine();
    let mut ids = Vec::new();
    for i in 0..3 {
        let added = call(
            &e,
            "memory.add",
            json!({ "title": format!("doc {i}"), "body": "body" }),
        )
        .expect("add");
        ids.push(added["id"].as_str().unwrap().to_string());
    }
    // UUIDv7 ids (and `modified`) are monotonic with insertion order, so the
    // newest-first default should hand them back reversed.
    ids.reverse();

    let page1 = call(&e, "memory.list", json!({ "limit": 2 })).expect("list");
    assert_eq!(page1["count"], 2, "{page1}");
    assert_eq!(page1["total"], 3, "{page1}");
    let page1_ids: Vec<&str> = page1["docs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["id"].as_str().unwrap())
        .collect();
    assert_eq!(page1_ids, vec![ids[0].as_str(), ids[1].as_str()]);
    let next = page1["next_offset"].as_u64().expect("more to walk");

    let page2 = call(&e, "memory.list", json!({ "limit": 2, "offset": next })).expect("list");
    assert_eq!(page2["count"], 1, "{page2}");
    assert!(
        page2["next_offset"].is_null(),
        "the walk must end once nothing is left: {page2}"
    );
    let page2_ids: Vec<&str> = page2["docs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["id"].as_str().unwrap())
        .collect();
    assert_eq!(page2_ids, vec![ids[2].as_str()]);
}

// ---- #134: project scoping --------------------------------------------------

/// A doc's `project` is optional and free-standing: `memory.search` and
/// `memory.list` scope to it when asked, and an unscoped doc is invisible to
/// a project-scoped query — not defaulted into it.
#[test]
fn project_scopes_search_and_list_without_leaking_unscoped_docs() {
    let e = engine();
    call(
        &e,
        "memory.add",
        json!({ "title": "alpha doc", "body": "shared term", "project": "alpha" }),
    )
    .expect("add");
    call(
        &e,
        "memory.add",
        json!({ "title": "unscoped doc", "body": "shared term" }),
    )
    .expect("add");

    let scoped = call(
        &e,
        "memory.search",
        json!({ "query": "shared", "project": "alpha" }),
    )
    .expect("search");
    assert_eq!(scoped["count"], 1, "{scoped}");
    assert_eq!(scoped["hits"][0]["title"], json!("alpha doc"), "{scoped}");

    let unscoped_search = call(&e, "memory.search", json!({ "query": "shared" })).expect("search");
    assert_eq!(
        unscoped_search["count"], 2,
        "no project filter must see both docs: {unscoped_search}"
    );

    let list_scoped = call(&e, "memory.list", json!({ "project": "alpha" })).expect("list");
    assert_eq!(list_scoped["count"], 1, "{list_scoped}");
    assert_eq!(list_scoped["total"], 1, "{list_scoped}");

    let list_all = call(&e, "memory.list", json!({})).expect("list");
    assert_eq!(list_all["total"], 2, "{list_all}");
}

/// The doc-side arm above filters on `d.project`, a column on `docs` itself.
/// The annotation arm filters on `t.project` — the project of the TASK the
/// annotation belongs to, since annotations carry no `project` column of
/// their own. A guard that only ever exercised the doc arm would miss a
/// broken `AND t.project = :project` clause entirely.
#[test]
fn project_scopes_search_over_annotations_by_their_tasks_project() {
    let e = engine();
    e.project_create(&json!({ "name": "alpha" }))
        .expect("create alpha project");
    e.project_create(&json!({ "name": "beta" }))
        .expect("create beta project");

    let alpha_task = e
        .task_add(&json!({ "title": "alpha task", "project": "alpha" }))
        .expect("add alpha task");
    e.annotation_add(&json!({
        "ref": alpha_task["short_id"],
        "body": "shared keyword in alpha"
    }))
    .expect("annotate alpha task");

    let beta_task = e
        .task_add(&json!({ "title": "beta task", "project": "beta" }))
        .expect("add beta task");
    e.annotation_add(&json!({
        "ref": beta_task["short_id"],
        "body": "shared keyword in beta"
    }))
    .expect("annotate beta task");

    let scoped = call(
        &e,
        "memory.search",
        json!({ "query": "shared", "project": "alpha" }),
    )
    .expect("search");
    assert_eq!(
        scoped["count"], 1,
        "only the alpha task's annotation should match: {scoped}"
    );
    assert_eq!(scoped["hits"][0]["kind"], json!("annotation"), "{scoped}");
    assert_eq!(scoped["hits"][0]["title"], json!("alpha task"), "{scoped}");

    let unscoped = call(&e, "memory.search", json!({ "query": "shared" })).expect("search");
    assert_eq!(
        unscoped["count"], 2,
        "no project filter must see both annotations: {unscoped}"
    );
}

// ---- #135: memory.update ----------------------------------------------------

/// `memory.update` replaces fields in place, bumps `_rev`, and — the same
/// optimistic-concurrency shape `task.modify` uses — a stale `expected_rev`
/// is a `conflict` naming both revs rather than a silent overwrite.
#[test]
fn update_replaces_fields_in_place_and_a_stale_expected_rev_conflicts() {
    let e = engine();
    let added = call(
        &e,
        "memory.add",
        json!({ "title": "runbook", "body": "v1 of the deploy steps" }),
    )
    .expect("add");
    let id = added["id"].as_str().unwrap().to_string();

    let updated = call(
        &e,
        "memory.update",
        json!({ "id": id, "body": "v2 of the deploy steps", "expected_rev": 0 }),
    )
    .expect("update");
    assert_eq!(updated["_rev"], 1, "{updated}");
    assert_eq!(
        updated["title"],
        json!("runbook"),
        "title untouched: {updated}"
    );

    let fetched = call(&e, "memory.get", json!({ "id": id })).expect("get");
    assert_eq!(fetched["body"], json!("v2 of the deploy steps"));
    assert_eq!(fetched["_rev"], 1);

    // A stale expected_rev (still 0, but the doc is now at 1) conflicts and
    // writes nothing.
    let conflict = call(
        &e,
        "memory.update",
        json!({ "id": id, "body": "v3, a lost race", "expected_rev": 0 }),
    )
    .expect_err("stale expected_rev must conflict");
    assert_eq!(conflict.code, ErrorCode::Conflict, "{}", conflict.message);
    assert_eq!(conflict.data.as_ref().unwrap()["current"], json!(1));

    let still_v2 = call(&e, "memory.get", json!({ "id": id })).expect("get");
    assert_eq!(
        still_v2["body"],
        json!("v2 of the deploy steps"),
        "a refused conflict must not have written anything"
    );

    // Retrying with the current rev succeeds.
    let retried = call(
        &e,
        "memory.update",
        json!({ "id": id, "body": "v3, retried correctly", "expected_rev": 1 }),
    )
    .expect("update with the fresh rev");
    assert_eq!(retried["_rev"], 2, "{retried}");
}

// ---- task #12 / D135: frontmatter never reaches a search snippet ----------

/// The reported defect, byte for byte: a doc whose body opens with a
/// `---\n...\n---\n` block (D121(e)'s "frontmatter becomes `key  value`
/// lines", never brought to the write path) put `---` and the raw
/// `description:` line straight into `memory.search`'s FTS5 `snippet()`,
/// because `docs_fts` is external-content and reads its indexed text
/// verbatim. D135's second cut points that index at a DERIVED
/// `docs.search_body` (flattened) rather than rewriting `docs.body` itself,
/// so `memory.get`/`memory show`/`tasqx_get_memory` see the fence exactly as
/// written (a `store.export`/`store.import` round-trip stays byte-for-byte)
/// while the snippet — read by the CLI *and* `tasqx_search_memory` over MCP,
/// since both are clients of this one JSON result — never carries it.
#[test]
fn memory_search_snippet_never_shows_frontmatter_but_the_stored_body_is_untouched() {
    let e = engine();
    call(
        &e,
        "memory.add",
        json!({
            "title": "release-process",
            "body": "---\ndescription: How an SDK release is cut, tagged and announced\n---\n\
                      Cut the release branch on Monday, tag after the canary has run for a day, \
                      and announce in the changelog feed once the packages are live.",
            "source": "docs/release.md",
        }),
    )
    .expect("memory.add");

    let found = call(&e, "memory.search", json!({ "query": "release" })).expect("memory.search");
    assert_eq!(found["count"], 1, "{found}");
    let snippet = found["hits"][0]["snippet"].as_str().unwrap();
    assert!(
        !snippet.contains("---"),
        "a frontmatter delimiter leaked into the snippet: {snippet:?}"
    );
    assert!(
        !snippet.contains("description:"),
        "raw `key: value` frontmatter leaked into the snippet as body text: {snippet:?}"
    );

    // `memory.get` (and so `memory show`'s `--json`, `tasqx_get_memory`) must
    // see the doc exactly as written — the fence and all. Rewriting `body`
    // itself was this fix's own first cut, and a review finding caught it:
    // it broke `store.export`/`store.import`'s byte-for-byte round-trip.
    let id = found["hits"][0]["id"].as_str().unwrap();
    let whole = call(&e, "memory.get", json!({ "id": id })).expect("memory.get");
    let body = whole["body"].as_str().unwrap();
    assert!(
        body.contains("---") && body.contains("description:"),
        "the stored body must stay exactly what was written: {body:?}"
    );
}

/// An empty fence (`---\n---\n`) has no lines, but it is still a fence, and
/// its delimiters must not reach the snippet any more than a full one's do.
#[test]
fn an_empty_frontmatter_fence_never_reaches_the_snippet() {
    let e = engine();
    call(
        &e,
        "memory.add",
        json!({ "title": "empty-fence", "body": "---\n---\nZebrafish husbandry notes." }),
    )
    .expect("memory.add");

    let found = call(&e, "memory.search", json!({ "query": "zebrafish" })).expect("search");
    assert_eq!(found["count"], 1, "{found}");
    let snippet = found["hits"][0]["snippet"].as_str().unwrap();
    assert!(
        !snippet.contains("---"),
        "an empty fence's delimiters leaked into the snippet: {snippet:?}"
    );
}

/// D41 advertises FTS5 column filters under `raw`, and `docs_fts`'s text
/// column has always been called `body`. Pointing the index at the derived
/// frontmatter-flattened text (D135) must not rename that column out from
/// under a caller: `body:release` found this doc before D135 and must still.
#[test]
fn a_raw_body_column_filter_still_finds_a_doc() {
    let e = engine();
    call(
        &e,
        "memory.add",
        json!({
            "title": "release-process",
            "body": "---\ndescription: How an SDK is shipped\n---\nCut the release branch on Monday.",
        }),
    )
    .expect("memory.add");

    let found = call(
        &e,
        "memory.search",
        json!({ "query": "body:release", "raw": true, "scope": "docs" }),
    )
    .expect("`body` is the docs index's text column");
    assert_eq!(found["count"], 1, "{found}");

    // And the column reads the flattened text, not the raw body: a word that
    // lives only in the frontmatter is found through it, fence-free.
    let fm = call(
        &e,
        "memory.search",
        json!({ "query": "body:SDK", "raw": true, "scope": "docs" }),
    )
    .expect("search");
    assert_eq!(fm["count"], 1, "{fm}");
    let snippet = fm["hits"][0]["snippet"].as_str().unwrap();
    assert!(!snippet.contains("---"), "{snippet:?}");
}

/// A term that only ever appears inside the frontmatter block (the
/// `description`'s own words, never repeated in the prose body) must still
/// find the doc — flattening turns the fence into prose, it does not cut it,
/// unlike `memory.import`'s unrelated agent-memory frontmatter cut (#228.4).
#[test]
fn a_query_matching_only_inside_frontmatter_still_finds_the_doc() {
    let e = engine();
    call(
        &e,
        "memory.add",
        json!({
            "title": "release-process",
            "body": "---\ndescription: How an SDK release is cut, tagged and announced\n---\n\
                      Cut the release branch on Monday.",
        }),
    )
    .expect("memory.add");

    // "SDK" appears nowhere but the frontmatter description.
    let found = call(&e, "memory.search", json!({ "query": "SDK" })).expect("memory.search");
    assert_eq!(
        found["count"], 1,
        "a word that lived only in frontmatter must still be findable: {found}"
    );
}

/// The review finding's own repro: a YAML list (`tags:\n  - deploy\n  -
/// kubernetes`) and a folded block scalar (`summary: >\n  folded block
/// text`) both have lines with no `:` — `flatten`'s first cut silently
/// dropped every one of them, so `kubernetes` (a word that lives only inside
/// the list) stopped finding the doc entirely (`count: 0`) where it used to
/// before this fix existed. `memory.get` must also return `body` completely
/// unchanged — the stored copy is never flattened, only the search index is.
#[test]
fn a_frontmatter_list_items_word_still_finds_the_doc_and_the_body_is_unchanged() {
    let e = engine();
    let raw_body = "---\ntags:\n  - deploy\n  - kubernetes\nsummary: >\n  folded block text\n\
                     ---\nBody.";
    let added = call(
        &e,
        "memory.add",
        json!({ "title": "deploy-notes", "body": raw_body }),
    )
    .expect("memory.add");
    let id = added["id"].as_str().unwrap();

    let found = call(&e, "memory.search", json!({ "query": "kubernetes" })).expect("search");
    assert_eq!(
        found["count"], 1,
        "a word that lives only in a frontmatter list item must still find the doc: {found}"
    );

    let whole = call(&e, "memory.get", json!({ "id": id })).expect("memory.get");
    assert_eq!(
        whole["body"].as_str().unwrap(),
        raw_body,
        "memory.get must return the body exactly as written"
    );
}

/// `memory.update`'s index gets the same treatment as `memory.add`'s: a doc
/// corrected to open with a fresh frontmatter block must not reintroduce the
/// snippet leak — but `memory.get` must still see the correction exactly as
/// given, fence and all.
#[test]
fn memory_update_reindexes_a_newly_added_frontmatter_block_without_rewriting_it() {
    let e = engine();
    let added = call(
        &e,
        "memory.add",
        json!({ "title": "runbook", "body": "v1 of the deploy steps" }),
    )
    .expect("add");
    let id = added["id"].as_str().unwrap().to_string();

    call(
        &e,
        "memory.update",
        json!({
            "id": id,
            "body": "---\nauthor: infra\n---\nv2 of the deploy steps",
        }),
    )
    .expect("update");

    let fetched = call(&e, "memory.get", json!({ "id": id })).expect("get");
    let body = fetched["body"].as_str().unwrap();
    assert!(
        body.contains("---") && body.contains("author: infra"),
        "the stored body must stay exactly what memory.update was given: {body:?}"
    );

    let found = call(&e, "memory.search", json!({ "query": "infra" })).expect("search");
    assert_eq!(
        found["count"], 1,
        "a word that lives only in the new frontmatter must still find the doc: {found}"
    );
    let snippet = found["hits"][0]["snippet"].as_str().unwrap();
    assert!(
        !snippet.contains("---"),
        "a frontmatter delimiter leaked into the reindexed snippet: {snippet:?}"
    );
}

/// `include_unscoped` widens a project scope to documents belonging to NO
/// project — never to documents belonging to ANOTHER one (D136).
#[test]
fn include_unscoped_admits_global_docs_and_still_excludes_other_projects() {
    let e = engine();
    for (title, project) in [
        ("alpha note", Some("alpha")),
        ("beta note", Some("beta")),
        ("global note", None),
    ] {
        let mut params = json!({ "title": title, "body": "retries are bounded and logged" });
        if let Some(p) = project {
            params["project"] = json!(p);
        }
        call(&e, "memory.add", params).expect("doc");
    }

    let titles = |v: &Value| -> Vec<String> {
        let mut t: Vec<String> = v["hits"]
            .as_array()
            .unwrap()
            .iter()
            .map(|h| h["title"].as_str().unwrap().to_string())
            .collect();
        t.sort();
        t
    };

    let strict = call(
        &e,
        "memory.search",
        json!({ "query": "retries", "project": "alpha" }),
    )
    .expect("strict");
    assert_eq!(titles(&strict), ["alpha note"], "D115's scope is unchanged");

    let widened = call(
        &e,
        "memory.search",
        json!({ "query": "retries", "project": "alpha", "include_unscoped": true }),
    )
    .expect("widened");
    assert_eq!(
        titles(&widened),
        ["alpha note", "global note"],
        "the global doc joins; beta's does not"
    );
}

/// With no `project` there is nothing to widen from, and a caller who sent
/// this believes a scope is being applied (D33).
#[test]
fn include_unscoped_without_a_project_is_refused() {
    let e = engine();
    let err = call(
        &e,
        "memory.search",
        json!({ "query": "retries", "include_unscoped": true }),
    )
    .expect_err("a value that changes nothing is refused, not ignored");
    assert_eq!(err.code, ErrorCode::BadRequest);
    assert!(
        err.message.contains("project"),
        "the refusal names what is missing: {}",
        err.message
    );
}

// ---- #101/D156: standing docs ----------------------------------------------

/// The `id` of every doc a `memory.list` page carries, in order.
fn listed_ids(out: &Value) -> Vec<String> {
    out["docs"]
        .as_array()
        .expect("a list page carries a docs array")
        .iter()
        .map(|d| d["id"].as_str().expect("every row has an id").to_string())
        .collect()
}

/// D250: four docs, one per scope, so every filter below has an answer that
/// tells the combinations apart.
fn scoped_docs(e: &Engine) {
    for (title, project, standing) in [
        ("alpha rule", Some("alpha"), true),
        ("beta rule", Some("beta"), true),
        ("global rule", None, true),
        ("global plain", None, false),
    ] {
        call(
            e,
            "memory.add",
            json!({ "title": title, "body": "b", "project": project, "standing": standing }),
        )
        .expect("memory.add");
    }
}

fn listed_titles(out: &Value) -> Vec<String> {
    let mut t: Vec<String> = out["docs"]
        .as_array()
        .expect("docs")
        .iter()
        .map(|d| d["title"].as_str().expect("title").to_string())
        .collect();
    t.sort();
    t
}

/// D250: omitting `project` keeps the whole-store meaning, whatever the new
/// flags' absence implies.
#[test]
fn memory_list_without_project_or_the_new_flags_lists_the_whole_store() {
    let e = engine();
    scoped_docs(&e);
    let out = call(&e, "memory.list", json!({})).expect("list");
    assert_eq!(out["total"], 4, "{out}");
    let out = call(&e, "memory.list", json!({ "project": "alpha" })).expect("list");
    assert_eq!(
        listed_titles(&out),
        vec!["alpha rule"],
        "strict scope stays: {out}"
    );
}

#[test]
fn memory_list_include_unscoped_adds_unscoped_docs_to_the_project_and_no_other() {
    let e = engine();
    scoped_docs(&e);
    let out = call(
        &e,
        "memory.list",
        json!({ "project": "alpha", "include_unscoped": true }),
    )
    .expect("list");
    assert_eq!(
        listed_titles(&out),
        vec!["alpha rule", "global plain", "global rule"],
        "{out}"
    );
    assert_eq!(out["total"], 3, "{out}");
    let out = call(
        &e,
        "memory.list",
        json!({ "project": "alpha", "include_unscoped": true, "standing": true }),
    )
    .expect("list");
    assert_eq!(
        listed_titles(&out),
        vec!["alpha rule", "global rule"],
        "{out}"
    );
}

#[test]
fn memory_list_include_unscoped_without_a_project_is_refused_like_search() {
    let e = engine();
    let err = call(&e, "memory.list", json!({ "include_unscoped": true }))
        .expect_err("nothing to widen from");
    assert_eq!(err.code, ErrorCode::BadRequest);
    assert!(
        err.message.contains("needs a `project` to widen from"),
        "{}",
        err.message
    );
}

#[test]
fn memory_list_unscoped_only_lists_docs_with_no_project() {
    let e = engine();
    scoped_docs(&e);
    let out = call(&e, "memory.list", json!({ "unscoped_only": true })).expect("list");
    assert_eq!(
        listed_titles(&out),
        vec!["global plain", "global rule"],
        "{out}"
    );
    assert_eq!(out["total"], 2, "{out}");
    let out = call(
        &e,
        "memory.list",
        json!({ "unscoped_only": true, "standing": true }),
    )
    .expect("list");
    assert_eq!(listed_titles(&out), vec!["global rule"], "{out}");
}

#[test]
fn memory_list_unscoped_only_with_a_project_is_refused() {
    let e = engine();
    let err = call(
        &e,
        "memory.list",
        json!({ "unscoped_only": true, "project": "alpha" }),
    )
    .expect_err("contradiction");
    assert_eq!(err.code, ErrorCode::BadRequest);
    assert!(
        err.message.contains("cannot be combined with `project`"),
        "{}",
        err.message
    );
}

#[test]
fn memory_list_unscoped_only_with_include_unscoped_is_refused() {
    let e = engine();
    let err = call(
        &e,
        "memory.list",
        json!({ "unscoped_only": true, "include_unscoped": true }),
    )
    .expect_err("contradiction");
    assert_eq!(err.code, ErrorCode::BadRequest);
    assert!(
        err.message
            .contains("cannot be combined with `include_unscoped`"),
        "{}",
        err.message
    );
}

/// #101/D156: a correction given once ("no em-dashes in commits") has to be
/// readable in every later session, and neither of memory's two reads can
/// promise that on its own — keyword search never matches a rule that is not
/// about the task's topic, and a newest-first list drops it the moment newer
/// docs exist. `standing` is the third axis: a flag the caller sets, filters
/// on, and clears when the rule stops holding.
///
/// All four halves in one test because they are one round trip: what `add`
/// stored is what `get` echoes, what `list` filters on, and what `update`
/// retracts — a flag that survived each call in isolation but not the
/// sequence would still be useless.
#[test]
fn a_standing_doc_is_stored_flipped_with_a_rev_bump_and_listed_by_the_flag() {
    let e = engine();
    let ruling = call(
        &e,
        "memory.add",
        json!({
            "title": "commits carry no em-dash",
            "body": "spell it as two words or a comma",
            "standing": true,
        }),
    )
    .expect("memory.add");
    assert_eq!(ruling["standing"], json!(true), "{ruling}");
    assert!(
        ruling.get("hint").is_none(),
        "one standing doc is under any cap, so the consolidation hint must be ABSENT: {ruling}"
    );
    let ordinary = call(
        &e,
        "memory.add",
        json!({ "title": "ADR 12", "body": "we chose SELECT FOR UPDATE" }),
    )
    .expect("memory.add");
    assert_eq!(
        ordinary["standing"],
        json!(false),
        "omitting the flag must store an ordinary doc: {ordinary}"
    );

    let standing_id = ruling["id"].as_str().expect("an id").to_string();
    let ordinary_id = ordinary["id"].as_str().expect("an id").to_string();
    let read = call(&e, "memory.get", json!({ "id": standing_id })).expect("get");
    assert_eq!(read["standing"], json!(true), "{read}");
    assert_eq!(read["_rev"], json!(0), "a fresh doc is at rev 0: {read}");
    let read_other = call(&e, "memory.get", json!({ "id": ordinary_id })).expect("get");
    assert_eq!(read_other["standing"], json!(false), "{read_other}");

    let only_standing = call(&e, "memory.list", json!({ "standing": true })).expect("list");
    assert_eq!(listed_ids(&only_standing), vec![standing_id.clone()]);
    assert_eq!(only_standing["total"], 1, "{only_standing}");
    let only_ordinary = call(&e, "memory.list", json!({ "standing": false })).expect("list");
    assert_eq!(listed_ids(&only_ordinary), vec![ordinary_id.clone()]);
    let everything = call(&e, "memory.list", json!({})).expect("list");
    assert_eq!(
        everything["total"], 2,
        "an omitted filter is not `standing:false`: {everything}"
    );
    assert!(
        everything["docs"]
            .as_array()
            .expect("docs")
            .iter()
            .all(|d| d["standing"].is_boolean()),
        "every row states the flag, filtered or not: {everything}"
    );

    // Retraction is an ordinary update: it bumps `rev` like every other one,
    // so a concurrent `expected_rev` still conflicts instead of clobbering.
    let retracted = call(
        &e,
        "memory.update",
        json!({ "id": standing_id, "standing": false }),
    )
    .expect("an update naming ONLY `standing` is a complete request");
    assert_eq!(retracted["standing"], json!(false), "{retracted}");
    assert_eq!(
        retracted["_rev"],
        json!(1),
        "a flip is a revision of the doc: {retracted}"
    );
    let after = call(&e, "memory.list", json!({ "standing": true })).expect("list");
    assert_eq!(
        after["total"], 0,
        "the retracted doc must leave the standing set: {after}"
    );

    // The refusal still bites when NOTHING is named — `standing` joined the
    // "at least one of" set, it did not dissolve it.
    let err = call(&e, "memory.update", json!({ "id": standing_id }))
        .expect_err("an update that changes nothing is refused");
    assert_eq!(err.code, ErrorCode::BadRequest);
    assert!(
        err.message.contains("standing"),
        "the refusal must name every field that would have counted: {}",
        err.message
    );
}

/// The export is the self-contained backup (D12/D37), so a standing doc that
/// came back ordinary would silently drop every user correction a restore was
/// supposed to save — the omission shape D37 fixed for projects and a review
/// fixed for docs, one column in.
#[test]
fn standing_survives_a_store_export_import_round_trip() {
    let e1 = engine();
    call(
        &e1,
        "memory.add",
        json!({ "title": "Runbook", "body": "the standing needle", "standing": true }),
    )
    .unwrap();
    let doc = call(&e1, "store.export", json!({})).unwrap();
    assert_eq!(
        doc["docs"][0]["standing"],
        json!(true),
        "the exported row carries the flag: {}",
        doc["docs"]
    );

    let e2 = engine();
    call(&e2, "store.import", doc).expect("import into a fresh store");
    let restored = call(&e2, "memory.list", json!({ "standing": true })).expect("list");
    assert_eq!(
        restored["total"], 1,
        "a restored standing doc is still standing: {restored}"
    );
    let id = restored["docs"][0]["id"]
        .as_str()
        .expect("an id")
        .to_string();
    assert_eq!(
        call(&e2, "memory.get", json!({ "id": id })).unwrap()["standing"],
        json!(true)
    );

    // A document written before the flag existed says nothing about it, and
    // must restore as ordinary memory rather than as a standing order nobody
    // issued.
    let e3 = engine();
    call(
        &e3,
        "store.import",
        json!({
            "tasks": [],
            "docs": [{ "title": "Legacy", "body": "no standing key here" }],
        }),
    )
    .expect("a legacy document still imports");
    let legacy = call(&e3, "memory.list", json!({})).expect("list");
    assert_eq!(
        legacy["docs"][0]["standing"],
        json!(false),
        "an absent key is not a standing doc: {legacy}"
    );
}

/// A standing doc is re-read every session, so the pile is what fails, not a
/// missing entry. Past the soft cap the add says so — once, on the response
/// that crossed it — and still stores the doc: the engine cannot know which of
/// sixteen rulings is the redundant one, and refusing a correction is worse
/// than carrying one line too many.
#[test]
fn the_standing_soft_cap_puts_a_hint_on_the_add_response() {
    let e = engine();
    let cap = tasqx_core::engine::STANDING_SOFT_CAP;
    let mut last = Value::Null;
    for i in 0..=cap {
        last = call(
            &e,
            "memory.add",
            json!({ "title": format!("ruling {i}"), "body": "one line", "standing": true }),
        )
        .expect("memory.add");
        if i + 1 == cap {
            assert!(
                last.get("hint").is_none(),
                "the add that lands exactly ON the cap is not over it: {last}"
            );
        }
    }
    assert!(
        last["hint"]
            .as_str()
            .is_some_and(|h| h.contains("standing")),
        "the add past the cap must carry a string hint naming what to do: {last}"
    );

    // Counted per scope, not per store: a project holding one standing doc is
    // nowhere near its own cap, whatever the unscoped pile above is doing.
    let scoped = call(
        &e,
        "memory.add",
        json!({
            "title": "alpha's rule",
            "body": "one line",
            "standing": true,
            "project": "alpha",
        }),
    )
    .expect("memory.add");
    assert!(
        scoped.get("hint").is_none(),
        "the unscoped pile must not be counted against a project: {scoped}"
    );
}

/// D249: a standing doc's title is what a session sees when the handshake
/// overflows, so one over `STANDING_TITLE_MAX` bytes earns a `warnings` entry
/// on the write that made it so. Never a refusal, and silent for any write
/// that leaves a legacy long title alone.
fn long_title() -> String {
    "x".repeat(tasqx_core::engine::STANDING_TITLE_MAX + 1)
}

fn has_title_warning(v: &Value) -> bool {
    v["warnings"].as_array().is_some_and(|w| {
        w.iter()
            .any(|s| s.as_str().is_some_and(|s| s.contains("bytes")))
    })
}

fn add_doc(e: &Engine, title: &str, standing: bool) -> Value {
    call(
        e,
        "memory.add",
        json!({ "title": title, "body": "one line", "standing": standing }),
    )
    .expect("memory.add")
}

fn doc_id(v: &Value) -> String {
    v["id"].as_str().unwrap().to_string()
}

#[test]
fn a_standing_add_with_a_long_title_warns_and_still_stores() {
    let e = engine();
    let r = add_doc(&e, &long_title(), true);
    assert!(has_title_warning(&r), "{r}");
    assert!(r["id"].is_string(), "{r}");
    // Not standing: an ordinary doc's title is not the handshake's business.
    assert!(add_doc(&e, &long_title(), false).get("warnings").is_none());
}

#[test]
fn a_title_of_exactly_the_limit_does_not_warn_and_bytes_are_what_count() {
    let e = engine();
    let max = tasqx_core::engine::STANDING_TITLE_MAX;
    assert!(add_doc(&e, &"x".repeat(max), true)
        .get("warnings")
        .is_none());
    // 60 two-byte chars are 120 bytes: at the limit. 61 are 122, over it,
    // though both are far under 120 characters.
    let at = add_doc(&e, &"é".repeat(max / 2), true);
    assert!(at.get("warnings").is_none(), "{at}");
    let over = add_doc(&e, &"é".repeat(max / 2 + 1), true);
    assert!(has_title_warning(&over), "{over}");
}

#[test]
fn a_title_change_on_a_standing_doc_warns() {
    let e = engine();
    let id = doc_id(&add_doc(&e, "short", true));
    let r = call(
        &e,
        "memory.update",
        json!({ "id": id, "title": long_title() }),
    )
    .expect("update");
    assert!(has_title_warning(&r), "{r}");
    let ok = call(
        &e,
        "memory.update",
        json!({ "id": id, "title": "short again" }),
    )
    .expect("update");
    assert!(ok.get("warnings").is_none(), "{ok}");
}

#[test]
fn a_title_change_on_a_non_standing_doc_does_not_warn() {
    let e = engine();
    let id = doc_id(&add_doc(&e, "short", false));
    let r = call(
        &e,
        "memory.update",
        json!({ "id": id, "title": long_title() }),
    )
    .expect("update");
    assert!(r.get("warnings").is_none(), "{r}");
}

#[test]
fn setting_standing_on_a_long_titled_doc_warns_and_clearing_never_does() {
    let e = engine();
    let id = doc_id(&add_doc(&e, &long_title(), false));
    let r = call(&e, "memory.update", json!({ "id": id, "standing": true })).expect("update");
    assert!(has_title_warning(&r), "{r}");
    // Clearing, even with a long title in the same call.
    let c = call(
        &e,
        "memory.update",
        json!({ "id": id, "standing": false, "title": format!("{}!", long_title()) }),
    )
    .expect("update");
    assert!(c.get("warnings").is_none(), "{c}");
}

#[test]
fn a_body_only_update_of_a_legacy_long_titled_standing_doc_does_not_warn() {
    let e = engine();
    let id = doc_id(&add_doc(&e, &long_title(), true));
    let r = call(&e, "memory.update", json!({ "id": id, "body": "new body" })).expect("update");
    assert!(r.get("warnings").is_none(), "{r}");
    // Setting standing true on a doc that already is one is not a change.
    let s = call(&e, "memory.update", json!({ "id": id, "standing": true })).expect("update");
    assert!(s.get("warnings").is_none(), "{s}");
}

/// `memory.search` unions docs with annotations, and only one of the two has
/// the flag — an annotation's "standing" would be a claim about a note on a
/// task. The column is on both arms because the UNION needs it; the value is
/// `null` on the half that cannot have one.
#[test]
fn a_search_hit_echoes_standing_on_docs_and_null_on_annotations() {
    let e = engine();
    call(
        &e,
        "memory.add",
        json!({ "title": "the ruling", "body": "the shibboleth is here", "standing": true }),
    )
    .unwrap();
    let t = call(&e, "task.add", json!({ "title": "Ship" })).unwrap();
    call(
        &e,
        "annotation.add",
        json!({ "ref": t["short_id"], "body": "the shibboleth again" }),
    )
    .unwrap();

    let found = call(&e, "memory.search", json!({ "query": "shibboleth" })).expect("search");
    assert_eq!(found["count"], 2, "{found}");
    let hits = found["hits"].as_array().expect("hits");
    let doc_hit = hits.iter().find(|h| h["kind"] == "doc").expect("a doc hit");
    let ann_hit = hits
        .iter()
        .find(|h| h["kind"] == "annotation")
        .expect("an annotation hit");
    assert_eq!(doc_hit["standing"], json!(true), "{doc_hit}");
    assert_eq!(
        ann_hit["standing"],
        Value::Null,
        "an annotation has no flag to report, and says so: {ann_hit}"
    );
}

/// #807: the Memory Explorer's date filter needs a date on every hit. A doc
/// hit carries the doc's `modified`; an annotation, which has no
/// modified time, its `created` — the way `graph.query` dates a node.
#[test]
fn a_search_hit_carries_modified_on_docs_and_annotations() {
    let e = engine();
    let d = call(
        &e,
        "memory.add",
        json!({ "title": "the ruling", "body": "the shibboleth is here" }),
    )
    .unwrap();
    let t = call(&e, "task.add", json!({ "title": "Ship" })).unwrap();
    let a = call(
        &e,
        "annotation.add",
        json!({ "ref": t["short_id"], "body": "the shibboleth again" }),
    )
    .unwrap();
    let doc = call(&e, "memory.get", json!({ "id": d["id"] })).unwrap();

    let found = call(&e, "memory.search", json!({ "query": "shibboleth" })).expect("search");
    let hits = found["hits"].as_array().expect("hits");
    let doc_hit = hits.iter().find(|h| h["kind"] == "doc").expect("a doc hit");
    let ann_hit = hits
        .iter()
        .find(|h| h["kind"] == "annotation")
        .expect("an annotation hit");
    assert_eq!(doc_hit["modified"], doc["modified"], "{doc_hit}");
    assert!(
        ann_hit["modified"].as_str().is_some_and(|m| !m.is_empty()),
        "{ann_hit} ({a})"
    );

    // A hit only meaning finds is read by id and dated the same way.
    let by_meaning = call(
        &e,
        "memory.search",
        json!({ "query": "shibboleth", "mode": "semantic" }),
    );
    if let Ok(r) = by_meaning {
        for h in r["hits"].as_array().into_iter().flatten() {
            assert!(h["modified"].is_string(), "{h}");
        }
    }
}

/// `memory.import` replaces by `source` (#178/#198), and a re-imported
/// directory carries no opinion about whether a doc is standing — the flag
/// was set by a person through `memory.update`, and a re-run that silently
/// cleared it would retract a ruling nobody retracted.
#[test]
fn memory_import_by_source_keeps_the_standing_flag_on_a_replace() {
    let e = engine();
    let added = call(
        &e,
        "memory.add",
        json!({ "title": "X", "body": "first body", "source": "x.md", "standing": true }),
    )
    .unwrap();
    let id = added["id"].as_str().expect("an id").to_string();

    call(
        &e,
        "memory.import",
        json!({ "docs": [{ "title": "X", "body": "edited body", "source": "x.md" }] }),
    )
    .expect("re-import the same source");

    let after = call(&e, "memory.get", json!({ "id": id })).expect("the id survives a replace");
    assert_eq!(
        after["standing"],
        json!(true),
        "the re-import must not clear a flag it never mentioned: {after}"
    );
    assert_eq!(after["body"], "edited body", "{after}");
    assert_eq!(
        after["_rev"],
        json!(1),
        "a source-replace is still a revision (D143): {after}"
    );
}

/// D174 (task #85): `source` is a doc's identity, so `memory.add` refuses a
/// source another doc already holds — before it, the second add landed and
/// `memory.import`'s replace lookup then picked one of the two at random,
/// leaving the other at stale text and rev.
#[test]
fn memory_add_refuses_a_source_another_doc_already_holds() {
    let e = engine();
    let first = call(
        &e,
        "memory.add",
        json!({ "title": "Deploy", "body": "v1", "source": "docs/deploy.md" }),
    )
    .unwrap();
    let first_id = first["id"].as_str().unwrap();

    let err = call(
        &e,
        "memory.add",
        json!({ "title": "Deploy again", "body": "v2", "source": "docs/deploy.md" }),
    )
    .expect_err("a second doc must not take a source another doc holds");
    assert_eq!(err.code, ErrorCode::Conflict, "{}", err.message);
    assert!(
        err.message.contains(first_id) && err.message.contains("docs/deploy.md"),
        "the refusal must name the holder and the source: {}",
        err.message
    );
    let listed = call(&e, "memory.list", json!({})).unwrap();
    assert_eq!(
        listed["total"], 1,
        "the refused add wrote nothing: {listed}"
    );

    // No source at all is not an identity: any number of those coexist.
    for _ in 0..2 {
        call(
            &e,
            "memory.add",
            json!({ "title": "loose", "body": "note" }),
        )
        .unwrap();
    }
}

/// D174: `memory.update` refuses to move a doc onto a source a DIFFERENT doc
/// holds, and re-stating the doc's own source is not a conflict.
#[test]
fn memory_update_refuses_a_source_another_doc_already_holds() {
    let e = engine();
    let a = call(
        &e,
        "memory.add",
        json!({ "title": "A", "body": "a", "source": "a.md" }),
    )
    .unwrap();
    let a_id = a["id"].as_str().unwrap();
    let b = call(
        &e,
        "memory.add",
        json!({ "title": "B", "body": "b", "source": "b.md" }),
    )
    .unwrap();
    let b_id = b["id"].as_str().unwrap();

    let err = call(&e, "memory.update", json!({ "id": b_id, "source": "a.md" }))
        .expect_err("B must not take A's source");
    assert_eq!(err.code, ErrorCode::Conflict, "{}", err.message);
    assert!(
        err.message.contains(a_id) && err.message.contains("a.md"),
        "the refusal must name the holder and the source: {}",
        err.message
    );
    let b_after = call(&e, "memory.get", json!({ "id": b_id })).unwrap();
    assert_eq!(b_after["source"], "b.md", "{b_after}");
    assert_eq!(
        b_after["_rev"], 0,
        "a refused update is no revision: {b_after}"
    );

    let same = call(
        &e,
        "memory.update",
        json!({ "id": a_id, "source": "a.md", "body": "a2" }),
    )
    .expect("a doc keeps its own source");
    assert_eq!(same["source"], "a.md", "{same}");
}

/// D174: one `memory.import` batch naming the same source twice used to
/// insert the first entry and then replace it with the second, answering
/// `imported: 2, replaced: 1` for ONE id. The batch is refused instead,
/// naming the source, and nothing from it lands.
#[test]
fn memory_import_refuses_a_batch_that_names_one_source_twice() {
    let e = engine();
    let err = call(
        &e,
        "memory.import",
        json!({ "docs": [
            { "title": "one", "body": "first", "source": "dup.md" },
            { "title": "other", "body": "fine", "source": "ok.md" },
            { "title": "two", "body": "second", "source": "dup.md" }
        ] }),
    )
    .expect_err("a batch carrying one source twice must be refused");
    assert_eq!(err.code, ErrorCode::BadRequest, "{}", err.message);
    assert!(
        err.message.contains("dup.md") && !err.message.contains("ok.md"),
        "the refusal must name the duplicated source and only it: {}",
        err.message
    );
    let listed = call(&e, "memory.list", json!({})).unwrap();
    assert_eq!(
        listed["total"], 0,
        "a refused batch writes nothing: {listed}"
    );
}

/// D183 amends D174 at this one door: `store.import` restoring a doc whose
/// source a DIFFERENT id already holds MERGES it onto that doc — two machines
/// that each imported the same file hold it under two minted ids, and that is
/// one doc, not a conflict. The other two doors still refuse (below), and
/// re-importing the holder itself (same id) still upserts.
#[test]
fn store_import_merges_a_doc_whose_source_another_id_holds() {
    let e = engine();
    let mine = call(
        &e,
        "memory.add",
        json!({ "title": "Deploy", "body": "here", "source": "docs/deploy.md" }),
    )
    .unwrap();
    let mine_id = mine["id"].as_str().unwrap().to_string();

    const THEIRS: &str = "0193aaaa-0000-7000-8000-00000000d0c5";
    let r = call(
        &e,
        "store.import",
        json!({ "tasks": [], "docs": [
            { "id": THEIRS, "title": "Deploy", "body": "there", "source": "docs/deploy.md",
              "modified": "2099-01-01T00:00:00Z" }
        ] }),
    )
    .expect("a second id merges onto the doc holding the source");
    assert_eq!(
        r["docs_merged"],
        json!([{
            "source": "docs/deploy.md",
            "kept_id": mine_id,
            "dropped_id": THEIRS,
            "took": "payload",
        }]),
        "{r}"
    );
    let listed = call(&e, "memory.list", json!({})).unwrap();
    assert_eq!(listed["total"], 1, "one source is one doc: {listed}");
    let kept = call(&e, "memory.get", json!({ "id": mine_id })).unwrap();
    assert_eq!(kept["body"], json!("there"), "the later copy won: {kept}");

    call(
        &e,
        "store.import",
        json!({ "tasks": [], "docs": [
            { "id": mine_id, "title": "Deploy", "body": "restored", "source": "docs/deploy.md",
              "_rev": 9 }
        ] }),
    )
    .expect("the holder itself re-imports over its own row");
}

/// D257: D183's source merge folds only when the two docs' projects agree
/// (equal, or null on either side). Two different projects sharing one bare
/// legacy key (`README.md`) are two different files: the import is refused
/// whole, the message names the source, both ids, both projects and the
/// `memory update` remedy, and nothing is written — also on a dry run.
#[test]
fn store_import_refuses_a_source_merge_across_two_projects() {
    let e = engine();
    for name in ["alpha", "beta"] {
        call(&e, "project.create", json!({ "name": name })).unwrap();
    }
    let mine = call(
        &e,
        "memory.add",
        json!({ "title": "R", "body": "alpha text", "source": "README.md", "project": "alpha" }),
    )
    .unwrap();
    let mine_id = mine["id"].as_str().unwrap().to_string();
    const THEIRS: &str = "0193aaaa-0000-7000-8000-00000000d0c6";
    let payload = |extra: Value| {
        let mut p = json!({ "tasks": [], "docs": [
            { "id": THEIRS, "title": "R", "body": "beta text", "source": "README.md",
              "project": "beta", "modified": "2099-01-01T00:00:00Z" }
        ] });
        if extra.is_object() {
            p["dry_run"] = extra["dry_run"].clone();
        }
        p
    };
    for extra in [json!({ "dry_run": true }), json!({})] {
        let err = call(&e, "store.import", payload(extra))
            .expect_err("two projects must not fold one source");
        assert_eq!(err.code, ErrorCode::Conflict, "{}", err.message);
        for want in [
            "README.md",
            mine_id.as_str(),
            THEIRS,
            "alpha",
            "beta",
            // No origin on the stored doc: the machine-neutral remedy.
            "tasqx memory refresh",
            &format!("tasqx memory update {mine_id} --source <checkout dir>/README.md"),
        ] {
            assert!(
                err.message.contains(want),
                "missing {want:?}: {}",
                err.message
            );
        }
    }
    let kept = call(&e, "memory.get", json!({ "id": mine_id })).unwrap();
    assert_eq!(kept["body"], "alpha text", "{kept}");
    assert_eq!(kept["project"], "alpha", "{kept}");
    assert_eq!(call(&e, "memory.list", json!({})).unwrap()["total"], 1);
}

/// D257: the same project folds, and so does null on either side.
#[test]
fn store_import_still_merges_when_the_projects_agree_or_one_is_null() {
    for (stored, incoming) in [
        (Some("alpha"), Some("alpha")),
        (None, Some("alpha")),
        (Some("alpha"), None),
        (None, None),
    ] {
        let e = engine();
        call(&e, "project.create", json!({ "name": "alpha" })).unwrap();
        let mut add = json!({ "title": "R", "body": "mine", "source": "README.md" });
        if let Some(pr) = stored {
            add["project"] = json!(pr);
        }
        let mine = call(&e, "memory.add", add).unwrap();
        let mut doc = json!({ "id": "0193aaaa-0000-7000-8000-00000000d0c7", "title": "R",
            "body": "theirs", "source": "README.md", "modified": "2099-01-01T00:00:00Z" });
        if let Some(pr) = incoming {
            doc["project"] = json!(pr);
        }
        let r = call(&e, "store.import", json!({ "tasks": [], "docs": [doc] }))
            .unwrap_or_else(|er| panic!("{stored:?}/{incoming:?} must fold: {}", er.message));
        assert_eq!(r["docs_merged"][0]["kept_id"], mine["id"], "{r}");
    }
}

/// D174: an empty-string source is no identity — it is exactly as unsourced
/// as NULL for uniqueness, so two docs may both carry `""`. What is stored is
/// left alone (normalisation is task #81's).
#[test]
fn memory_add_lets_two_docs_share_an_empty_source() {
    let e = engine();
    for title in ["one", "two"] {
        call(
            &e,
            "memory.add",
            json!({ "title": title, "body": "b", "source": "" }),
        )
        .expect("an empty source is not held by anyone");
    }
    let listed = call(&e, "memory.list", json!({})).unwrap();
    assert_eq!(listed["total"], 2, "{listed}");
}

/// #788/D180: a doc imported from a file remembers which file and what it
/// looked like — and remembers only THIS read of it. The three columns go
/// into the upsert's SET list plainly, unlike `standing` and `project`, so a
/// re-import with new numbers overwrites them and a re-import carrying none
/// nulls them out. A row left holding a path from an import that happened on
/// another machine would make the freshness check (#789) compare a doc
/// against a file that is not the one it came from.
#[test]
fn memory_import_stores_the_origin_file_and_every_reimport_restates_it() {
    let e = engine();
    let import =
        |doc: Value| call(&e, "memory.import", json!({ "docs": [doc] })).expect("import one doc");
    let origin = |id: &str| {
        let got = call(&e, "memory.get", json!({ "id": id })).expect("read the doc back");
        json!([got["origin_path"], got["origin_mtime"], got["origin_size"]])
    };

    let first = import(json!({
        "title": "A",
        "body": "first body",
        "source": "docs/a.md",
        "origin_path": "/repo/docs/a.md",
        "origin_mtime": 1_757_000_000i64,
        "origin_size": 10i64,
    }));
    let id = first["docs"][0]["id"].as_str().expect("an id").to_string();
    assert_eq!(
        origin(&id),
        json!(["/repo/docs/a.md", 1_757_000_000i64, 10i64]),
        "the import must store all three as given"
    );

    import(json!({
        "title": "A",
        "body": "edited body",
        "source": "docs/a.md",
        "origin_path": "/elsewhere/docs/a.md",
        "origin_mtime": 1_757_009_999i64,
        "origin_size": 11i64,
    }));
    assert_eq!(
        origin(&id),
        json!(["/elsewhere/docs/a.md", 1_757_009_999i64, 11i64]),
        "a re-import describes the file it just read, not the one before it"
    );

    import(json!({ "title": "A", "body": "edited again", "source": "docs/a.md" }));
    assert_eq!(
        origin(&id),
        json!([Value::Null, Value::Null, Value::Null]),
        "a re-import that names no origin must leave none behind"
    );
}

/// #788/D180: `memory.add` has no file behind it, so it leaves the three
/// columns null rather than inventing an origin — and `memory.import` refuses
/// an origin field of the wrong type by naming it, instead of storing a
/// string where a freshness check will later expect a number.
#[test]
fn memory_add_never_sets_an_origin_and_a_wrong_typed_one_is_refused() {
    let e = engine();
    let added = call(
        &e,
        "memory.add",
        json!({ "title": "hand-written", "body": "no file behind it", "source": "x.md" }),
    )
    .expect("add a doc");
    let got = call(&e, "memory.get", json!({ "id": added["id"] })).expect("read it back");
    for key in ["origin_path", "origin_mtime", "origin_size"] {
        // Present and null, not absent: `Value::Null` is also what indexing a
        // key that was never emitted answers, so the presence is the claim.
        assert_eq!(
            got.get(key),
            Some(&Value::Null),
            "{key} on a hand-written doc: {got}"
        );
    }

    for (key, bad, expected) in [
        ("origin_path", json!(7), "a string"),
        ("origin_mtime", json!("yesterday"), "an integer"),
        ("origin_size", json!("10"), "an integer"),
    ] {
        let mut doc = json!({ "title": "A", "body": "b", "source": "docs/a.md" });
        doc[key] = bad;
        let err = call(&e, "memory.import", json!({ "docs": [doc] }))
            .expect_err("a wrong-typed origin field is a bad request");
        assert_eq!(err.code, ErrorCode::BadRequest, "{key}: {err:?}");
        // The type, not just the key: an "unknown field" refusal also names
        // the key, and a build that had never heard of `origin_mtime` would
        // otherwise pass this as if it were validating the value.
        assert!(
            err.message.contains(key) && err.message.contains(expected),
            "the refusal must say `{key}` must be {expected}: {}",
            err.message
        );
    }
}

// ---- memory.refresh (#789) --------------------------------------------------

/// A scratch directory of markdown files, and the docs they import as.
///
/// Every refresh test needs the same three steps — write files, import them
/// with the origin metadata the CLI's importer would send (D180), then change
/// something on disk — and the metadata is the half that is easy to get
/// subtly wrong in each test separately.
struct OriginFixture {
    dir: std::path::PathBuf,
}

impl OriginFixture {
    fn new(name: &str) -> Self {
        static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("tasqx-refresh-{name}-{}-{seq}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("scratch dir");
        Self { dir }
    }

    fn write(&self, name: &str, text: &str) -> std::path::PathBuf {
        let path = self.dir.join(name);
        std::fs::write(&path, text).expect("write a doc file");
        path
    }

    /// One `memory.import` entry for `path`, exactly as the CLI's importer
    /// builds it: title and body off the file, `source` the repo-relative
    /// spelling, and all three origin columns from this read of it.
    fn doc(&self, path: &std::path::Path) -> Value {
        let text = std::fs::read_to_string(path).expect("read the file back");
        let title = text
            .lines()
            .find_map(|l| l.strip_prefix("# "))
            .expect("the fixture files all open with a heading");
        let meta = std::fs::metadata(path).expect("metadata");
        json!({
            "title": title,
            "body": text,
            "source": format!("docs/{}", path.file_name().unwrap().to_string_lossy()),
            "origin_path": path.to_string_lossy(),
            "origin_mtime": tasqx_core::memory_doc::unix_seconds(&meta).expect("an mtime"),
            "origin_size": meta.len(),
        })
    }
}

impl Drop for OriginFixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// The doc's `(rev, body, origin_mtime, origin_size)`, as the store holds it.
fn doc_state(e: &Engine, id: &str) -> Value {
    let got = call(e, "memory.get", json!({ "id": id })).expect("read the doc back");
    json!([
        got["_rev"],
        got["body"],
        got["origin_mtime"],
        got["origin_size"]
    ])
}

/// #789/D180: the point of recording an origin. A file edited after it was
/// imported is re-read and the doc rewritten in place — same id, new body,
/// `rev` bumped (D143) — and the three origin columns restated from the read
/// that just happened, so the NEXT sweep compares against the bytes now
/// stored instead of refreshing the same doc forever.
#[test]
fn memory_refresh_reimports_a_doc_whose_file_changed_and_restates_its_origin() {
    let e = engine();
    let files = OriginFixture::new("edited");
    let file = files.write("a.md", "# A\n\nbefore");
    let imported =
        call(&e, "memory.import", json!({ "docs": [files.doc(&file)] })).expect("import the doc");
    let id = imported["docs"][0]["id"]
        .as_str()
        .expect("an id")
        .to_string();
    let before = doc_state(&e, &id);

    std::fs::write(&file, "# A\n\nafter, and longer than before").expect("edit the file");
    let out = call(&e, "memory.refresh", json!({})).expect("refresh");

    assert_eq!(out["checked"], 1, "{out}");
    assert_eq!(out["unchanged"], 0, "{out}");
    assert_eq!(out["missing"], json!([]), "{out}");
    assert_eq!(
        out["refreshed"],
        json!([{ "id": id, "source": "docs/a.md" }]),
        "the edited doc must be reported by id and source: {out}"
    );

    let after = doc_state(&e, &id);
    assert_eq!(
        after[1], "# A\n\nafter, and longer than before",
        "the body must be the file's current text: {after}"
    );
    assert_eq!(
        after[0].as_i64().unwrap(),
        before[0].as_i64().unwrap() + 1,
        "a refresh is a revision of the same doc (D143): {before} -> {after}"
    );
    let meta = std::fs::metadata(&file).expect("metadata");
    assert_eq!(
        after[3],
        json!(meta.len()),
        "origin_size must describe the bytes just stored: {after}"
    );
    assert_eq!(
        after[2],
        json!(tasqx_core::memory_doc::unix_seconds(&meta).unwrap()),
        "origin_mtime must describe the read that just happened: {after}"
    );
    assert_fts_intact(&e);
}

/// #789: a store nobody's files moved under is a sweep that writes nothing.
/// The `rev` is the assertion that matters — a refresh that rewrote every
/// doc on every run would conflict every `expected_rev` a client holds
/// (D143), and would say `unchanged` while doing it.
#[test]
fn memory_refresh_leaves_an_untouched_file_alone() {
    let e = engine();
    let files = OriginFixture::new("untouched");
    let file = files.write("a.md", "# A\n\nbody");
    let imported =
        call(&e, "memory.import", json!({ "docs": [files.doc(&file)] })).expect("import the doc");
    let id = imported["docs"][0]["id"]
        .as_str()
        .expect("an id")
        .to_string();
    let before = doc_state(&e, &id);

    let out = call(&e, "memory.refresh", json!({})).expect("refresh");

    assert_eq!(
        (&out["checked"], &out["unchanged"]),
        (&json!(1), &json!(1)),
        "{out}"
    );
    assert_eq!(out["refreshed"], json!([]), "{out}");
    assert_eq!(doc_state(&e, &id), before, "nothing may have moved");
}

/// #789: a `touch` is not a change. The stored mtime and size are a FAST
/// FILTER, not the answer — every build tool that rewrites a file with the
/// same bytes, every `git checkout` that restores one, moves the mtime — so
/// the bytes decide, and the doc keeps its rev.
#[test]
fn memory_refresh_reads_the_bytes_when_only_the_mtime_moved() {
    let e = engine();
    let files = OriginFixture::new("touched");
    let file = files.write("a.md", "# A\n\nbody");
    let imported =
        call(&e, "memory.import", json!({ "docs": [files.doc(&file)] })).expect("import the doc");
    let id = imported["docs"][0]["id"]
        .as_str()
        .expect("an id")
        .to_string();
    let before = doc_state(&e, &id);

    // The same bytes, written again with a stamp an hour on. Set explicitly
    // rather than by re-writing the file, because a second write inside the
    // same second would leave the mtime where it was and the test would pass
    // without the byte compare ever running.
    let touched = std::fs::File::options()
        .write(true)
        .open(&file)
        .expect("open the file");
    touched
        .set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(3600))
        .expect("move the mtime");
    drop(touched);
    let stored_mtime = before[2].as_i64().expect("an mtime was stored");
    let fresh_mtime =
        tasqx_core::memory_doc::unix_seconds(&std::fs::metadata(&file).expect("metadata"))
            .expect("an mtime");
    assert_ne!(
        stored_mtime, fresh_mtime,
        "the fixture must actually move the mtime, or this test proves nothing"
    );

    let out = call(&e, "memory.refresh", json!({})).expect("refresh");

    assert_eq!(out["unchanged"], 1, "a touch is not a change: {out}");
    assert_eq!(out["refreshed"], json!([]), "{out}");
    assert_eq!(doc_state(&e, &id), before, "nothing may have moved");
}

/// #789: the sweep NEVER deletes. A file that is gone may be on a machine
/// this store was copied off, or behind a volume that is not mounted, so the
/// doc is reported and kept with the text it already had — retiring it stays
/// a human act (`tasqx memory rm`).
#[test]
fn memory_refresh_reports_a_deleted_file_and_keeps_the_doc() {
    let e = engine();
    let files = OriginFixture::new("deleted");
    let file = files.write("a.md", "# A\n\nbody");
    let imported =
        call(&e, "memory.import", json!({ "docs": [files.doc(&file)] })).expect("import the doc");
    let id = imported["docs"][0]["id"]
        .as_str()
        .expect("an id")
        .to_string();
    let before = doc_state(&e, &id);
    std::fs::remove_file(&file).expect("delete the file");

    let out = call(&e, "memory.refresh", json!({})).expect("refresh");

    assert_eq!(
        out["missing"],
        json!([{
            "id": id,
            "source": "docs/a.md",
            "origin_path": file.to_string_lossy(),
        }]),
        "a missing file is named with the path that could not be read: {out}"
    );
    assert_eq!(out["checked"], 1, "{out}");
    assert_eq!(
        out["unchanged"], 0,
        "a missing file is not 'unchanged': {out}"
    );
    assert_eq!(
        doc_state(&e, &id),
        before,
        "the doc and its text must survive the file"
    );
}

/// #789: a doc written by `memory.add` has no file behind it (D180), so the
/// sweep must not count it, not report it, and above all not read a NULL
/// `origin_path` as a path it failed to open — which would list every
/// hand-written doc as missing on every run.
#[test]
fn memory_refresh_never_looks_at_a_doc_with_no_origin() {
    let e = engine();
    call(
        &e,
        "memory.add",
        json!({ "title": "hand-written", "body": "no file behind it", "source": "x.md" }),
    )
    .expect("add a doc");

    let out = call(&e, "memory.refresh", json!({})).expect("refresh");

    assert_eq!(
        out,
        json!({ "checked": 0, "refreshed": [], "missing": [], "unchanged": 0,
                "rekeyed": [], "rekey_blocked": [] }),
        "a store of hand-written docs has nothing to refresh: {out}"
    );
}

/// #789: `dry_run` answers exactly what the real sweep would and writes
/// nothing — the point of asking before a store full of documents is
/// rewritten. The doc's `rev` and body are the proof, because a report is
/// cheap to fake and a write is not.
#[test]
fn memory_refresh_dry_run_reports_the_same_answer_and_writes_nothing() {
    let e = engine();
    let files = OriginFixture::new("dry-run");
    let file = files.write("a.md", "# A\n\nbefore");
    let imported =
        call(&e, "memory.import", json!({ "docs": [files.doc(&file)] })).expect("import the doc");
    let id = imported["docs"][0]["id"]
        .as_str()
        .expect("an id")
        .to_string();
    let before = doc_state(&e, &id);
    std::fs::write(&file, "# A\n\nafter, and longer than before").expect("edit the file");

    let dry = call(&e, "memory.refresh", json!({ "dry_run": true })).expect("dry run");
    assert_eq!(
        dry["refreshed"],
        json!([{ "id": id, "source": "docs/a.md" }]),
        "a dry run still names what it would do: {dry}"
    );
    assert_eq!(
        doc_state(&e, &id),
        before,
        "a dry run must not have touched the doc"
    );

    let wet = call(&e, "memory.refresh", json!({})).expect("refresh");
    assert_eq!(
        wet["refreshed"], dry["refreshed"],
        "the real sweep must find exactly what the dry run promised"
    );
    assert_ne!(
        doc_state(&e, &id),
        before,
        "and this one must actually write"
    );
}

// ---- D257: memory.refresh re-keys a legacy source ----------------------------

/// A git repo directory `name` under a scratch dir, holding `README.md`.
fn repo_with_readme(tag: &str, name: &str) -> (OriginFixture, std::path::PathBuf) {
    let files = OriginFixture::new(tag);
    let repo = files.dir.join(name);
    std::fs::create_dir_all(repo.join(".git")).unwrap();
    let readme = repo.join("README.md");
    std::fs::write(&readme, "# R\n\nbody").unwrap();
    (files, readme)
}

fn import_with_source(e: &Engine, path: &std::path::Path, source: &str) -> String {
    let meta = std::fs::metadata(path).unwrap();
    let r = call(
        e,
        "memory.import",
        json!({ "docs": [{
            "title": "R", "body": "# R\n\nbody", "source": source,
            "origin_path": std::fs::canonicalize(path).unwrap().to_string_lossy(),
            "origin_mtime": tasqx_core::memory_doc::unix_seconds(&meta).unwrap(),
            "origin_size": meta.len(),
        }] }),
    )
    .expect("import");
    r["docs"][0]["id"].as_str().unwrap().to_string()
}

#[test]
fn memory_refresh_rekeys_a_bare_legacy_source_to_the_d203_key() {
    let e = engine();
    let (_f, readme) = repo_with_readme("rekey", "projx");
    let id = import_with_source(&e, &readme, "README.md");
    let before = doc_state(&e, &id)[0].as_i64().unwrap();

    let dry = call(&e, "memory.refresh", json!({ "dry_run": true })).unwrap();
    let want = json!([{ "id": id, "from": "README.md", "to": "projx/README.md" }]);
    assert_eq!(dry["rekeyed"], want, "{dry}");
    assert_eq!(dry["rekey_blocked"], json!([]), "{dry}");
    let got = call(&e, "memory.get", json!({ "id": id })).unwrap();
    assert_eq!(
        got["source"], "README.md",
        "a dry run writes nothing: {got}"
    );

    let out = call(&e, "memory.refresh", json!({})).unwrap();
    assert_eq!(out["rekeyed"], want, "{out}");
    let got = call(&e, "memory.get", json!({ "id": id })).unwrap();
    assert_eq!(got["source"], "projx/README.md", "{got}");
    assert_eq!(got["_rev"].as_i64().unwrap(), before + 1, "D143: {got}");
    let again = call(&e, "memory.refresh", json!({})).unwrap();
    assert_eq!(again["rekeyed"], json!([]), "settled: {again}");
    assert_fts_intact(&e);
}

#[test]
fn memory_refresh_leaves_a_hand_set_unrelated_source_alone() {
    let e = engine();
    let (_f, readme) = repo_with_readme("rekey-hand", "projx");
    let id = import_with_source(&e, &readme, "notes/readme-copy.md");
    let out = call(&e, "memory.refresh", json!({})).unwrap();
    assert_eq!(out["rekeyed"], json!([]), "{out}");
    assert_eq!(out["rekey_blocked"], json!([]), "{out}");
    let got = call(&e, "memory.get", json!({ "id": id })).unwrap();
    assert_eq!(got["source"], "notes/readme-copy.md", "{got}");
}

#[test]
fn memory_refresh_reports_a_held_rekey_target_and_writes_nothing() {
    let e = engine();
    let (_f, readme) = repo_with_readme("rekey-held", "projx");
    let id = import_with_source(&e, &readme, "README.md");
    let holder = call(
        &e,
        "memory.add",
        json!({ "title": "other", "body": "x", "source": "projx/README.md" }),
    )
    .unwrap();
    let out = call(&e, "memory.refresh", json!({})).unwrap();
    assert_eq!(out["rekeyed"], json!([]), "{out}");
    assert_eq!(
        out["rekey_blocked"],
        json!([{ "id": id, "from": "README.md", "to": "projx/README.md",
                 "held_by": holder["id"] }]),
        "{out}"
    );
    let got = call(&e, "memory.get", json!({ "id": id })).unwrap();
    assert_eq!(got["source"], "README.md", "{got}");
}

#[test]
fn memory_refresh_does_not_rekey_a_doc_whose_file_is_missing() {
    let e = engine();
    let (_f, readme) = repo_with_readme("rekey-missing", "projx");
    let id = import_with_source(&e, &readme, "README.md");
    std::fs::remove_file(&readme).unwrap();
    let out = call(&e, "memory.refresh", json!({})).unwrap();
    assert_eq!(out["rekeyed"], json!([]), "{out}");
    assert_eq!(out["missing"].as_array().unwrap().len(), 1, "{out}");
    let got = call(&e, "memory.get", json!({ "id": id })).unwrap();
    assert_eq!(got["source"], "README.md", "{got}");
}

#[test]
fn memory_refresh_reports_no_rekey_for_a_file_that_exists_but_cannot_be_read() {
    let e = engine();
    let (_f, readme) = repo_with_readme("rekey-unreadable", "projx");
    let id = import_with_source(&e, &readme, "README.md");
    // Same size would hit the fast path, so change the length too.
    std::fs::write(&readme, [0xff, 0xfe, 0xfd, 0xfc, 0xfb, 0xfa]).unwrap();
    let out = call(&e, "memory.refresh", json!({})).unwrap();
    assert_eq!(out["rekeyed"], json!([]), "{out}");
    assert_eq!(out["missing"].as_array().unwrap().len(), 1, "{out}");
    let got = call(&e, "memory.get", json!({ "id": id })).unwrap();
    assert_eq!(got["source"], "README.md", "{got}");
}

/// The fast path (matching mtime and size) never opens the file, so
/// readability has to be probed before a re-key.
#[test]
#[cfg(unix)]
fn memory_refresh_does_not_rekey_a_file_it_cannot_open() {
    use std::os::unix::fs::PermissionsExt;
    let e = engine();
    let (_f, readme) = repo_with_readme("rekey-chmod", "projx");
    let id = import_with_source(&e, &readme, "README.md");
    std::fs::set_permissions(&readme, std::fs::Permissions::from_mode(0o000)).unwrap();
    if std::fs::File::open(&readme).is_ok() {
        return; // root ignores the mode
    }
    let out = call(&e, "memory.refresh", json!({})).unwrap();
    std::fs::set_permissions(&readme, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!(out["rekeyed"], json!([]), "{out}");
    let got = call(&e, "memory.get", json!({ "id": id })).unwrap();
    assert_eq!(got["source"], "README.md", "{got}");
}

#[test]
fn memory_refresh_rekeys_and_rereads_in_one_revision_when_the_file_also_changed() {
    let e = engine();
    let (_f, readme) = repo_with_readme("rekey-edit", "projx");
    let id = import_with_source(&e, &readme, "README.md");
    let before = doc_state(&e, &id)[0].as_i64().unwrap();
    std::fs::write(&readme, "# R\n\nbody, edited and longer").unwrap();
    let out = call(&e, "memory.refresh", json!({})).unwrap();
    assert_eq!(out["rekeyed"].as_array().unwrap().len(), 1, "{out}");
    let got = call(&e, "memory.get", json!({ "id": id })).unwrap();
    assert_eq!(got["source"], "projx/README.md", "{got}");
    assert_eq!(got["_rev"].as_i64().unwrap(), before + 1, "{got}");
    assert!(got["body"].as_str().unwrap().contains("edited"), "{got}");
}

// ---- the stale flag (#790, D180) --------------------------------------------

/// The doc's `stale` field, as `memory.search` reports it for the one hit its
/// `id` names — the "one place computes it" `memory_search_excluding` is.
fn hit_stale(e: &Engine, id: &str, query: &str) -> Value {
    let found = call(e, "memory.search", json!({ "query": query })).expect("search");
    found["hits"]
        .as_array()
        .expect("hits")
        .iter()
        .find(|h| h["id"] == id)
        .unwrap_or_else(|| panic!("no hit named {id} in {found}"))["stale"]
        .clone()
}

/// #790: a doc imported from a file it still matches reports `stale: false` —
/// the same fast filter `origin_changed` (#789) uses, computed on the hit
/// `memory.search` already read rather than a second per-doc lookup.
#[test]
fn a_search_hit_reports_stale_false_when_its_file_still_matches() {
    let e = engine();
    let files = OriginFixture::new("hit-fresh");
    let file = files.write("a.md", "# A\n\nthe shibboleth is here");
    let imported =
        call(&e, "memory.import", json!({ "docs": [files.doc(&file)] })).expect("import");
    let id = imported["docs"][0]["id"].as_str().expect("an id");

    assert_eq!(
        hit_stale(&e, id, "shibboleth"),
        json!(false),
        "an untouched file's doc must not read stale"
    );
}

/// #790: editing the file on disk — no `memory.refresh` run — flips the next
/// search's hit to `stale: true`. This is the whole point of the flag: the
/// stored doc and its file have drifted apart, and a reader can now tell.
#[test]
fn a_search_hit_reports_stale_true_after_the_file_is_edited_without_a_refresh() {
    let e = engine();
    let files = OriginFixture::new("hit-edited");
    let file = files.write("a.md", "# A\n\nthe shibboleth is here");
    let imported =
        call(&e, "memory.import", json!({ "docs": [files.doc(&file)] })).expect("import");
    let id = imported["docs"][0]["id"].as_str().expect("an id");
    assert_eq!(
        hit_stale(&e, id, "shibboleth"),
        json!(false),
        "before the edit"
    );

    std::fs::write(&file, "# A\n\nthe shibboleth moved on").expect("edit the file");

    assert_eq!(
        hit_stale(&e, id, "shibboleth"),
        json!(true),
        "the file changed and nobody ran memory.refresh"
    );
}

/// #790: a file that has vanished since import is neither fresh nor stale —
/// `origin_changed` cannot tell content drift from an unreadable path, and
/// mistaking one for the other is exactly what D180's `None` case exists to
/// prevent (`memory.refresh` reports the same file under `missing`).
#[test]
fn a_search_hit_reports_stale_null_once_its_file_is_deleted() {
    let e = engine();
    let files = OriginFixture::new("hit-deleted");
    let file = files.write("a.md", "# A\n\nthe shibboleth is here");
    let imported =
        call(&e, "memory.import", json!({ "docs": [files.doc(&file)] })).expect("import");
    let id = imported["docs"][0]["id"].as_str().expect("an id");
    assert_eq!(
        hit_stale(&e, id, "shibboleth"),
        json!(false),
        "before the delete"
    );

    std::fs::remove_file(&file).expect("delete the file");

    assert_eq!(
        hit_stale(&e, id, "shibboleth"),
        Value::Null,
        "a doc whose file is gone is neither fresh nor stale"
    );
}

/// #790: a doc `memory.add` wrote has no origin file to be behind, so it
/// reports `stale: null`, never `false` — `false` would claim a check that
/// never ran.
#[test]
fn a_memory_add_doc_hit_reports_stale_null() {
    let e = engine();
    call(
        &e,
        "memory.add",
        json!({ "title": "hand-written", "body": "the shibboleth is here" }),
    )
    .expect("add a doc");

    let found = call(&e, "memory.search", json!({ "query": "shibboleth" })).expect("search");
    let hit = &found["hits"][0];
    assert_eq!(hit["kind"], "doc", "{hit}");
    assert_eq!(
        hit["stale"],
        Value::Null,
        "a doc with no origin has nothing to compare: {hit}"
    );
}

/// #790: an annotation hit has no file behind it at all, so it reports
/// `stale: null` beside its own already-null `standing`.
#[test]
fn an_annotation_hit_reports_stale_null() {
    let e = engine();
    let t = call(&e, "task.add", json!({ "title": "Ship" })).expect("task.add");
    call(
        &e,
        "annotation.add",
        json!({ "ref": t["short_id"], "body": "the shibboleth again" }),
    )
    .expect("annotate");

    let found = call(&e, "memory.search", json!({ "query": "shibboleth" })).expect("search");
    let hit = found["hits"]
        .as_array()
        .expect("hits")
        .iter()
        .find(|h| h["kind"] == "annotation")
        .expect("an annotation hit");
    assert_eq!(hit["stale"], Value::Null, "{hit}");
}

// ---- D196: hybrid search ---------------------------------------------------

/// A store whose entries share no word with the queries below, so a hit on
/// them can only have come from meaning.
fn meaning_store() -> Engine {
    let e = engine();
    for (title, body) in [
        ("incident log", "login errors after the SSO change"),
        (
            "kitchen",
            "coffee machine on the third floor is broken again",
        ),
        ("finance", "the quarterly budget review moved to thursday"),
        ("rulings", "D41 rules out embeddings for memory search"),
    ] {
        e.memory_add(&json!({ "title": title, "body": body }))
            .expect("doc");
    }
    e
}

fn search(e: &Engine, params: Value) -> Value {
    call(e, "memory.search", params).expect("memory.search")
}

fn hits(v: &Value) -> &Vec<Value> {
    v["hits"].as_array().expect("hits")
}

/// The case D196 exists for: the note says "login errors", the agent asks
/// about "authentication problems", and bm25 has no word to hold on to.
#[test]
fn hybrid_finds_a_paraphrase_that_lexical_misses() {
    let e = meaning_store();
    let lexical = search(
        &e,
        json!({ "query": "authentication problems", "mode": "lexical" }),
    );
    assert_eq!(lexical["count"], json!(0), "{lexical}");
    assert_eq!(lexical["semantic"], Value::Null, "{lexical}");

    let hybrid = search(&e, json!({ "query": "authentication problems" }));
    let first = &hits(&hybrid)[0];
    assert_eq!(first["title"], json!("incident log"), "{hybrid}");
    assert_eq!(first["via"], json!("semantic"), "{first}");
    let sim = first["similarity"].as_f64().expect("similarity");
    assert!(sim >= 0.30, "{first}");
    assert!(
        first["snippet"]
            .as_str()
            .expect("snippet")
            .contains("login"),
        "a semantic hit's snippet is its best chunk: {first}"
    );
    assert!(
        hits(&hybrid).iter().all(|h| h["via"] == json!("semantic")),
        "no word matched, so every hit came from meaning: {hybrid}"
    );
    assert_eq!(
        hybrid["semantic"]["min_similarity"],
        json!(0.3),
        "the floor that applied is echoed: {hybrid}"
    );
    assert!(hybrid["semantic"]["model"].is_string(), "{hybrid}");
}

/// An identifier has no content word, so it is looked up by its characters
/// alone: the semantic side does not run and the exact hit ranks first.
#[test]
fn an_identifier_query_stays_lexical() {
    let e = meaning_store();
    let t = call(&e, "task.add", json!({ "title": "brief exclusions" })).expect("task");
    call(
        &e,
        "annotation.add",
        json!({ "ref": t["short_id"], "body": "the brief for #607 excludes the task's own notes" }),
    )
    .expect("annotate");
    for query in ["D41", "#607"] {
        let out = search(&e, json!({ "query": query }));
        assert_eq!(out["semantic"], Value::Null, "{query}: {out}");
        assert_eq!(out["count"], json!(1), "{query}: {out}");
        let hit = &hits(&out)[0];
        assert_eq!(hit["via"], json!("lexical"), "{hit}");
        assert_eq!(
            hit["similarity"],
            Value::Null,
            "no semantic side ran, so there is no similarity: {hit}"
        );
    }
}

/// A query about nothing in the store: meaning finds nothing above the
/// floor, and the any-word list finds nothing either.
#[test]
fn an_unrelated_query_finds_nothing_by_meaning() {
    let e = meaning_store();
    let out = search(&e, json!({ "query": "zeppelin hangar maintenance" }));
    assert!(out["semantic"].is_object(), "the semantic side ran: {out}");
    assert!(
        hits(&out).iter().all(|h| h["via"] == json!("lexical")),
        "no semantic hit on an unrelated query: {out}"
    );
    assert_eq!(out["count"], json!(0), "{out}");
    assert_eq!(
        out["matched_any"],
        json!("\"zeppelin\" OR \"hangar\" OR \"maintenance\""),
        "the any-word list ran: {out}"
    );
    assert_eq!(
        out["relaxed"],
        json!(true),
        "no entry held every word, and the any-word list ran: {out}"
    );
}

/// D196 (#838 tuning): in hybrid mode the any-word OR always runs, as a third
/// list, and a hit it alone found says `partial: true` — D193's promise that a
/// hit holding some of the words is never passed off as one holding them all.
/// `mode: lexical` keeps D193 as it was: the OR is a fallback.
#[test]
fn hybrid_runs_the_any_word_list_and_marks_what_it_alone_found() {
    let e = meaning_store();
    e.memory_add(&json!({ "title": "printer", "body": "paper jam problems in tray two" }))
        .expect("doc");

    let lexical = search(
        &e,
        json!({ "query": "authentication problems", "mode": "lexical" }),
    );
    assert_eq!(lexical["relaxed"], json!(true), "{lexical}");
    assert_eq!(
        lexical["matched"],
        json!("\"authentication\" OR \"problems\"")
    );
    assert_eq!(hit_titles(&lexical), vec!["printer".to_string()]);
    assert_eq!(hits(&lexical)[0]["partial"], json!(true), "{lexical}");

    let hybrid = search(&e, json!({ "query": "authentication problems" }));
    assert_eq!(
        hybrid["matched"],
        json!("\"authentication\" \"problems\""),
        "the all-words expression: {hybrid}"
    );
    assert_eq!(
        hybrid["matched_any"],
        json!("\"authentication\" OR \"problems\""),
        "the any-word expression beside it: {hybrid}"
    );
    let by_title = |t: &str| {
        hits(&hybrid)
            .iter()
            .find(|h| h["title"] == json!(t))
            .unwrap_or_else(|| panic!("{t} missing: {hybrid}"))
            .clone()
    };
    let printer = by_title("printer");
    assert_eq!(printer["partial"], json!(true), "{printer}");
    assert_ne!(printer["via"], json!("semantic"), "{printer}");
    let incident = by_title("incident log");
    assert_eq!(incident["via"], json!("semantic"), "{incident}");
    assert_eq!(incident["partial"], json!(false), "{incident}");
    assert_eq!(
        hybrid["relaxed"],
        json!(true),
        "a partial hit came back: {hybrid}"
    );
}

/// Review #838: meaning answering used to suppress the OR, and with it an
/// exact id the query carried beside words nothing held.
#[test]
fn an_exact_id_beside_unmatched_words_is_still_found() {
    let e = meaning_store();
    let out = search(&e, json!({ "query": "D41 vector index" }));
    let hit = hits(&out)
        .iter()
        .find(|h| h["title"] == json!("rulings"))
        .unwrap_or_else(|| panic!("the D41 ruling is gone: {out}"));
    assert_eq!(hit["partial"], json!(true), "{hit}");
    assert_eq!(out["relaxed"], json!(true), "{out}");
}

/// A hit that holds every word is not partial, and no partial hit on the
/// page means `relaxed: false` even though the any-word list ran.
#[test]
fn an_all_words_hit_is_not_partial() {
    let e = meaning_store();
    let out = search(&e, json!({ "query": "login errors" }));
    assert_eq!(
        out["matched_any"],
        json!("\"login\" OR \"errors\""),
        "{out}"
    );
    let first = &hits(&out)[0];
    assert_eq!(first["title"], json!("incident log"));
    assert_eq!(first["via"], json!("both"), "{first}");
    assert_eq!(first["partial"], json!(false), "{first}");
    assert_eq!(out["relaxed"], json!(false), "{out}");
    // One word has no any-word list to run.
    let one = search(&e, json!({ "query": "login" }));
    assert_eq!(one["matched_any"], Value::Null, "{one}");
}

/// Review of 3da3f52: `total` counts what every word and meaning matched;
/// entries holding only some of the words fill a page beyond them without
/// inflating `total`, and `relaxed` says whether any entry held every word
/// — neither moves with what the page happens to hold.
#[test]
fn partial_hits_fill_the_page_but_are_not_counted_while_every_word_matched() {
    let e = meaning_store();
    for i in 0..6 {
        e.memory_add(&json!({ "title": format!("noise {i}"), "body": format!("unrelated errors number {i}") }))
            .expect("doc");
    }
    // A floor nothing reaches keeps meaning out, so what is counted is
    // exactly what every word matched: the incident log.
    let out = search(
        &e,
        json!({ "query": "login errors", "limit": 50, "min_similarity": 0.95 }),
    );
    let partial = hits(&out)
        .iter()
        .filter(|h| h["partial"] == json!(true))
        .count();
    assert_eq!(partial, 6, "the any-word list filled the page: {out}");
    assert_eq!(out["count"], json!(7), "{out}");
    assert_eq!(out["total"], json!(1), "{out}");
    assert_eq!(out["has_more"], json!(false), "{out}");
    assert_eq!(
        out["relaxed"],
        json!(false),
        "an entry held every word: {out}"
    );

    // When neither every word nor meaning found anything, the any-word
    // matches are the answer, and they are counted (D193's fallback).
    let out = search(
        &e,
        json!({ "query": "errors zeppelin", "limit": 2, "min_similarity": 0.95 }),
    );
    assert_eq!(out["relaxed"], json!(true), "{out}");
    assert_eq!(out["total"], json!(7), "six noise docs and the log: {out}");
    assert_eq!(out["has_more"], json!(true), "{out}");
}

/// Review of 3da3f52: "every word" means every CONTENT word in hybrid mode.
/// A hit holding all of them is never partial for lacking a "the", and one
/// content word runs no any-word list.
#[test]
fn stopwords_never_make_a_hit_partial() {
    let e = meaning_store();
    let out = search(&e, json!({ "query": "the login errors" }));
    assert_eq!(out["matched"], json!("\"login\" \"errors\""), "{out}");
    let first = &hits(&out)[0];
    assert_eq!(first["title"], json!("incident log"), "{out}");
    assert_eq!(first["partial"], json!(false), "{first}");
    let one = search(&e, json!({ "query": "the login" }));
    assert_eq!(one["matched_any"], Value::Null, "{one}");
    // Mode lexical keeps the words as typed (D193 as it was).
    let lexical = search(
        &e,
        json!({ "query": "the login errors", "mode": "lexical" }),
    );
    assert_eq!(
        lexical["matched"],
        json!("\"the\" \"login\" \"errors\""),
        "{lexical}"
    );
}

/// Review of 3da3f52: the any-word list is capped at a fixed depth by bm25,
/// so it neither scans a whole store nor moves with `limit`.
#[test]
fn the_any_word_list_is_capped() {
    let e = engine();
    for i in 0..210 {
        e.memory_add(&json!({ "title": format!("z{i}"), "body": format!("zebra sighting {i}") }))
            .expect("doc");
    }
    // No entry holds both words, and a floor nothing reaches keeps meaning
    // out: the any-word list alone reaches the page, at exactly its cap.
    let out = search(
        &e,
        json!({ "query": "zebra quagga", "limit": 500, "min_similarity": 1 }),
    );
    assert_eq!(out["count"], json!(200), "{}", out["total"]);
    assert_eq!(out["total"], json!(210), "every match is counted");
    assert!(hits(&out).iter().all(|h| h["partial"] == json!(true)));
}

/// Review #838: `via`, `partial` and `score` are read from every match, not
/// from the rows a page's depth fetched, so they do not move with `limit`.
#[test]
fn via_and_score_do_not_depend_on_limit() {
    let e = engine();
    for i in 0..70 {
        e.memory_add(&json!({
            "title": format!("ledger note {i}"),
            "body": format!("the ledger reconciliation for account {i} {}", "and more words ".repeat(i % 7)),
        }))
        .expect("doc");
    }
    let small = search(&e, json!({ "query": "ledger accounts", "limit": 5 }));
    let large = search(&e, json!({ "query": "ledger accounts", "limit": 100 }));
    for h in hits(&small) {
        let same = hits(&large)
            .iter()
            .find(|l| l["id"] == h["id"])
            .unwrap_or_else(|| panic!("{h} is not on the larger page"));
        for key in ["via", "partial", "score", "similarity"] {
            assert_eq!(h[key], same[key], "{key} moved with limit: {h} vs {same}");
        }
    }
    assert_eq!(
        &hits(&large)[..5],
        &hits(&small)[..],
        "the pages agree on order"
    );
}

/// Review #838: `semantic` says the meaning side ran only when it compared
/// something; a store with no vectors to compare echoes null.
#[test]
fn semantic_is_null_when_nothing_was_compared() {
    let e = engine();
    let out = search(&e, json!({ "query": "authentication problems" }));
    assert_eq!(out["semantic"], Value::Null, "{out}");
}

/// `total` is the union of both sides' matches, so `has_more` keeps #132's
/// meaning at every limit, below and above the fusion depth of 50.
#[test]
fn total_and_has_more_count_the_union() {
    let e = engine();
    for i in 0..60 {
        e.memory_add(&json!({
            "title": format!("ledger note {i}"),
            "body": format!("the ledger reconciliation for account {i}"),
        }))
        .expect("doc");
    }
    for (limit, count, more) in [(5, 5, true), (55, 55, true), (70, 60, false)] {
        let out = search(&e, json!({ "query": "ledger", "limit": limit }));
        assert_eq!(out["total"], json!(60), "limit {limit}: {out}");
        assert_eq!(out["count"], json!(count), "limit {limit}");
        assert_eq!(out["has_more"], json!(more), "limit {limit}");
    }
}

/// D154's contract survives: `rank` is a number, lower is better, and the
/// hits are in ascending `rank` order — the negated fused `score`.
#[test]
fn rank_ascending_is_the_result_order() {
    let e = meaning_store();
    e.memory_add(&json!({ "title": "sso", "body": "the SSO login flow and its errors" }))
        .expect("doc");
    let out = search(&e, json!({ "query": "login errors" }));
    let hs = hits(&out);
    assert!(hs.len() >= 2, "{out}");
    let ranks: Vec<f64> = hs.iter().map(|h| h["rank"].as_f64().unwrap()).collect();
    let mut sorted = ranks.clone();
    sorted.sort_by(f64::total_cmp);
    assert_eq!(ranks, sorted, "{out}");
    for h in hs {
        assert_eq!(
            h["rank"].as_f64().unwrap(),
            -h["score"].as_f64().unwrap(),
            "{h}"
        );
    }
    assert!(
        hs.iter().any(|h| h["via"] == json!("both")),
        "an entry both sides found says so: {out}"
    );
}

#[test]
fn raw_is_refused_beside_hybrid_or_semantic() {
    let e = meaning_store();
    for mode in ["hybrid", "semantic"] {
        let err = call(
            &e,
            "memory.search",
            json!({ "query": "login", "raw": true, "mode": mode }),
        )
        .expect_err("raw with a meaning mode");
        assert_eq!(err.code, ErrorCode::BadRequest, "{mode}");
        assert!(err.message.contains("lexical"), "{}", err.message);
    }
    // `raw` alone is lexical.
    let out = search(&e, json!({ "query": "login", "raw": true }));
    assert_eq!(out["semantic"], Value::Null, "{out}");
    assert_eq!(out["count"], json!(1), "{out}");
}

/// `mode: semantic` is the meaning list alone: no lexical expression runs,
/// so `matched` is null and nothing is relaxed; scope and project still hold.
#[test]
fn semantic_mode_is_the_meaning_list_alone() {
    let e = meaning_store();
    call(&e, "project.create", json!({ "name": "auth" })).expect("project");
    e.memory_add(&json!({
        "title": "scoped", "body": "login errors for users after the identity provider change",
        "project": "auth",
    }))
    .expect("doc");
    let out = search(&e, json!({ "query": "login errors", "mode": "semantic" }));
    assert_eq!(out["matched"], Value::Null, "{out}");
    assert_eq!(out["relaxed"], json!(false), "{out}");
    assert!(out["semantic"].is_object(), "{out}");
    assert!(!hits(&out).is_empty(), "{out}");
    assert!(
        hits(&out).iter().all(|h| h["via"] == json!("semantic")),
        "{out}"
    );
    let scoped = search(
        &e,
        json!({ "query": "login errors", "mode": "semantic", "project": "auth" }),
    );
    assert_eq!(hit_titles(&scoped), vec!["scoped".to_string()], "{scoped}");
    let annotations = search(
        &e,
        json!({ "query": "login errors", "mode": "semantic", "scope": "annotations" }),
    );
    assert_eq!(annotations["count"], json!(0), "{annotations}");
}

#[test]
fn min_similarity_and_mode_are_validated() {
    let e = meaning_store();
    for bad in [json!(-1), json!(2), json!("x"), json!(1.5)] {
        let err = call(
            &e,
            "memory.search",
            json!({ "query": "login", "min_similarity": bad }),
        )
        .expect_err("out of range");
        assert_eq!(err.code, ErrorCode::BadRequest, "{bad}");
        assert!(err.message.contains("0 to 1"), "{}", err.message);
    }
    let err = call(
        &e,
        "memory.search",
        json!({ "query": "login", "mode": "fuzzy" }),
    )
    .expect_err("unknown mode");
    assert_eq!(err.code, ErrorCode::BadRequest);
    assert!(
        err.message.contains("hybrid, lexical, semantic"),
        "{}",
        err.message
    );
    // D33: a floor on a search that has no semantic side changes nothing.
    let err = call(
        &e,
        "memory.search",
        json!({ "query": "login", "mode": "lexical", "min_similarity": 0.5 }),
    )
    .expect_err("a floor with no semantic side");
    assert_eq!(err.code, ErrorCode::BadRequest);

    // The bounds themselves are accepted, and a floor of 1 admits nothing
    // but an exact match.
    search(&e, json!({ "query": "login", "min_similarity": 0 }));
    let strict = search(
        &e,
        json!({ "query": "authentication problems", "min_similarity": 1 }),
    );
    assert!(
        hits(&strict).iter().all(|h| h["via"] != json!("semantic")),
        "{strict}"
    );
    assert_eq!(strict["semantic"]["min_similarity"], json!(1.0));
}

/// A lexical-only hit still says how close it is in meaning when it has a
/// vector and the semantic side ran; a semantic-only hit carries every
/// field a lexical one does.
#[test]
fn every_hit_says_why_it_is_there() {
    let e = meaning_store();
    call(&e, "project.create", json!({ "name": "ops" })).expect("project");
    e.memory_add(&json!({
        "title": "sign-on runbook",
        "body": "login errors: what to do when users cannot sign in",
        "project": "ops",
        "standing": true,
    }))
    .expect("doc");
    let out = search(&e, json!({ "query": "authentication problems" }));
    for h in hits(&out) {
        for key in [
            "via",
            "similarity",
            "score",
            "rank",
            "standing",
            "project",
            "stale",
        ] {
            assert!(h.get(key).is_some(), "{key} missing on {h}");
        }
    }
    let runbook = hits(&out)
        .iter()
        .find(|h| h["title"] == json!("sign-on runbook"))
        .expect("the runbook, by meaning");
    assert_eq!(runbook["via"], json!("semantic"), "{runbook}");
    assert_eq!(runbook["standing"], json!(true));
    assert_eq!(runbook["project"], json!("ops"));
    assert_eq!(runbook["stale"], Value::Null);
    assert_eq!(runbook["source"], Value::Null);

    // A floor nothing reaches: the words find the kitchen doc alone, and
    // it still says how close it is in meaning, below the floor.
    let out = search(
        &e,
        json!({ "query": "coffee machine", "min_similarity": 1 }),
    );
    let kitchen = &hits(&out)[0];
    assert_eq!(kitchen["via"], json!("lexical"), "{out}");
    let sim = kitchen["similarity"]
        .as_f64()
        .expect("a vector, and the side ran");
    assert!(sim < 1.0, "{kitchen}");
}

/// The contract `mode: lexical` owes: exactly D41/D69/D193's answer — the
/// same hits in bm25 order, the same total, `matched` and `relaxed` — read
/// against the FTS index directly rather than through the code under test.
#[test]
fn lexical_mode_reproduces_the_bm25_answer() {
    let e = meaning_store();
    let t = call(&e, "task.add", json!({ "title": "incident" })).expect("task");
    for body in [
        "login errors again after the rollout",
        "the SSO change broke the login page",
        "budget for the login work",
    ] {
        call(
            &e,
            "annotation.add",
            json!({ "ref": t["short_id"], "body": body }),
        )
        .expect("annotate");
    }
    let bm25 = |expr: &str| -> Vec<String> {
        let mut stmt = e
            .conn()
            .prepare(
                "SELECT id, s FROM (\
                 SELECT d.id AS id, bm25(docs_fts) AS s FROM docs_fts \
                 JOIN docs d ON d.rowid = docs_fts.rowid WHERE docs_fts MATCH ?1 \
                 UNION ALL SELECT a.id, bm25(annotations_fts) FROM annotations_fts \
                 JOIN annotations a ON a.rowid = annotations_fts.rowid \
                 WHERE annotations_fts MATCH ?1) ORDER BY s",
            )
            .unwrap();
        stmt.query_map([expr], |r| r.get::<_, String>(0))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    };
    for (query, expr, relaxed) in [
        ("login", "\"login\"", false),
        ("login errors", "\"login\" \"errors\"", false),
        ("login zeppelin", "\"login\" OR \"zeppelin\"", true),
    ] {
        let out = search(&e, json!({ "query": query, "mode": "lexical", "limit": 2 }));
        let want = bm25(expr);
        let got: Vec<String> = hits(&out)
            .iter()
            .map(|h| h["id"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(got, want[..want.len().min(2)].to_vec(), "{query}: {out}");
        assert_eq!(out["total"], json!(want.len()), "{query}");
        assert_eq!(out["matched"], json!(expr), "{query}");
        assert_eq!(out["relaxed"], json!(relaxed), "{query}");
        assert!(
            hits(&out).iter().all(|h| h["partial"] == json!(relaxed)),
            "a fallback page is partial throughout, an all-words page nowhere: {out}"
        );
        let any = if relaxed { json!(expr) } else { Value::Null };
        assert_eq!(out["matched_any"], any, "{query}");
        assert!(hits(&out).iter().all(|h| h["via"] == json!("lexical")));
        assert!(hits(&out).iter().all(|h| h["similarity"].is_null()));
    }
}

// ---- #838 final round: the vocabulary gate, ties, caps -------------------

/// The meaning side runs only when the model knows at least half of the
/// query's content words whole: text it has no words for embeds to noise
/// that lands above the floor on anything.
#[test]
fn the_meaning_side_skips_a_query_the_model_does_not_know() {
    let e = meaning_store();
    for query in [
        "asdfghjkl qwertyuiop",
        "kubernetesoperatorreconciler",
        "onweersbui vanavond",
        "данных",
        "数据库迁移失败，需要回滚。",
        "寿司の作り方。",
    ] {
        let out = search(&e, json!({ "query": query }));
        assert_eq!(out["semantic"], Value::Null, "{query}: {out}");
        assert!(
            hits(&out).iter().all(|h| h["via"] != json!("semantic")),
            "{query}: {out}"
        );
        let skipped = &out["semantic_skipped"];
        assert!(skipped["reason"].is_string(), "{query}: {out}");
        assert!(
            skipped["known_words"].as_u64().unwrap() * 2
                < skipped["content_words"].as_u64().unwrap()
                || skipped["content_words"] == json!(0),
            "{query}: {out}"
        );
    }
    for query in ["sign-in failures", "when do we ship releases"] {
        let out = search(&e, json!({ "query": query }));
        assert!(out["semantic"].is_object(), "{query}: {out}");
        assert_eq!(out["semantic_skipped"], Value::Null, "{query}: {out}");
    }
    // An identifier says why too, and `mode: lexical` asked for no meaning.
    let id = search(&e, json!({ "query": "D41" }));
    assert!(id["semantic_skipped"]["reason"].is_string(), "{id}");
    let lexical = search(&e, json!({ "query": "login", "mode": "lexical" }));
    assert_eq!(lexical["semantic_skipped"], Value::Null, "{lexical}");
}

/// Equal bm25 scores fall to `(kind, id)`, so two identical notes keep their
/// order through an export and import that renumbers their rowids.
#[test]
fn equal_scores_break_ties_by_kind_then_id() {
    let e = engine();
    // Rowids ascending, ids descending: the order an import can leave.
    for id in [
        "0199aaaa-0000-7000-8000-000000000004",
        "0199aaaa-0000-7000-8000-000000000003",
        "0199aaaa-0000-7000-8000-000000000002",
        "0199aaaa-0000-7000-8000-000000000001",
    ] {
        e.conn()
            .execute(
                "INSERT INTO docs (id, title, body, search_body, created, modified) \
                 VALUES (?1, 'twin', 'identical ledger text', 'identical ledger text', 't', 't')",
                [id],
            )
            .expect("doc");
    }
    for mode in ["lexical", "hybrid"] {
        let out = search(&e, json!({ "query": "ledger", "mode": mode }));
        let ids: Vec<&str> = hits(&out)
            .iter()
            .map(|h| h["id"].as_str().unwrap())
            .collect();
        let mut sorted = ids.clone();
        sorted.sort();
        assert_eq!(ids, sorted, "{mode}: {out}");
    }
}

/// `-0.0` is a floor of zero, and says so.
#[test]
fn a_negative_zero_floor_is_zero() {
    let e = meaning_store();
    let out = search(
        &e,
        json!({ "query": "login errors", "min_similarity": -0.0 }),
    );
    assert_eq!(
        serde_json::to_string(&out["semantic"]["min_similarity"]).unwrap(),
        "0.0",
        "{out}"
    );
}

/// The caps are the hybrid fusion's alone: `mode: lexical` is D41 as it
/// was, every match rankable, so `limit` 3000 returns 3000.
#[test]
fn lexical_mode_has_no_cap() {
    let e = engine();
    for i in 0..3005 {
        e.memory_add(&json!({ "title": format!("l{i}"), "body": format!("ledger line {i}") }))
            .expect("doc");
    }
    let out = search(
        &e,
        json!({ "query": "ledger", "mode": "lexical", "limit": 3000 }),
    );
    assert_eq!(out["count"], json!(3000), "{}", out["total"]);
    assert_eq!(out["total"], json!(3005));
    assert_eq!(out["has_more"], json!(true));
}

/// `via` is read from every match, not from the capped lists the fusion
/// ranks: an entry past the all-words cap that meaning found is still
/// `both`, and so is one past the semantic cap that the words found.
#[test]
fn via_reads_every_match_past_either_cap() {
    let e = engine();
    for i in 0..1100 {
        e.memory_add(&json!({ "title": format!("l{i}"), "body": format!("ledger line {i}") }))
            .expect("doc");
    }
    let out = search(&e, json!({ "query": "ledger", "limit": 2000 }));
    assert!(out["count"].as_u64().unwrap() > 1000, "{}", out["count"]);
    for h in hits(&out) {
        assert_ne!(
            h["via"],
            json!("semantic"),
            "every entry holds the word: {h}"
        );
        if h["similarity"].as_f64().is_some_and(|s| s >= 0.3) {
            assert_eq!(h["via"], json!("both"), "meaning found it too: {h}");
        }
    }
}

/// An identifier beside a word the model knows: the identifiers are not
/// content words, so they do not count against the vocabulary gate.
#[test]
fn identifiers_do_not_count_against_the_vocabulary_gate() {
    let e = meaning_store();
    let out = search(&e, json!({ "query": "D196 D41 vector" }));
    assert!(out["semantic"].is_object(), "{out}");
}

/// `semantic_skipped` carries a stable `code` beside its reason, and says
/// truthfully when there was nothing to compare against.
#[test]
fn a_skipped_meaning_side_names_a_stable_code() {
    let e = meaning_store();
    for (query, code) in [
        ("onweersbui vanavond", "unknown_words"),
        ("D41", "no_content_word"),
    ] {
        let out = search(&e, json!({ "query": query }));
        assert_eq!(
            out["semantic_skipped"]["code"],
            json!(code),
            "{query}: {out}"
        );
    }
    let empty = engine();
    let out = search(&empty, json!({ "query": "authentication problems" }));
    assert_eq!(
        out["semantic_skipped"]["code"],
        json!("no_vectors"),
        "{out}"
    );
}

/// #838 review: the gate's content words are `memory.search`'s own —
/// whitespace words of three letters or more — so `content_words` always
/// agrees with whether meaning was worth running, and `unknown_words` never
/// comes with zero content words.
#[test]
fn the_gate_counts_the_same_content_words_the_search_does() {
    let e = meaning_store();
    for (query, code, content) in [
        ("认证问题", "unknown_words", 1),
        ("인증", "no_content_word", 0),
    ] {
        let out = search(&e, json!({ "query": query }));
        let skipped = &out["semantic_skipped"];
        assert_eq!(skipped["code"], json!(code), "{query}: {out}");
        assert_eq!(skipped["content_words"], json!(content), "{query}: {out}");
    }
}

/// #838 review: a content word the tokenizer splits on punctuation is known
/// when every piece is — `rate-limiting` is two known words, not an unknown
/// one — while noise joined by a hyphen still skips.
#[test]
fn a_hyphenated_or_quoted_content_word_is_known_by_its_pieces() {
    let e = meaning_store();
    for query in [
        "rate-limiting",
        "error-handling",
        "don't retry",
        // Not `retry-logic cache-miss backoff`: the vocabulary has neither
        // `retry` nor `backoff` whole, so that query is one known word in
        // three and rightly skips.
        "rate-limiting cache-miss",
    ] {
        let out = search(&e, json!({ "query": query }));
        assert_eq!(out["semantic_skipped"], Value::Null, "{query}: {out}");
    }
    let out = search(&e, json!({ "query": "asdf-qwer" }));
    assert_eq!(
        out["semantic_skipped"]["code"],
        json!("unknown_words"),
        "{out}"
    );
}

// ---- memory.import: the cross-repo guard and the replaced report (#972) ------

/// #972/D203: two clones whose directories share a name compute the same
/// `source`, so the key alone cannot tell them apart. The stored origin can:
/// a doc whose recorded file still exists and is not the file this batch
/// read is somebody else's, and replacing it would destroy it beyond
/// `undo`. The whole batch is refused with `conflict`, naming the doc, its
/// source and both files, and nothing in it is written.
#[test]
fn memory_import_refuses_to_replace_a_doc_read_from_a_different_file() {
    let fx = OriginFixture::new("guard");
    let mine = fx.write("a.md", "# Mine\n\nmine body");
    let theirs = fx.write("b.md", "# Theirs\n\ntheirs body");
    let e = engine();
    let mut first = fx.doc(&mine);
    first["source"] = json!("clouter/README.md");
    let stored = call(&e, "memory.import", json!({ "docs": [first] })).expect("first import");
    let id = stored["docs"][0]["id"].as_str().unwrap().to_string();

    let mut other = fx.doc(&theirs);
    other["source"] = json!("clouter/README.md");
    let mut fresh = fx.doc(&theirs);
    fresh["source"] = json!("clouter/NEW.md");
    let err = call(&e, "memory.import", json!({ "docs": [fresh, other] }))
        .expect_err("a replace from a different file must be refused");
    assert_eq!(err.code, ErrorCode::Conflict, "{err:?}");
    for part in [
        id.as_str(),
        "clouter/README.md",
        &mine.to_string_lossy(),
        &theirs.to_string_lossy(),
    ] {
        assert!(
            err.message.contains(part),
            "missing {part}: {}",
            err.message
        );
    }

    let got = call(&e, "memory.get", json!({ "id": id })).unwrap();
    assert_eq!(got["title"], "Mine", "the existing doc must be untouched");
    let all = call(&e, "memory.list", json!({})).unwrap();
    assert_eq!(
        all["count"], 1,
        "nothing from the refused batch lands: {all}"
    );
}

/// #972/D203: the guard needs BOTH origins. A legacy row with no recorded
/// file, a re-import that names none, and a recorded file that no longer
/// exists on this machine (a moved repo, a store synced from another
/// machine) all replace as before.
#[test]
fn memory_import_replaces_when_either_origin_is_unknown_or_the_old_file_is_gone() {
    let fx = OriginFixture::new("guard-unknown");
    let a = fx.write("a.md", "# A\n\nbody");
    let e = engine();
    let import = |doc: Value| call(&e, "memory.import", json!({ "docs": [doc] }));

    import(json!({ "title": "Legacy", "body": "no file", "source": "k.md" })).unwrap();
    let mut with_origin = fx.doc(&a);
    with_origin["source"] = json!("k.md");
    let out = import(with_origin).expect("a legacy row has no origin to disagree with");
    assert_eq!(out["replaced"], 1);

    let out = import(json!({ "title": "No origin", "body": "x", "source": "k.md" }))
        .expect("an incoming doc with no origin is not guarded");
    assert_eq!(out["replaced"], 1);

    import(json!({
        "title": "Gone", "body": "x", "source": "k.md",
        "origin_path": fx.dir.join("deleted.md").to_string_lossy(),
    }))
    .unwrap();
    let mut again = fx.doc(&a);
    again["source"] = json!("k.md");
    let out = import(again).expect("a recorded file that is gone is not a competing file");
    assert_eq!(out["replaced"], 1);
}

/// #972: a replace used to be announced only as a count. `replaced_docs`
/// names each one — id, source and the title it had BEFORE — and is always
/// present, empty when nothing was replaced.
#[test]
fn memory_import_names_every_doc_it_replaced_with_its_previous_title() {
    let e = engine();
    let first = call(
        &e,
        "memory.import",
        json!({ "docs": [{ "title": "Old title", "body": "b", "source": "r/a.md" }] }),
    )
    .unwrap();
    assert_eq!(first["replaced_docs"], json!([]), "{first}");
    let id = first["docs"][0]["id"].clone();

    let second = call(
        &e,
        "memory.import",
        json!({ "docs": [
            { "title": "New title", "body": "b2", "source": "r/a.md" },
            { "title": "Other", "body": "c", "source": "r/c.md" }
        ] }),
    )
    .unwrap();
    assert_eq!(
        second["replaced_docs"],
        json!([{ "id": id, "source": "r/a.md", "previous_title": "Old title" }]),
        "{second}"
    );
}

/// #86/D221: a byte-identical re-import is a true no-op. The doc keeps its
/// rev and `modified`, writes no event, is not counted or named as replaced,
/// and is reported `unchanged`. Changed origin metadata alone (a `touch`) is
/// the same content, so it is still unchanged. An edited file still replaces
/// and bumps the rev.
#[test]
fn memory_import_of_identical_content_is_a_no_op_and_reports_unchanged() {
    let e = engine();
    let doc = |body: &str, mtime: i64| {
        json!({ "title": "Deploy", "body": body, "source": "r/deploy.md",
                "origin_path": "/x/r/deploy.md", "origin_mtime": mtime, "origin_size": 9 })
    };
    let events = |e: &Engine| {
        call(e, "event.list", json!({ "entity": "doc" })).unwrap()["events"]
            .as_array()
            .unwrap()
            .len()
    };
    let first = call(&e, "memory.import", json!({ "docs": [doc("v1", 100)] })).unwrap();
    assert_eq!(first["unchanged"], 0, "{first}");
    let id = first["docs"][0]["id"].as_str().unwrap().to_string();
    let before = call(&e, "memory.get", json!({ "id": id.clone() })).unwrap();
    let n = events(&e);

    // Same bytes, the file only touched: mtime moved, content did not.
    let again = call(&e, "memory.import", json!({ "docs": [doc("v1", 200)] })).unwrap();
    assert_eq!(again["replaced"], 0, "{again}");
    assert_eq!(again["unchanged"], 1, "{again}");
    assert_eq!(again["replaced_docs"], json!([]), "{again}");
    assert_eq!(again["docs"][0]["id"], id, "{again}");
    assert_eq!(again["docs"][0]["replaced"], false, "{again}");
    assert_eq!(again["docs"][0]["unchanged"], true, "{again}");
    assert_eq!(again["docs"][0]["_rev"], 0, "{again}");
    let after = call(&e, "memory.get", json!({ "id": id.clone() })).unwrap();
    assert_eq!(after["_rev"], before["_rev"], "rev must not move: {after}");
    assert_eq!(after["modified"], before["modified"], "{after}");
    assert_eq!(events(&e), n, "an unchanged re-import writes no event");
    // The origin columns still follow the file, so the freshness check
    // (memory.refresh) keeps its fast path.
    assert_eq!(after["origin_mtime"], 200, "{after}");

    // An edit still replaces and bumps.
    let edited = call(&e, "memory.import", json!({ "docs": [doc("v2", 300)] })).unwrap();
    assert_eq!(edited["replaced"], 1, "{edited}");
    assert_eq!(edited["unchanged"], 0, "{edited}");
    assert_eq!(edited["docs"][0]["unchanged"], false, "{edited}");
    let changed = call(&e, "memory.get", json!({ "id": id })).unwrap();
    assert_eq!(changed["_rev"], 1, "{changed}");
    assert_eq!(events(&e), n + 1);
}

/// #86/D221: naming a different `project` than the stored doc's is a change,
/// so a byte-identical body does not make that re-import a no-op.
#[test]
fn memory_import_that_moves_a_docs_project_is_not_unchanged() {
    let e = engine();
    call(&e, "project.create", json!({ "name": "ledger" })).unwrap();
    let docs = json!([{ "title": "T", "body": "b", "source": "r/a.md" }]);
    call(&e, "memory.import", json!({ "docs": docs })).unwrap();
    let moved = call(
        &e,
        "memory.import",
        json!({ "docs": docs, "project": "ledger" }),
    )
    .unwrap();
    assert_eq!(moved["replaced"], 1, "{moved}");
    assert_eq!(moved["unchanged"], 0, "{moved}");
    let same = call(
        &e,
        "memory.import",
        json!({ "docs": docs, "project": "ledger" }),
    )
    .unwrap();
    assert_eq!(same["unchanged"], 1, "{same}");
    let bare = call(&e, "memory.import", json!({ "docs": docs })).unwrap();
    assert_eq!(
        bare["unchanged"], 1,
        "no project named keeps the scope: {bare}"
    );
}

/// #972/D203 review: `Path::exists` answers `false` on a metadata error, so a
/// stored file that is present but unreadable — a directory whose mode shut
/// this user out — read as "gone" and let the replace overwrite its doc. An
/// error is not an absence: the guard refuses, and the stored doc stays.
#[cfg(unix)]
#[test]
fn memory_import_refuses_a_replace_when_the_stored_file_cannot_be_checked() {
    use std::os::unix::fs::PermissionsExt;
    let fx = OriginFixture::new("guard-unreadable");
    let locked = fx.dir.join("locked");
    std::fs::create_dir_all(&locked).unwrap();
    let mine = locked.join("a.md");
    std::fs::write(&mine, "# Mine\n\nmine body").unwrap();
    let theirs = fx.write("b.md", "# Theirs\n\ntheirs body");
    let e = engine();
    let mut first = fx.doc(&mine);
    first["source"] = json!("clouter/README.md");
    let id = call(&e, "memory.import", json!({ "docs": [first] })).expect("first import")["docs"]
        [0]["id"]
        .as_str()
        .unwrap()
        .to_string();

    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
    // Root reads through any mode: there is no error to provoke then.
    let provoked = mine.try_exists().is_err();
    let mut other = fx.doc(&theirs);
    other["source"] = json!("clouter/README.md");
    let out = call(&e, "memory.import", json!({ "docs": [other] }));
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
    if !provoked {
        return;
    }

    let err = out.expect_err("an unreadable stored file must not be overwritten");
    assert_eq!(err.code, ErrorCode::BadRequest, "{err:?}");
    assert!(err.message.contains(&id), "{}", err.message);
    let got = call(&e, "memory.get", json!({ "id": id })).unwrap();
    assert_eq!(got["title"], "Mine", "the existing doc must be untouched");
}

/// #972/D203 review: a linked worktree shares its main checkout's keys, so
/// importing the same file from it replaces the main checkout's doc. Both
/// files exist and their paths differ, but they resolve to one git common
/// dir — one repository — so the guard lets it through. Laid out by hand
/// (a `.git` file naming a gitdir whose `commondir` leads back), as
/// `import_source`'s own worktree test does.
#[test]
fn memory_import_replaces_a_main_checkout_doc_from_its_linked_worktree() {
    let fx = OriginFixture::new("guard-worktree");
    let base = std::fs::canonicalize(&fx.dir).unwrap();
    let main = base.join("clouter");
    let gitdir = main.join(".git").join("worktrees").join("wt");
    std::fs::create_dir_all(&gitdir).unwrap();
    std::fs::write(gitdir.join("commondir"), "../..\n").unwrap();
    let wt = base.join("clouter-wt");
    std::fs::create_dir_all(&wt).unwrap();
    std::fs::write(wt.join(".git"), format!("gitdir: {}\n", gitdir.display())).unwrap();
    let from_main = main.join("README.md");
    std::fs::write(&from_main, "# Main\n\nmain body").unwrap();
    let from_wt = wt.join("README.md");
    std::fs::write(&from_wt, "# Worktree\n\nworktree body").unwrap();

    let e = engine();
    let mut first = fx.doc(&from_main);
    first["source"] = json!("clouter/README.md");
    call(&e, "memory.import", json!({ "docs": [first] })).expect("main checkout import");
    let mut second = fx.doc(&from_wt);
    second["source"] = json!("clouter/README.md");
    let out = call(&e, "memory.import", json!({ "docs": [second] }))
        .expect("a worktree of the same repository replaces its doc");
    assert_eq!(out["replaced"], 1, "{out}");
}

/// #972/D203 review: the worktree allowance is one repository, not one
/// directory name. Two independent clones both called `clouter` each carry
/// their own `.git`, so a replace across them is still refused.
#[test]
fn memory_import_still_refuses_a_replace_across_two_clones_of_one_name() {
    let fx = OriginFixture::new("guard-clones");
    let base = std::fs::canonicalize(&fx.dir).unwrap();
    let mut files = Vec::new();
    for parent in ["one", "two"] {
        let repo = base.join(parent).join("clouter");
        std::fs::create_dir_all(repo.join(".git")).unwrap();
        let file = repo.join("README.md");
        std::fs::write(&file, format!("# {parent}\n\nbody")).unwrap();
        files.push(file);
    }

    let e = engine();
    let mut first = fx.doc(&files[0]);
    first["source"] = json!("clouter/README.md");
    call(&e, "memory.import", json!({ "docs": [first] })).expect("first clone import");
    let mut second = fx.doc(&files[1]);
    second["source"] = json!("clouter/README.md");
    let err = call(&e, "memory.import", json!({ "docs": [second] }))
        .expect_err("two clones under one name are two repositories");
    assert_eq!(err.code, ErrorCode::Conflict, "{err:?}");
}

// ---- #81: memory engine gaps ---------------------------------------------------

/// `memory.update` naming only `body` leaves `source` and `project` as they
/// were: absent is not `null`. Losing the source would also hide the doc from
/// `memory.import`'s replace-by-source lookup, so the next import would add a
/// second copy.
#[test]
fn memory_update_naming_only_a_body_keeps_the_source_and_project() {
    let e = engine();
    call(&e, "project.create", json!({ "name": "ledger" })).expect("project");
    let added = call(
        &e,
        "memory.add",
        json!({ "title": "A", "body": "v1", "source": "docs/a.md", "project": "ledger" }),
    )
    .unwrap();
    let id = added["id"].as_str().unwrap().to_string();

    let updated = call(&e, "memory.update", json!({ "id": id, "body": "v2" })).unwrap();
    assert_eq!(updated["source"], "docs/a.md", "{updated}");
    assert_eq!(updated["project"], "ledger", "{updated}");
    let doc = call(&e, "memory.get", json!({ "id": id })).unwrap();
    assert_eq!(doc["source"], "docs/a.md", "{doc}");
    assert_eq!(doc["project"], "ledger", "{doc}");

    let out = call(
        &e,
        "memory.import",
        json!({ "docs": [{ "title": "A", "body": "v3", "source": "docs/a.md" }] }),
    )
    .unwrap();
    assert_eq!(out["docs"][0]["replaced"], true, "{out}");
    assert_eq!(out["docs"][0]["id"], id.as_str(), "{out}");
}

/// A re-import that names a doc but no project must not null its scope; the
/// stored row, not just the reported answer, keeps `ledger`.
#[test]
fn memory_import_replace_never_nulls_the_stored_project() {
    let e = engine();
    call(&e, "project.create", json!({ "name": "ledger" })).expect("project");
    call(
        &e,
        "memory.import",
        json!({ "docs": [{ "title": "A", "body": "v1", "source": "a.md" }], "project": "ledger" }),
    )
    .unwrap();
    call(
        &e,
        "memory.import",
        json!({ "docs": [{ "title": "A", "body": "v2", "source": "a.md" }] }),
    )
    .unwrap();
    let project: Option<String> = e
        .conn()
        .query_row("SELECT project FROM docs WHERE source = 'a.md'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(project.as_deref(), Some("ledger"));
}

/// `include_unscoped` widens the annotation arm too: a note on a task with no
/// project is found from a project-scoped search, a note on another project's
/// task is not.
#[test]
fn include_unscoped_admits_annotations_on_unscoped_tasks_and_not_other_projects() {
    let e = engine();
    // A task added after the first project exists inherits it, so the
    // unscoped one goes in while no project does.
    let loose = e.task_add(&json!({ "title": "loose task" })).unwrap();
    e.annotation_add(&json!({ "ref": loose["short_id"], "body": "retries are bounded" }))
        .unwrap();
    for name in ["alpha", "beta"] {
        e.project_create(&json!({ "name": name })).unwrap();
    }
    for (title, project) in [("alpha task", "alpha"), ("beta task", "beta")] {
        let t = e
            .task_add(&json!({ "title": title, "project": project }))
            .unwrap();
        e.annotation_add(&json!({ "ref": t["short_id"], "body": "retries are bounded" }))
            .unwrap();
    }

    let titles = |v: &Value| -> Vec<String> {
        let mut t: Vec<String> = v["hits"]
            .as_array()
            .unwrap()
            .iter()
            .map(|h| h["title"].as_str().unwrap().to_string())
            .collect();
        t.sort();
        t
    };
    let strict = call(
        &e,
        "memory.search",
        json!({ "query": "retries", "project": "alpha", "scope": "annotations" }),
    )
    .unwrap();
    assert_eq!(titles(&strict), ["alpha task"], "{strict}");
    let widened = call(
        &e,
        "memory.search",
        json!({
            "query": "retries", "project": "alpha", "scope": "annotations",
            "include_unscoped": true
        }),
    )
    .unwrap();
    assert_eq!(titles(&widened), ["alpha task", "loose task"], "{widened}");
}

/// `limit: 0` answers an empty page with a null `next_offset`; a client
/// walking `next_offset` would otherwise be handed 0 forever.
#[test]
fn memory_list_with_limit_zero_ends_the_walk() {
    let e = engine();
    call(&e, "memory.add", json!({ "title": "A", "body": "one" })).unwrap();
    let out = call(&e, "memory.list", json!({ "limit": 0 })).unwrap();
    assert_eq!(out["count"], 0, "{out}");
    assert_eq!(out["total"], 1, "{out}");
    assert!(out["next_offset"].is_null(), "{out}");
}

/// D292: a count-only search page ends the walk too; `next_offset: 0` would
/// hand a client walking it the same empty page forever.
#[test]
fn memory_search_with_limit_zero_ends_the_walk() {
    let e = engine();
    call(
        &e,
        "memory.add",
        json!({ "title": "A", "body": "zebra crossing" }),
    )
    .unwrap();
    for mode in ["lexical", "hybrid"] {
        let out = call(
            &e,
            "memory.search",
            json!({ "query": "zebra", "limit": 0, "mode": mode }),
        )
        .unwrap();
        assert_eq!(out["count"], 0, "{mode}: {out}");
        assert_eq!(out["total"], 1, "{mode}: {out}");
        assert!(out["next_offset"].is_null(), "{mode}: {out}");
    }
}

/// The unknown-column refusal names the columns of the scope searched, not the
/// generic all-scope sentence.
#[test]
fn a_raw_query_against_an_unknown_column_names_the_scopes_own_columns() {
    let e = engine();
    call(&e, "memory.add", json!({ "title": "A", "body": "release" })).unwrap();
    let t = call(&e, "task.add", json!({ "title": "Ship" })).unwrap();
    call(
        &e,
        "annotation.add",
        json!({ "ref": t["short_id"], "body": "release" }),
    )
    .unwrap();
    for (scope, cols) in [("docs", "title, body)"), ("annotations", "body)")] {
        let err = call(
            &e,
            "memory.search",
            json!({ "query": "nope:release", "raw": true, "scope": scope }),
        )
        .expect_err("no such column");
        assert!(
            err.message.contains(&format!("scope {scope:?}: {cols}")),
            "{scope}: {}",
            err.message
        );
    }
}

// ---- D240: source_prefix ---------------------------------------------------

/// D240's store: two lessons under `.lessons/` (one in project `alpha`), more
/// other docs than a page of one holds, sources only LIKE's wildcards would
/// confuse, a doc with no source and an annotation, all saying the same.
fn lessons_store() -> Engine {
    let e = engine();
    let body = "login errors after the identity provider change";
    let add = |title: &str, source: Option<&str>, project: Option<&str>| {
        let mut p = json!({ "title": title, "body": body });
        if let Some(s) = source {
            p["source"] = json!(s);
        }
        if let Some(pr) = project {
            p["project"] = json!(pr);
        }
        call(&e, "memory.add", p).expect("doc");
    };
    add("lesson", Some(".lessons/login.md"), None);
    for n in 0..4 {
        add(&format!("adr {n}"), Some(&format!("docs/adr-{n}.md")), None);
    }
    add("percent", Some("a%b/x.md"), None);
    add("underscore", Some("a_b/x.md"), None);
    add("wild", Some("aXb/x.md"), None);
    add("no source", None, None);
    call(&e, "project.create", json!({ "name": "alpha" })).expect("project");
    add("alpha lesson", Some(".lessons/alpha.md"), Some("alpha"));
    let task = call(&e, "task.add", json!({ "title": "t" })).expect("task");
    call(
        &e,
        "annotation.add",
        json!({ "ref": task["short_id"], "body": body }),
    )
    .expect("note");
    e
}

/// D240: `source_prefix` keeps only docs whose stored source starts with it,
/// in every mode, before the page is cut and before the count; annotations,
/// which carry no stored source, never come back.
#[test]
fn source_prefix_keeps_only_docs_whose_source_starts_with_it() {
    let e = lessons_store();
    for mode in ["lexical", "hybrid", "semantic"] {
        let out = search(
            &e,
            json!({ "query": "login errors", "mode": mode, "source_prefix": ".lessons/" }),
        );
        assert_eq!(
            hit_titles(&out),
            ["alpha lesson", "lesson"],
            "{mode}: {out}"
        );
        assert_eq!(out["total"], json!(2), "{mode}: {out}");
        // A one-word query and a page of one: the lesson is still on it, and
        // the count is the matches alone.
        let one = search(
            &e,
            json!({ "query": "errors", "mode": mode, "limit": 1, "source_prefix": ".lessons/l" }),
        );
        assert_eq!(hit_titles(&one), ["lesson"], "{mode}: {one}");
        assert_eq!(one["total"], json!(1), "{mode}: {one}");
        assert_eq!(one["has_more"], json!(false), "{mode}: {one}");
    }
}

/// D240: the prefix is literal and case-sensitive — `%` and `_` are no
/// wildcards — and a doc with no source never matches.
#[test]
fn source_prefix_is_literal_and_case_sensitive() {
    let e = lessons_store();
    for (prefix, want) in [
        ("a%", vec!["percent"]),
        ("a_", vec!["underscore"]),
        (".LESSONS/", vec![]),
    ] {
        let out = search(
            &e,
            json!({ "query": "login", "mode": "lexical", "source_prefix": prefix }),
        );
        assert_eq!(hit_titles(&out), want, "{prefix}: {out}");
    }
}

/// D240: it combines with `project` and `include_unscoped`, both filters
/// applying.
#[test]
fn source_prefix_combines_with_project() {
    let e = lessons_store();
    let strict = search(
        &e,
        json!({ "query": "login", "source_prefix": ".lessons/", "project": "alpha" }),
    );
    assert_eq!(hit_titles(&strict), ["alpha lesson"], "{strict}");
    let widened = search(
        &e,
        json!({
            "query": "login", "source_prefix": ".lessons/",
            "project": "alpha", "include_unscoped": true,
        }),
    );
    assert_eq!(
        hit_titles(&widened),
        ["alpha lesson", "lesson"],
        "{widened}"
    );
}

/// D240 with D33: an empty prefix, and a prefix beside `scope: annotations`
/// (which carry no stored source), change nothing and are refused.
#[test]
fn source_prefix_that_changes_nothing_is_refused() {
    let e = lessons_store();
    for params in [
        json!({ "query": "login", "source_prefix": "" }),
        json!({ "query": "login", "source_prefix": ".lessons/", "scope": "annotations" }),
    ] {
        let err = call(&e, "memory.search", params.clone()).expect_err("refused");
        assert_eq!(err.code, ErrorCode::BadRequest, "{params}");
        assert!(err.message.contains("source_prefix"), "{}", err.message);
    }
}

/// #4202/D251: `project: null` clears a doc's project, so a standing ruling
/// moves to unscoped without a re-add; omitted leaves it, `""` stays refused.
#[test]
fn memory_update_project_null_clears_the_scope_and_omitted_keeps_it() {
    let e = engine();
    call(&e, "project.create", json!({ "name": "ledger" })).expect("project");
    call(&e, "project.create", json!({ "name": "other" })).expect("project");
    let added = call(
        &e,
        "memory.add",
        json!({ "title": "Rule", "body": "zebrafish ruling", "project": "ledger", "standing": true }),
    )
    .unwrap();
    let id = added["id"].as_str().unwrap().to_string();

    // Omitted: unchanged. "": refused as before.
    let kept = call(
        &e,
        "memory.update",
        json!({ "id": id, "body": "zebrafish ruling v2" }),
    )
    .unwrap();
    assert_eq!(kept["project"], "ledger", "{kept}");
    let refused = call(&e, "memory.update", json!({ "id": id, "project": "" })).unwrap_err();
    assert!(refused.message.contains("project"), "{}", refused.message);

    let in_other = |e: &Engine| {
        call(
            e,
            "memory.search",
            json!({ "query": "zebrafish", "project": "other", "include_unscoped": true }),
        )
        .unwrap()["hits"]
            .as_array()
            .unwrap()
            .len()
    };
    assert_eq!(in_other(&e), 0);

    // null as the only field is a complete request and bumps the rev.
    let before = call(&e, "memory.update", json!({ "id": id, "standing": true })).unwrap()["_rev"]
        .as_i64()
        .unwrap();
    let cleared = call(&e, "memory.update", json!({ "id": id, "project": null })).unwrap();
    assert!(cleared["project"].is_null(), "{cleared}");
    assert_eq!(cleared["_rev"], before + 1, "{cleared}");
    let doc = call(&e, "memory.get", json!({ "id": id })).unwrap();
    assert!(doc["project"].is_null(), "{doc}");
    assert_eq!(in_other(&e), 1);
}

/// #22 (D305): `memory.get` without the new params answers the doc whole and
/// unmarked, the frozen shape; `max_body_bytes` cuts on a character boundary
/// and `body_offset` starts the slice, both marked so the reader can walk on.
#[test]
fn memory_get_answers_whole_unless_asked_to_cut_and_marks_the_slice() {
    let e = engine();
    let body = "ab—cd".repeat(4); // `—` is three bytes
    let id = e
        .memory_add(&json!({ "title": "t", "body": body }))
        .expect("add")["id"]
        .clone();

    let whole = call(&e, "memory.get", json!({ "id": id })).unwrap();
    assert_eq!(whole["body"], json!(body));
    for key in [
        "body_truncated",
        "body_bytes",
        "body_offset",
        "next_body_offset",
    ] {
        assert!(whole.get(key).is_none(), "{key} on an uncut read: {whole}");
    }

    // 3 lands inside the first `—`, so the cut steps back to 2.
    let cut = call(&e, "memory.get", json!({ "id": id, "max_body_bytes": 3 })).unwrap();
    assert_eq!(cut["body"], json!("ab"));
    assert_eq!(cut["body_truncated"], json!(true));
    assert_eq!(cut["body_bytes"], json!(body.len()));
    assert_eq!(cut["next_body_offset"], json!(2));

    let rest = call(
        &e,
        "memory.get",
        json!({ "id": id, "body_offset": 2, "max_body_bytes": 1000 }),
    )
    .unwrap();
    assert_eq!(rest["body"], json!(&body[2..]));
    assert_eq!(rest["body_offset"], json!(2));
    assert!(rest.get("next_body_offset").is_none(), "{rest}");

    // An offset inside a character steps back to its start; one past the
    // end is an empty tail, not an error.
    let mid = call(&e, "memory.get", json!({ "id": id, "body_offset": 3 })).unwrap();
    assert_eq!(mid["body_offset"], json!(2));
    let past = call(&e, "memory.get", json!({ "id": id, "body_offset": 999 })).unwrap();
    assert_eq!(past["body"], json!(""));
    assert_eq!(past["body_offset"], json!(body.len()));
}

/// D305, review round 1: a cap smaller than the next character still takes
/// that whole character, so `next_body_offset` always moves past where the
/// slice started and a walk cannot stall on a four-byte emoji.
#[test]
fn a_cap_below_one_character_still_advances_by_that_character() {
    let e = engine();
    let body = "\u{1F600}abc";
    let id = e
        .memory_add(&json!({ "title": "t", "body": body }))
        .expect("add")["id"]
        .clone();
    for cap in [0, 1, 3] {
        let cut = call(&e, "memory.get", json!({ "id": id, "max_body_bytes": cap })).unwrap();
        assert_eq!(cut["body"], json!("\u{1F600}"), "cap {cap}");
        assert_eq!(cut["next_body_offset"], json!(4), "cap {cap}");
        let on = call(
            &e,
            "memory.get",
            json!({ "id": id, "body_offset": 4, "max_body_bytes": cap.min(1) }),
        )
        .unwrap();
        assert_eq!(on["body"], json!("a"), "cap {cap}");
        assert_eq!(on["next_body_offset"], json!(5), "cap {cap}");
    }
}
