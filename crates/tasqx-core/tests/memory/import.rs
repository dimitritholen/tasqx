//! What `memory.import` does to a doc that is already there: the id, `_rev` and
//! project it keeps, what it reports as replaced or unchanged, and that a batch is
//! all or nothing. A store export carries the docs too.

use crate::common::{call, engine};
use serde_json::{json, Value};
use tasqx_core::{Engine, ErrorCode};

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
