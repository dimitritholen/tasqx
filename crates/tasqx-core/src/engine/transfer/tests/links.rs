//! Links between nodes, exported and imported.

use super::*;

/// D181: the `links` table used to be left out of the archive entirely, so
/// a full backup restored with no graph edges at all — beside an event log
/// that described every edge that was supposed to be there. The document
/// carries the rows now, and a restore reproduces them one for one.
#[test]
fn store_export_then_import_reproduces_every_link_row() {
    let a = Engine::open_in_memory().expect("open");
    let one = a.task_add(&json!({ "title": "one" })).expect("add");
    let two = a.task_add(&json!({ "title": "two" })).expect("add");
    let doc = a
        .memory_add(&json!({ "title": "the ruling", "body": "why it is so" }))
        .expect("doc");
    let doc_ref = format!("memory:{}", doc["id"].as_str().expect("doc id"));
    a.link_add(&json!({
        "from": one["short_id"].clone(),
        "to": two["short_id"].clone(),
        "relation": "references",
    }))
    .expect("task -> task");
    a.link_add(&json!({
        "from": two["short_id"].clone(),
        "to": doc_ref,
        "relation": "derived_from",
        "metadata": { "why": "the note" },
    }))
    .expect("task -> doc");

    let document = a.store_export(&json!({})).expect("export");
    assert_eq!(
        document["links"].as_array().expect("links array").len(),
        2,
        "an unfiltered export carries every row: {document}"
    );
    assert_eq!(document["dropped_links"], json!(0), "{document}");

    let b = Engine::open_in_memory().expect("open");
    let r = b.store_import(&document).expect("import");
    assert_eq!(r["links_imported"], json!(2), "{r}");

    let links = |e: &Engine| e.link_list(&json!({})).expect("link.list")["links"].clone();
    assert_eq!(
        links(&b),
        links(&a),
        "every link row comes back whole — id, both ends, relation and metadata"
    );
    // And the document the restored store writes is the one it was handed:
    // D12's round trip now covers the graph's edges too.
    assert_eq!(
        b.store_export(&json!({})).expect("re-export")["links"],
        document["links"],
        "export -> import -> export is identity for links"
    );
}

/// A filtered export carries a link only when BOTH its ends are nodes the
/// document itself carries — the same trim `depends_on` has had since D12,
/// for the same reason: an edge naming a node this document does not hold
/// is a dangling pointer the import would refuse outright.
#[test]
fn filtered_export_keeps_only_links_with_both_ends_and_reports_dropped_links() {
    let e = Engine::open_in_memory().expect("open");
    e.project_create(&json!({ "name": "kept" })).expect("kept");
    e.project_create(&json!({ "name": "other" }))
        .expect("other");
    let inside = e
        .task_add(&json!({ "title": "inside", "project": "kept" }))
        .expect("add");
    let also = e
        .task_add(&json!({ "title": "also inside", "project": "kept" }))
        .expect("add");
    let outside = e
        .task_add(&json!({ "title": "outside", "project": "other" }))
        .expect("add");
    let within = e
        .link_add(&json!({
            "from": inside["short_id"].clone(),
            "to": also["short_id"].clone(),
            "relation": "references",
        }))
        .expect("both ends inside");
    e.link_add(&json!({
        "from": inside["short_id"].clone(),
        "to": outside["short_id"].clone(),
        "relation": "references",
    }))
    .expect("one end outside");

    let document = e
        .store_export(&json!({ "filter": "project:kept" }))
        .expect("export");
    let links = document["links"].as_array().expect("links array");
    assert_eq!(links.len(), 1, "only the edge inside the slice: {document}");
    assert_eq!(links[0]["id"], within["id"], "{document}");
    assert_eq!(
        document["dropped_links"],
        json!(1),
        "losing an edge silently is what this counter exists to prevent: {document}"
    );

    // The count reports the FILTER, not the store: unfiltered, both rows
    // travel and nothing is dropped.
    let whole = e.store_export(&json!({})).expect("export");
    assert_eq!(whole["links"].as_array().expect("links").len(), 2);
    assert_eq!(whole["dropped_links"], json!(0), "{whole}");
}

