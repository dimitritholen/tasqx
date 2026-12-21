//! The `_rev` guard of a replacing import, and the merge that goes by `modified`.

use super::*;

/// #177: restoring an OLDER export over a store that has since gathered
/// more annotations and a tag used to silently regress the task to the
/// stale snapshot — the newer child rows are DELETEd and reinserted from
/// the payload's own (older) list, with no refusal and no report of what
/// was lost. `_rev` is exported on every task and bumped by every one of
/// those writes (D13's `expected_rev` already trusts it as an optimistic-
/// concurrency token); this pins that a stale payload is refused by name
/// instead, and that the refusal writes NOTHING — the live annotations and
/// tag survive exactly as they were.
#[test]
fn store_import_refuses_a_stale_rev_that_would_discard_newer_annotations_and_tags() {
    let e = Engine::open_in_memory().expect("open");
    let added = e.task_add(&json!({ "title": "the task" })).expect("add");
    let sid = added["short_id"].as_i64().expect("short_id");
    e.annotation_add(&json!({ "ref": sid, "body": "monday: original context" }))
        .expect("annotate");

    // The "monday" backup: _rev 2 (add, then one annotation).
    let monday = e.store_export(&json!({})).expect("export");
    assert_eq!(monday["tasks"][0]["_rev"], json!(2), "{monday}");

    // A week of work happens: two more annotations and a tag, each
    // bumping `_rev` past what the backup carries.
    e.annotation_add(&json!({ "ref": sid, "body": "tuesday: found the root cause" }))
        .expect("annotate");
    e.annotation_add(&json!({ "ref": sid, "body": "wednesday: fix landed" }))
        .expect("annotate");
    e.tag_add(&json!({ "ref": sid, "tags": ["shipped"] }))
        .expect("tag");
    let live = e.store_export(&json!({})).expect("export");
    assert_eq!(live["tasks"][0]["_rev"], json!(5), "{live}");
    assert_eq!(live["tasks"][0]["annotations"].as_array().unwrap().len(), 3);

    // Restoring the older backup must be refused, not silently applied.
    let err = e
        .store_import(&monday)
        .expect_err("an older _rev must not overwrite a newer task");
    assert_eq!(err.code, ErrorCode::Conflict, "{}", err.message);
    for needle in ["_rev 2", "_rev 5"] {
        assert!(err.message.contains(needle), "{}: {}", needle, err.message);
    }

    // The refusal wrote NOTHING: the annotations and tag from "the week
    // of work" are exactly as they were.
    let after = e.store_export(&json!({})).expect("export");
    assert_eq!(after, live, "a refused import must not touch the store");
}

/// D185 applies D3's per-field last-writer-wins at the import door: the
/// scalars follow the later `modified`, the one stamp two independently
/// minted stores mean the same thing by, and `merged` names which side won.
#[test]
fn store_import_merge_takes_scalars_from_the_later_modified_side() {
    let newer = Engine::open_in_memory().expect("open");
    let added = newer
        .task_add(&json!({ "title": "the stored title" }))
        .expect("add");
    let id = added["id"].as_str().expect("id").to_string();
    let sid = added["short_id"].as_i64().expect("short_id");

    let r = newer
        .store_import(&json!({
            "merge": true,
            "tasks": [{
                "id": id,
                "short_id": sid,
                "title": "the payload title",
                "modified": "2099-01-01T00:00:00Z",
            }],
        }))
        .expect("merge");
    assert_eq!(
        r["merged"],
        json!([{
            "id": id,
            "took": "payload",
            "from_payload": ["title"],
            "from_store": [],
            "tracked_delta_seconds": 0,
        }]),
        "a later payload wins the scalars, and says so: {r}"
    );
    let after = newer.task_get(&json!({ "ref": &id })).expect("get");
    assert_eq!(after["title"], json!("the payload title"), "{after}");

    // The same call with the stamps the other way round.
    let older = Engine::open_in_memory().expect("open");
    let added = older
        .task_add(&json!({ "title": "the stored title" }))
        .expect("add");
    let id = added["id"].as_str().expect("id").to_string();
    let sid = added["short_id"].as_i64().expect("short_id");
    let r = older
        .store_import(&json!({
            "merge": true,
            "tasks": [{
                "id": id,
                "short_id": sid,
                "title": "the payload title",
                "modified": "2000-01-01T00:00:00Z",
            }],
        }))
        .expect("merge");
    assert_eq!(
        r["merged"],
        json!([{
            "id": id,
            "took": "store",
            "from_payload": [],
            "from_store": ["title"],
            "tracked_delta_seconds": 0,
        }]),
        "an older payload leaves the scalars alone, and says so: {r}"
    );
    let after = older.task_get(&json!({ "ref": &id })).expect("get");
    assert_eq!(after["title"], json!("the stored title"), "{after}");
}

