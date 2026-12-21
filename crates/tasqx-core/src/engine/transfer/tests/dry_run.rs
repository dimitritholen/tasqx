//! `dry_run` answers as the real run does and writes nothing.

use super::*;

/// D184 composes with D185: a merge can be rehearsed. The report names
/// the side that would have won and the store is left byte-identical.
#[test]
fn store_import_merge_with_dry_run_writes_nothing() {
    let e = Engine::open_in_memory().expect("open");
    let added = e
        .task_add(&json!({ "title": "the stored title" }))
        .expect("add");
    let id = added["id"].as_str().expect("id").to_string();
    let sid = added["short_id"].as_i64().expect("short_id");
    let before = e.store_export(&json!({})).expect("export");

    let r = e
        .store_import(&json!({
            "merge": true,
            "dry_run": true,
            "tasks": [{
                "id": id,
                "short_id": sid,
                "title": "the payload title",
                "modified": "2099-01-01T00:00:00Z",
                "annotations": [{ "body": "written over there" }],
            }],
        }))
        .expect("a dry merge");
    assert_eq!(r["dry_run"], json!(true), "{r}");
    assert_eq!(
        r["merged"],
        json!([{
            "id": id,
            "took": "payload",
            "from_payload": ["title"],
            "from_store": [],
            "tracked_delta_seconds": 0,
        }]),
        "{r}"
    );

    let after = e.store_export(&json!({})).expect("export");
    assert_eq!(after, before, "a dry run must write nothing");
}

/// D184: `dry_run` runs the whole import — renumbering (D177), a doc merge
/// (D183), a link (D181) — and rolls the transaction back. The answer
/// must name every one of those outcomes exactly as a real import would,
/// while the store itself, its event log and the payload's own ids are
/// left exactly as they were.
#[test]
fn store_import_dry_run_reports_everything_and_writes_nothing() {
    const DEST_TASK: &str = "0193aaaa-0000-7000-8000-0000000000d1";
    const DEST_DOC: &str = "0193aaaa-0000-7000-8000-0000000000d2";
    const PAYLOAD_TASK: &str = "0193aaaa-0000-7000-8000-0000000000d3";
    const PAYLOAD_DOC: &str = "0193aaaa-0000-7000-8000-0000000000d4";
    const LINK: &str = "0193aaaa-0000-7000-8000-0000000000d5";

    let e = Engine::open_in_memory().expect("open");
    e.store_import(&json!({
        "tasks": [{ "id": DEST_TASK, "short_id": 1, "title": "destination task" }],
        "docs": [{
            "id": DEST_DOC,
            "source": "docs/a.md",
            "title": "this store's spelling",
            "body": "the copy already here",
            "modified": "2026-09-01T00:00:00Z",
            "_rev": 1,
        }],
    }))
    .expect("seed the destination");

    let payload = json!({
        // Collides with DEST_TASK's short_id, so it must renumber.
        "tasks": [{ "id": PAYLOAD_TASK, "short_id": 1, "title": "payload task" }],
        // Collides with DEST_DOC's source, newer `modified`, so it must merge.
        "docs": [{
            "id": PAYLOAD_DOC,
            "source": "docs/a.md",
            "title": "the other machine's spelling",
            "body": "the newer copy",
            "modified": "2026-09-02T00:00:00Z",
            "_rev": 0,
        }],
        "links": [{
            "id": LINK,
            "from": format!("task:{PAYLOAD_TASK}"),
            "to": format!("memory:{PAYLOAD_DOC}"),
            "relation": "references",
        }],
    });

    let before = e.store_export(&json!({})).expect("export before dry run");
    let events_before =
        e.event_list(&json!({ "limit": 1000 })).expect("event.list")["count"].clone();

    let mut dry = payload.clone();
    dry["dry_run"] = json!(true);
    let r = e.store_import(&dry).expect("dry run");

    assert_eq!(r["dry_run"], json!(true), "{r}");
    assert_eq!(
        r["renumbered"].as_array().expect("renumbered array").len(),
        1,
        "{r}"
    );
    assert_eq!(
        r["docs_merged"]
            .as_array()
            .expect("docs_merged array")
            .len(),
        1,
        "{r}"
    );
    assert_eq!(r["links_imported"], json!(1), "{r}");

    let after = e.store_export(&json!({})).expect("export after dry run");
    assert_eq!(
        after, before,
        "a dry run must leave the store byte-identical"
    );
    let events_after =
        e.event_list(&json!({ "limit": 1000 })).expect("event.list")["count"].clone();
    assert_eq!(
        events_after, events_before,
        "no event survives a rolled-back transaction"
    );
    assert_eq!(
        e.task_get(&json!({ "ref": PAYLOAD_TASK }))
            .unwrap_err()
            .code,
        ErrorCode::NotFound,
        "the payload's task was never kept"
    );

    // The same document, for real, must report the same outcomes.
    let real = e.store_import(&payload).expect("real run");
    assert_eq!(real["renumbered"], r["renumbered"], "{real}");
    assert_eq!(real["docs_merged"], r["docs_merged"], "{real}");
    assert_eq!(real["links_imported"], r["links_imported"], "{real}");
    assert_eq!(real["dry_run"], json!(false), "{real}");
}