/// The import's own half of the same rule: a link naming an end that is
/// neither in the payload nor already in the store is refused by name,
/// exactly as a dangling `depends_on` is — and the whole import writes
/// nothing, because it is one transaction.
#[test]
fn store_import_refuses_a_link_whose_end_is_absent() {
    let e = Engine::open_in_memory().expect("open");
    let t = e.task_add(&json!({ "title": "here" })).expect("add");
    let mut document = e.store_export(&json!({})).expect("export");
    const GONE: &str = "0193aaaa-0000-7000-8000-0000000000ee";
    const LINK: &str = "0193aaaa-0000-7000-8000-0000000000dd";
    document["links"] = json!([{
        "id": LINK,
        "from": format!("task:{}", t["id"].as_str().expect("id")),
        "to": format!("task:{GONE}"),
        "relation": "references",
        "metadata": null,
        "created_at": "2026-09-16T09:00:00Z",
    }]);

    let b = Engine::open_in_memory().expect("open");
    let err = b
        .store_import(&document)
        .expect_err("an end nobody holds is a dangling pointer");
    assert_eq!(err.code, ErrorCode::BadRequest, "{}", err.message);
    for named in [LINK, GONE, "task"] {
        assert!(
            err.message.contains(named),
            "the refusal must name the link and the missing end ({named}): {}",
            err.message
        );
    }
    assert_eq!(
        exported_task_count(&b),
        0,
        "a refused import writes nothing at all"
    );
}

/// `annotation.remove` keeps the row and sets `removed` (D113). A payload
/// link naming that id is the same dangling end as one naming nothing at
/// all (task #799): the destination holds a corpse, not a node, and a
/// `node_exists` that disagreed would let the edge in only for D181's own
/// export to drop it on the very next round trip.
///
/// The owning task is deliberately NOT in the payload's `tasks` array:
/// `import_annotations` replaces a task's annotations wholesale on every
/// import that touches it, which would wipe the tombstone as a side
/// effect and test the wrong thing — the dangling-end refusal this test
/// is after, not "the row is gone entirely" the GONE test above already
/// covers.
#[test]
fn store_import_refuses_a_link_to_an_annotation_the_destination_holds_as_a_tombstone() {
    let e = Engine::open_in_memory().expect("open");
    let owner = e
        .task_add(&json!({ "title": "owns the annotation" }))
        .expect("add");
    let note = e
        .annotation_add(&json!({ "ref": owner["short_id"].clone(), "body": "a note" }))
        .expect("annotate");
    let note = note["annotation"]["id"]
        .as_str()
        .expect("annotation id")
        .to_string();
    e.annotation_remove(&json!({ "ref": owner["short_id"].clone(), "annotation_id": note }))
        .expect("remove");

    const LINKER: &str = "0193aaaa-0000-7000-8000-0000000000aa";
    const LINK: &str = "0193aaaa-0000-7000-8000-0000000000ab";
    let document = json!({ "tasks": [{
        "id": LINKER,
        "short_id": 99,
        "title": "from another store",
        "created": "2026-09-16T09:00:00Z",
        "modified": "2026-09-16T09:00:00Z",
        "_rev": 1,
    }], "links": [{
        "id": LINK,
        "from": format!("task:{LINKER}"),
        "to": format!("annotation:{note}"),
        "relation": "references",
        "metadata": null,
        "created_at": "2026-09-16T09:00:00Z",
    }] });

    let before = exported_task_count(&e);
    let err = e
        .store_import(&document)
        .expect_err("a tombstoned annotation is not a node a link can name");
    assert_eq!(err.code, ErrorCode::BadRequest, "{}", err.message);
    for named in [LINK, note.as_str(), "annotation"] {
        assert!(
            err.message.contains(named),
            "the refusal must name the link and the tombstoned end ({named}): {}",
            err.message
        );
    }
    assert_eq!(
        exported_task_count(&e),
        before,
        "a refused import writes nothing at all"
    );
    assert_eq!(
        e.link_list(&json!({})).expect("link.list")["links"]
            .as_array()
            .expect("links array")
            .len(),
        0,
        "no link row for a refused import"
    );
}