/// D185: the #177 `_rev` guard is skipped for a merged task. The two
/// counters were minted on stores that never saw each other's writes, so a
/// payload at a lower `_rev` is not a stale copy of this task — it is a
/// different count of a different history, which is D183's reasoning for
/// docs. The kept row takes `max(stored, payload) + 1`.
#[test]
fn store_import_merge_skips_the_rev_guard() {
    let e = Engine::open_in_memory().expect("open");
    let added = e
        .task_add(&json!({ "title": "the stored title" }))
        .expect("add");
    let id = added["id"].as_str().expect("id").to_string();
    let sid = added["short_id"].as_i64().expect("short_id");
    e.annotation_add(&json!({ "ref": sid, "body": "written here since" }))
        .expect("annotate");
    e.annotation_add(&json!({ "ref": sid, "body": "and again" }))
        .expect("annotate");
    let stored_rev = e.store_export(&json!({})).expect("export")["tasks"][0]["_rev"]
        .as_i64()
        .expect("_rev");
    assert!(stored_rev > 1, "the store must be ahead: {stored_rev}");

    let payload = json!({
        "tasks": [{
            "id": id,
            "short_id": sid,
            "title": "from the other machine",
            "modified": "2099-01-01T00:00:00Z",
            "_rev": 1,
            "annotations": [{ "body": "written over there" }],
        }],
    });
    let err = e
        .store_import(&payload)
        .expect_err("without merge the guard still bites");
    assert_eq!(err.code, ErrorCode::Conflict, "{}", err.message);

    let mut merged = payload.clone();
    merged["merge"] = json!(true);
    let r = e.store_import(&merged).expect("a merge must not refuse");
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
    assert_eq!(
        after["tasks"][0]["_rev"],
        json!(stored_rev + 1),
        "max(stored, payload) + 1: {after}"
    );
    assert_eq!(
        after["tasks"][0]["annotations"]
            .as_array()
            .expect("annotations")
            .len(),
        3,
        "both sides' notes: {after}"
    );
}

/// D138's contract, pinned: without `merge` the payload stays authoritative
/// about a known task's child rows — they are replaced wholesale — and a
/// payload behind the stored `_rev` is still refused.
#[test]
fn store_import_without_merge_still_replaces_wholesale_and_guards_rev() {
    let e = Engine::open_in_memory().expect("open");
    let added = e.task_add(&json!({ "title": "the task" })).expect("add");
    let id = added["id"].as_str().expect("id").to_string();
    let sid = added["short_id"].as_i64().expect("short_id");
    e.annotation_add(&json!({ "ref": sid, "body": "written here" }))
        .expect("annotate");
    e.check_add(&json!({ "ref": sid, "body": "claimed here" }))
        .expect("check");
    e.tag_add(&json!({ "ref": sid, "tags": ["here"] }))
        .expect("tag");

    let stale = json!({ "tasks": [{
        "id": id, "short_id": sid, "title": "the task", "_rev": 1,
    }]});
    let err = e
        .store_import(&stale)
        .expect_err("a payload behind the stored _rev is still refused");
    assert_eq!(err.code, ErrorCode::Conflict, "{}", err.message);

    let r = e
        .store_import(&json!({ "tasks": [{
            "id": id,
            "short_id": sid,
            "title": "the task",
            "_rev": 99,
            "annotations": [{ "body": "written over there" }],
            "checks": [{ "body": "claimed over there" }],
        }]}))
        .expect("import");
    assert_eq!(
        r["merged"],
        json!([]),
        "`merged` is always present, empty without the flag: {r}"
    );

    let after = e.store_export(&json!({})).expect("export");
    let t = &after["tasks"][0];
    assert_eq!(
        t["annotations"].as_array().expect("annotations").len(),
        1,
        "the payload replaces the notes wholesale: {t}"
    );
    assert_eq!(
        t["annotations"][0]["body"],
        json!("written over there"),
        "{t}"
    );
    assert_eq!(
        t["checks"].as_array().expect("checks").len(),
        1,
        "and the checks: {t}"
    );
    assert_eq!(t["checks"][0]["body"], json!("claimed over there"), "{t}");
    assert_eq!(t["tags"], json!([]), "and the tags: {t}");
}