/// #801(b): a payload doc with no `id` of its own mints one to merge
/// under (D183) — under a rolled-back `dry_run` (D184) that id is
/// undone, and a real run mints a DIFFERENT one, so `dropped_id` used
/// to name a different, made-up id on each run. `docs_merged` must
/// report `dropped_id: null` instead, so a dry run and the real run it
/// previews agree.
#[test]
fn store_import_dry_run_and_real_run_agree_on_docs_merged_for_a_doc_without_id() {
    const DEST_DOC: &str = "0193aaaa-0000-7000-8000-0000000000f5";
    let e = Engine::open_in_memory().expect("open");
    e.store_import(&json!({
        "tasks": [],
        "docs": [{
            "id": DEST_DOC,
            "source": "docs/a.md",
            "title": "this store's spelling",
            "body": "the copy already here",
            "modified": "2026-09-01T00:00:00Z",
            "_rev": 1,
        }],
    }))
    .expect("seed the destination");

    // No `id` at all — the payload leaves it to be minted.
    let payload = json!({
        "tasks": [],
        "docs": [{
            "source": "docs/a.md",
            "title": "the other machine's spelling",
            "body": "the newer copy",
            "modified": "2026-09-02T00:00:00Z",
        }],
    });

    let mut dry = payload.clone();
    dry["dry_run"] = json!(true);
    let previewed = e.store_import(&dry).expect("dry run");
    let real = e.store_import(&payload).expect("real run");

    assert_eq!(
        previewed["docs_merged"][0]["dropped_id"],
        json!(null),
        "a payload doc without an id must report a null dropped_id, not a minted one: \
         {previewed}"
    );
    assert_eq!(
        previewed["docs_merged"], real["docs_merged"],
        "a dry run must preview exactly what the real run then reports"
    );
}

/// D184: a refusal surfaces on a dry run exactly as it does on a real one
/// — the transaction never reaches its rollback-or-commit line at all.
#[test]
fn store_import_dry_run_still_refuses_what_the_real_run_refuses() {
    let e = Engine::open_in_memory().expect("open");
    const FIRST: &str = "0193aaaa-0000-7000-8000-0000000000e1";
    const SECOND: &str = "0193aaaa-0000-7000-8000-0000000000e2";
    let err = e
        .store_import(&json!({
            "dry_run": true,
            "tasks": [
                { "id": FIRST, "short_id": 9, "title": "first" },
                { "id": SECOND, "short_id": 9, "title": "second" },
            ],
        }))
        .expect_err("one short_id cannot address two tasks, dry run or not");
    assert_eq!(err.code, ErrorCode::Conflict, "{}", err.message);
    assert_eq!(
        exported_task_count(&e),
        0,
        "a refused document writes nothing"
    );
}

/// `dry_run` guards a real write, so a value that is not a boolean is
/// refused rather than coerced — the same rule `opt_bool` enforces
/// everywhere else.
#[test]
fn store_import_refuses_a_non_boolean_dry_run() {
    let e = Engine::open_in_memory().expect("open");
    let err = e
        .store_import(&json!({ "tasks": [], "dry_run": "true" }))
        .expect_err("a string is not a boolean");
    assert_eq!(err.code, ErrorCode::BadRequest, "{}", err.message);
    assert!(err.message.contains("dry_run"), "{}", err.message);
}