/// Both ends are resolved through the remap table the task, doc and project
/// passes build, never through the payload's own id: `upsert_project` keeps
/// the DESTINATION's row when a project of that name is already here, so a
/// `project:<payload id>` end has to land on the id this store holds.
#[test]
fn store_import_resolves_link_ends_through_the_remap_table() {
    let a = Engine::open_in_memory().expect("open");
    let theirs = a
        .project_create(&json!({ "name": "shared" }))
        .expect("project")["id"]
        .as_str()
        .expect("id")
        .to_string();
    let t = a
        .task_add(&json!({ "title": "cites the project", "project": "shared" }))
        .expect("add");
    a.link_add(&json!({
        "from": t["short_id"].clone(),
        "to": format!("project:{theirs}"),
        "relation": "references",
    }))
    .expect("task -> project");
    let document = a.store_export(&json!({})).expect("export");

    let b = Engine::open_in_memory().expect("open");
    let ours = b
        .project_create(&json!({ "name": "shared" }))
        .expect("the same name, this store's own row")["id"]
        .as_str()
        .expect("id")
        .to_string();
    assert_ne!(theirs, ours, "precondition: two stores mint two ids");

    let r = b.store_import(&document).expect("import");
    assert_eq!(r["links_imported"], json!(1), "{r}");
    let links = b.link_list(&json!({})).expect("link.list");
    assert_eq!(
        links["links"][0]["to"],
        json!(format!("project:{ours}")),
        "the end must follow the remap onto the row this store kept: {links}"
    );
}

/// `link.add` refuses an edge from a node to itself, and import is not a
/// back door around it: without this guard a payload could mint through
/// `store.import` the very row the API declines to write, and re-export it
/// to every downstream store.
#[test]
fn store_import_refuses_a_self_link_and_writes_nothing() {
    let a = Engine::open_in_memory().expect("open");
    a.task_add(&json!({ "title": "here" })).expect("add");
    let mut document = a.store_export(&json!({})).expect("export");
    let id = document["tasks"][0]["id"].as_str().expect("id").to_string();
    const LINK: &str = "0193aaaa-0000-7000-8000-0000000000aa";
    document["links"] = json!([{
        "id": LINK,
        "from": format!("task:{id}"),
        "to": format!("task:{id}"),
        "relation": "references",
        "metadata": null,
        "created_at": "2026-09-16T09:00:00Z",
    }]);

    let b = Engine::open_in_memory().expect("open");
    let err = b
        .store_import(&document)
        .expect_err("a node cannot link to itself");
    assert_eq!(err.code, ErrorCode::BadRequest, "{}", err.message);
    assert!(
        err.message.contains(LINK) && err.message.contains("itself"),
        "the refusal must name the link and the rule: {}",
        err.message
    );
    assert_eq!(
        exported_task_count(&b),
        0,
        "a refused import writes nothing at all"
    );
}

/// #180's rule for `tasks`, applied to `links`: one id addresses exactly
/// one link, so a document stating two under the same id is refused rather
/// than applied twice by the upsert — which would keep only the LAST while
/// `links_imported` counted both.
#[test]
fn store_import_refuses_a_link_id_repeated_in_one_document() {
    let a = Engine::open_in_memory().expect("open");
    let one = a.task_add(&json!({ "title": "one" })).expect("add");
    let two = a.task_add(&json!({ "title": "two" })).expect("add");
    let mut document = a.store_export(&json!({})).expect("export");
    let one = format!("task:{}", one["id"].as_str().expect("id"));
    let two = format!("task:{}", two["id"].as_str().expect("id"));
    const LINK: &str = "0193aaaa-0000-7000-8000-0000000000bb";
    document["links"] = json!([
        { "id": LINK, "from": one, "to": two, "relation": "references" },
        { "id": LINK, "from": two, "to": one, "relation": "references" },
    ]);

    let b = Engine::open_in_memory().expect("open");
    let err = b
        .store_import(&document)
        .expect_err("one id addresses exactly one link");
    assert_eq!(err.code, ErrorCode::Conflict, "{}", err.message);
    assert!(
        err.message.contains(LINK) && err.message.contains("same payload"),
        "the refusal must name the link and say it is the same payload: {}",
        err.message
    );
    assert_eq!(
        exported_task_count(&b),
        0,
        "a refused import writes nothing at all"
    );
}

/// `created_at` passes the same date gate `created`/`modified` do on a task
/// and a doc: a stamp no reader can parse used to be written to the column
/// verbatim, so every reader downstream read the column back as garbage.
#[test]
fn store_import_refuses_a_link_with_an_unparseable_created_at() {
    let a = Engine::open_in_memory().expect("open");
    let one = a.task_add(&json!({ "title": "one" })).expect("add");
    let two = a.task_add(&json!({ "title": "two" })).expect("add");
    let mut document = a.store_export(&json!({})).expect("export");
    const LINK: &str = "0193aaaa-0000-7000-8000-0000000000cc";
    document["links"] = json!([{
        "id": LINK,
        "from": format!("task:{}", one["id"].as_str().expect("id")),
        "to": format!("task:{}", two["id"].as_str().expect("id")),
        "relation": "references",
        "created_at": "whenever",
    }]);

    let b = Engine::open_in_memory().expect("open");
    let err = b
        .store_import(&document)
        .expect_err("a date no reader can parse");
    assert_eq!(err.code, ErrorCode::BadRequest, "{}", err.message);
    for named in [LINK, "created_at"] {
        assert!(
            err.message.contains(named),
            "the refusal must name the link and the field ({named}): {}",
            err.message
        );
    }
}

