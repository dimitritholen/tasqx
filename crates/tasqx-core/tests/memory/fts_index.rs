//! What the FTS index holds: a write that changes or removes a body takes the old
//! words out, and frontmatter is found by a search and never shown in a snippet.

use crate::common::{call, engine};
use crate::support::assert_fts_intact;
use serde_json::json;
use tasqx_core::Engine;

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
/// `annotation.add` does (engine/undo/annotations.rs) and that `store.import` does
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
