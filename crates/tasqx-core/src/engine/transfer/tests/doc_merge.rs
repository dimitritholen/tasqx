//! A doc that lands on the row that already holds its source.

use super::*;

/// #800(b): the D183 lookup above matches a payload doc by `source`, not
/// by its own `id` — so that `id` can already be a DIFFERENT live doc
/// here, under some other source. Folding it onto `kept_id` would merge
/// two files into one row, so this is a `conflict`, not a merge.
#[test]
fn store_import_refuses_a_payload_id_that_names_a_different_live_doc() {
    const X: &str = "0193aaaa-0000-7000-8000-0000000000f3";
    const Y: &str = "0193aaaa-0000-7000-8000-0000000000f4";
    let e = Engine::open_in_memory().expect("open");
    e.store_import(&json!({
        "tasks": [],
        "docs": [
            {
                "id": X,
                "source": "docs/a.md",
                "title": "x",
                "body": "x's text",
            },
            {
                "id": Y,
                "source": "docs/b.md",
                "title": "y",
                "body": "y's text",
            },
        ],
    }))
    .expect("seed the destination");
    let before = e.store_export(&json!({})).expect("export");

    let err = e
        .store_import(&json!({
            "tasks": [],
            "docs": [{
                "id": X,
                "source": "docs/b.md",
                "title": "x, relabelled as y's file",
                "body": "must not land anywhere",
                "modified": "2026-09-03T00:00:00Z",
            }],
        }))
        .expect_err("X is itself a live doc here, not a second holder of Y's source");
    assert_eq!(err.code, ErrorCode::Conflict, "{}", err.message);
    for named in [X, Y, "docs/b.md"] {
        assert!(
            err.message.contains(named),
            "the refusal must name both docs and the source ({named}): {}",
            err.message
        );
    }
    assert_eq!(
        e.store_export(&json!({})).expect("export"),
        before,
        "a refused import writes nothing at all"
    );
}

/// D183: two machines that each ran `tasqx memory import docs/` hold one
/// file under one `source` (D179) and two ids, because each store minted
/// its own. D174 already says the source IS the doc's identity, so the
/// arriving row is the same doc, not a second holder to refuse — and the
/// later `modified` carries the text, the way the later edit does
/// everywhere else.
#[test]
fn store_import_merges_a_doc_onto_the_one_holding_its_source_when_the_payload_is_newer() {
    const OURS: &str = "0193aaaa-0000-7000-8000-0000000000a1";
    const THEIRS: &str = "0193aaaa-0000-7000-8000-0000000000b1";
    let e = Engine::open_in_memory().expect("open");
    e.store_import(&json!({
        "tasks": [],
        "docs": [{
            "id": OURS,
            "source": "docs/a.md",
            "title": "this store's spelling",
            "body": "the copy imported here",
            "modified": "2026-09-01T00:00:00Z",
            "_rev": 3,
        }],
    }))
    .expect("seed the destination");

    let r = e
        .store_import(&json!({
            "tasks": [],
            "docs": [{
                "id": THEIRS,
                "source": "docs/a.md",
                "title": "the other machine's spelling",
                "body": "the copy imported there, later",
                "modified": "2026-09-02T00:00:00Z",
                "_rev": 0,
            }],
        }))
        .expect("a doc whose source another id holds must merge, not conflict");

    assert_eq!(r["docs_imported"], json!(1), "{r}");
    assert_eq!(
        r["docs_merged"],
        json!([{
            "source": "docs/a.md",
            "kept_id": OURS,
            "dropped_id": THEIRS,
            "took": "payload",
        }]),
        "every merge is reported, with both ids and which copy won: {r}"
    );

    let after = e.store_export(&json!({})).expect("export");
    assert_eq!(
        after["docs"].as_array().expect("docs").len(),
        1,
        "one source is one doc (D174): {after}"
    );
    assert_eq!(after["docs"][0]["id"], json!(OURS), "{after}");
    assert_eq!(
        after["docs"][0]["body"],
        json!("the copy imported there, later"),
        "the later `modified` carries the text: {after}"
    );
    assert_eq!(
        after["docs"][0]["title"],
        json!("the other machine's spelling"),
        "{after}"
    );
    assert_eq!(
        after["docs"][0]["_rev"],
        json!(4),
        "a text-changing write bumps the kept row's own counter (D143): {after}"
    );

    let err = e
        .memory_get(&json!({ "id": THEIRS }))
        .expect_err("the payload's id is dropped, not stored beside the one it merged onto");
    assert_eq!(err.code, ErrorCode::NotFound, "{}", err.message);
}