/// The twin branch keeps the STORE's row when the payload states an edge
/// this store already holds under another id — so the payload's link
/// EVENTS, which name the payload's id, used to be filed under a link row
/// that does not exist here, leaving `event.list` on the kept row silent
/// about everything the import brought.
#[test]
fn imported_link_events_follow_the_row_a_twin_import_kept() {
    let a = Engine::open_in_memory().expect("open");
    let one = a.task_add(&json!({ "title": "one" })).expect("add");
    let two = a.task_add(&json!({ "title": "two" })).expect("add");

    // The destination first, so both stores hold the SAME two task ids and
    // the edge below is the same edge stated twice.
    let b = Engine::open_in_memory().expect("open");
    b.store_import(&a.store_export(&json!({})).expect("export"))
        .expect("tasks only");
    let ours = b
        .link_add(&json!({
            "from": one["short_id"].clone(),
            "to": two["short_id"].clone(),
            "relation": "references",
        }))
        .expect("this store's own row")["id"]
        .as_str()
        .expect("id")
        .to_string();
    let theirs = a
        .link_add(&json!({
            "from": one["short_id"].clone(),
            "to": two["short_id"].clone(),
            "relation": "references",
        }))
        .expect("the same edge, the other store's id")["id"]
        .as_str()
        .expect("id")
        .to_string();
    assert_ne!(theirs, ours, "precondition: two stores mint two ids");

    let r = b
        .store_import(&a.store_export(&json!({})).expect("export"))
        .expect("import");
    assert_eq!(
        r["links_imported"],
        json!(1),
        "the same edge, not a second one: {r}"
    );

    let events = b
        .event_list(&json!({ "entity": "link" }))
        .expect("event.list");
    let events = events["events"].as_array().expect("events array");
    assert!(
        !events
            .iter()
            .any(|e| e["entity_id"].as_str() == Some(theirs.as_str())),
        "no event may name a link row this store does not hold: {events:?}"
    );
    assert_eq!(
        events
            .iter()
            .filter(|e| e["entity_id"].as_str() == Some(ours.as_str()))
            .count(),
        2,
        "this store's own `link.add` plus the payload's, both on the kept row: {events:?}"
    );
}

/// `annotation.remove` keeps the row and sets `removed` (D113), and an
/// export carries only the LIVE annotations — so an unfiltered export used
/// to ship a link to a tombstone it did not carry, and the import refused
/// that dangling end and rolled the whole restore back. The carried-endpoint
/// filter applies to every export now, counted like any other trim.
#[test]
fn an_unfiltered_export_drops_a_link_to_a_removed_annotation() {
    let e = Engine::open_in_memory().expect("open");
    let t = e.task_add(&json!({ "title": "the task" })).expect("add");
    let note = e
        .annotation_add(&json!({ "ref": t["short_id"].clone(), "body": "a note" }))
        .expect("annotate");
    let note = note["annotation"]["id"]
        .as_str()
        .expect("annotation id")
        .to_string();
    e.link_add(&json!({
        "from": t["short_id"].clone(),
        "to": format!("annotation:{note}"),
        "relation": "references",
    }))
    .expect("task -> annotation");
    e.annotation_remove(&json!({ "ref": t["short_id"].clone(), "annotation_id": note }))
        .expect("remove");

    let document = e.store_export(&json!({})).expect("export");
    assert_eq!(
        document["links"].as_array().expect("links array").len(),
        0,
        "a link to a tombstone the document does not carry must not travel: {document}"
    );
    assert_eq!(
        document["dropped_links"],
        json!(1),
        "losing an edge silently is what this counter exists to prevent: {document}"
    );

    let b = Engine::open_in_memory().expect("open");
    let r = b
        .store_import(&document)
        .expect("the document must restore, not refuse a dangling end");
    assert_eq!(r["links_imported"], json!(0), "{r}");
}