/// The other half of D183's tiebreak: a payload no newer than the row
/// already here changes nothing — the merge is still reported, because the
/// caller's id was dropped either way.
#[test]
fn store_import_keeps_the_stored_doc_when_the_payload_is_older_or_equal() {
    const OURS: &str = "0193aaaa-0000-7000-8000-0000000000a2";
    const THEIRS: &str = "0193aaaa-0000-7000-8000-0000000000b2";
    let e = Engine::open_in_memory().expect("open");
    e.store_import(&json!({
        "tasks": [],
        "docs": [{
            "id": OURS,
            "source": "docs/a.md",
            "title": "kept",
            "body": "the copy this store already has",
            "modified": "2026-09-02T00:00:00Z",
            "_rev": 3,
        }],
    }))
    .expect("seed the destination");
    let before = e.store_export(&json!({})).expect("export");

    let r = e
        .store_import(&json!({
            "tasks": [],
            "docs": [{
                "id": THEIRS,
                "source": "docs/a.md",
                "title": "older",
                "body": "the copy imported there, earlier",
                "modified": "2026-09-01T00:00:00Z",
                "_rev": 99,
            }],
        }))
        .expect("import");

    assert_eq!(
        r["docs_merged"],
        json!([{
            "source": "docs/a.md",
            "kept_id": OURS,
            "dropped_id": THEIRS,
            "took": "store",
        }]),
        "{r}"
    );
    assert_eq!(
        e.store_export(&json!({})).expect("export"),
        before,
        "an older payload must not touch the row, not even its rev — a high \
         `_rev` on an independently minted row is not a later edit"
    );
}

/// Idempotence, the rule every other section of this method follows: the
/// same document imported twice leaves the store exactly as the first run
/// left it. The second run still REPORTS the merge — the report is about
/// the payload id that was dropped, not about bytes that changed.
#[test]
fn store_import_of_the_same_merged_document_twice_is_a_no_op() {
    const OURS: &str = "0193aaaa-0000-7000-8000-0000000000a3";
    const THEIRS: &str = "0193aaaa-0000-7000-8000-0000000000b3";
    let e = Engine::open_in_memory().expect("open");
    e.store_import(&json!({
        "tasks": [],
        "docs": [{
            "id": OURS,
            "source": "docs/a.md",
            "title": "ours",
            "body": "v1",
            "modified": "2026-09-01T00:00:00Z",
        }],
    }))
    .expect("seed the destination");
    let payload = json!({
        "tasks": [],
        "docs": [{
            "id": THEIRS,
            "source": "docs/a.md",
            "title": "theirs",
            "body": "v2",
            "modified": "2026-09-02T00:00:00Z",
        }],
    });

    e.store_import(&payload).expect("first import");
    let once = e.store_export(&json!({})).expect("export");

    let r = e.store_import(&payload).expect("second import");
    assert_eq!(
        r["docs_merged"][0]["took"],
        json!("store"),
        "the second run finds its own text already here, at the same instant: {r}"
    );
    assert_eq!(
        e.store_export(&json!({})).expect("export"),
        once,
        "importing the same document twice must change nothing the second time"
    );
}

/// D181 built the remap seam for exactly this: a link naming the payload's
/// doc id has to land on the row this store kept, or the restored graph
/// points at a doc nobody here holds. Its events follow the same table.
#[test]
fn a_link_to_a_merged_doc_follows_the_kept_id() {
    const OURS: &str = "0193aaaa-0000-7000-8000-0000000000a5";
    const THEIRS: &str = "0193aaaa-0000-7000-8000-0000000000b5";
    const TASK: &str = "0193aaaa-0000-7000-8000-0000000000c5";
    const LINK: &str = "0193aaaa-0000-7000-8000-0000000000d5";
    const EVENT: &str = "0193aaaa-0000-7000-8000-0000000000e5";
    let e = Engine::open_in_memory().expect("open");
    e.store_import(&json!({
        "tasks": [],
        "docs": [{
            "id": OURS,
            "source": "docs/a.md",
            "title": "ours",
            "body": "v1",
            "modified": "2026-09-01T00:00:00Z",
        }],
    }))
    .expect("seed the destination");

    e.store_import(&json!({
        "tasks": [{ "id": TASK, "short_id": 40, "title": "cites the doc" }],
        "docs": [{
            "id": THEIRS,
            "source": "docs/a.md",
            "title": "theirs",
            "body": "v2",
            "modified": "2026-09-02T00:00:00Z",
        }],
        "links": [{
            "id": LINK,
            "from": format!("task:{TASK}"),
            "to": format!("memory:{THEIRS}"),
            "relation": "references",
        }],
        "events": [{
            "id": EVENT,
            "entity": "doc",
            "entity_id": THEIRS,
            "op": "memory.update",
            "ts": "2026-09-02T00:00:00Z",
        }],
    }))
    .expect("import");

    let links = e.link_list(&json!({})).expect("link.list");
    assert_eq!(
        links["links"][0]["to"],
        json!(format!("memory:{OURS}")),
        "the end must follow the merge onto the row this store kept: {links}"
    );
    let events = e
        .event_list(&json!({ "entity": "doc" }))
        .expect("event.list");
    assert!(
        events["events"]
            .as_array()
            .expect("events")
            .iter()
            .any(|ev| ev["id"] == json!(EVENT) && ev["entity_id"] == json!(OURS)),
        "the merged doc's history must land under the id that kept the source: {events}"
    );
}

/// #800(c): a staged link EVENT's `entity_id` follows `link_remap` (pass
/// 2c, the twin-link table), but its own `payload` also spells the edge's
/// ends as free-standing `from`/`to` strings, which that remap never
/// touches. A doc end D183's docs pass merged away must be rewritten
/// there too, or the replayed history still names an id nobody here
/// holds.
#[test]
fn a_staged_link_event_names_the_kept_doc_in_its_payload() {
    const KEPT: &str = "0193aaaa-0000-7000-8000-0000000000f5";
    const DROPPED: &str = "0193aaaa-0000-7000-8000-0000000000f6";
    const TASK: &str = "0193aaaa-0000-7000-8000-0000000000f7";
    const LINK: &str = "0193aaaa-0000-7000-8000-0000000000f8";
    const EVENT: &str = "0193aaaa-0000-7000-8000-0000000000f9";
    let e = Engine::open_in_memory().expect("open");
    e.store_import(&json!({
        "tasks": [],
        "docs": [{
            "id": KEPT,
            "source": "docs/a.md",
            "title": "kept",
            "body": "v1",
            "modified": "2026-09-01T00:00:00Z",
        }],
    }))
    .expect("seed the destination");

    let r = e
        .store_import(&json!({
            "tasks": [{ "id": TASK, "short_id": 41, "title": "cites the doc" }],
            "docs": [{
                "id": DROPPED,
                "source": "docs/a.md",
                "title": "dropped",
                "body": "v2",
                "modified": "2026-09-02T00:00:00Z",
            }],
            "links": [{
                "id": LINK,
                "from": format!("task:{TASK}"),
                "to": format!("memory:{DROPPED}"),
                "relation": "references",
            }],
            "events": [{
                "id": EVENT,
                "entity": "link",
                "entity_id": LINK,
                "op": "link.add",
                "payload": {
                    "from": format!("task:{TASK}"),
                    "to": format!("memory:{DROPPED}"),
                    "relation": "references",
                },
                "ts": "2026-09-02T00:00:00Z",
            }],
        }))
        .expect("import");
    assert_eq!(r["docs_merged"][0]["kept_id"], json!(KEPT), "{r}");

    let events = e
        .event_list(&json!({ "entity": "link" }))
        .expect("event.list");
    let events = events["events"].as_array().expect("events array");
    let stored = events
        .iter()
        .find(|ev| ev["id"] == json!(EVENT))
        .expect("the staged event lands under its own id");
    assert_eq!(
        stored["payload"]["to"],
        json!(format!("memory:{KEPT}")),
        "the payload must name the doc that kept the source, not the one the merge \
         dropped: {stored}"
    );
    assert_eq!(
        stored["payload"]["from"],
        json!(format!("task:{TASK}")),
        "a non-memory end is left exactly as given: {stored}"
    );
}
