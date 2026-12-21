//! A stored link: `link.list`, `link.remove`, what goes with a removed node, and
//! the events.

use crate::common::{call, engine, ok};
use crate::support::fixture;
use serde_json::{json, Value};
use tasqx_core::ErrorCode;

// ---- link.list --------------------------------------------------------------

/// A link is listed from either end: a node's neighbourhood is what points at
/// it as much as what it points at, and a caller holding one id should not have
/// to ask twice.
#[test]
fn list_answers_from_both_directions_and_filters_by_relation() {
    let e = engine();
    let (_, _, doc) = fixture(&e);
    ok(
        &e,
        "link.add",
        json!({ "from": 1, "to": 2, "relation": "references" }),
    );
    ok(
        &e,
        "link.add",
        json!({ "from": doc, "to": 1, "relation": "supersedes" }),
    );

    let both = ok(&e, "link.list", json!({ "ref": 1 }));
    assert_eq!(both["total"], json!(2), "#1 is an endpoint of both");
    assert_eq!(both["count"], json!(2));

    let filtered = ok(
        &e,
        "link.list",
        json!({ "ref": 1, "relation": "supersedes" }),
    );
    assert_eq!(filtered["total"], json!(1));
    assert_eq!(filtered["links"][0]["relation"], json!("supersedes"));

    let other_end = ok(&e, "link.list", json!({ "ref": 2 }));
    assert_eq!(other_end["total"], json!(1));

    let whole_store = ok(&e, "link.list", json!({}));
    assert_eq!(
        whole_store["total"],
        json!(2),
        "an omitted `ref` lists the store's links"
    );
}

/// Newest first and paged like every other list (D70): `total` is what matched
/// before the window, `next_offset` is null once nothing is left.
#[test]
fn list_pages_newest_first() {
    let e = engine();
    fixture(&e);
    for relation in ["references", "supersedes", "implements_decision"] {
        ok(
            &e,
            "link.add",
            json!({ "from": 1, "to": 2, "relation": relation }),
        );
    }

    let first = ok(&e, "link.list", json!({ "ref": 1, "limit": 2 }));
    assert_eq!(first["count"], json!(2));
    assert_eq!(first["total"], json!(3));
    assert_eq!(first["next_offset"], json!(2));
    assert_eq!(
        first["links"][0]["relation"],
        json!("implements_decision"),
        "ids are UUIDv7, so newest first is id DESC"
    );

    let second = ok(
        &e,
        "link.list",
        json!({ "ref": 1, "limit": 2, "offset": 2 }),
    );
    assert_eq!(second["count"], json!(1));
    assert_eq!(second["next_offset"], Value::Null);
    assert_eq!(second["links"][0]["relation"], json!("references"));
}

// ---- link.remove ------------------------------------------------------------

/// Removing twice is `not_found` the second time: there is nothing left to
/// remove, and answering ok would be D33's unfalsifiable write.
#[test]
fn remove_deletes_once_and_is_not_found_afterwards() {
    let e = engine();
    fixture(&e);
    let id = ok(
        &e,
        "link.add",
        json!({ "from": 1, "to": 2, "relation": "references" }),
    )["id"]
        .as_str()
        .expect("link id")
        .to_string();

    let removed = ok(&e, "link.remove", json!({ "id": id.clone() }));
    assert_eq!(removed, json!({ "id": id, "removed": true }));
    assert_eq!(ok(&e, "link.list", json!({ "ref": 1 }))["total"], json!(0));

    let again = call(&e, "link.remove", json!({ "id": id.clone() }))
        .expect_err("a second removal has nothing to remove");
    assert_eq!(again.code, ErrorCode::NotFound);
    assert!(again.message.contains(&id), "{}", again.message);
}

// ---- cascade ----------------------------------------------------------------

/// `memory.remove` is a hard delete, so a link naming that doc would otherwise
/// be an edge to nothing — invisible to every reader that resolves its
/// endpoints, yet still in the table (the dangling-dependency shape D12 fixed
/// with foreign keys, which a polymorphic endpoint cannot have).
#[test]
fn removing_a_doc_removes_its_links_and_removing_an_annotation_does_not() {
    let e = engine();
    let (_, _, doc) = fixture(&e);
    ok(
        &e,
        "link.add",
        json!({ "from": 1, "to": doc.clone(), "relation": "references" }),
    );
    ok(
        &e,
        "link.add",
        json!({ "from": doc.clone(), "to": 2, "relation": "supersedes" }),
    );
    let annotation = ok(&e, "annotation.add", json!({ "ref": 1, "body": "note" }))["annotation"]
        ["id"]
        .as_str()
        .expect("annotation id")
        .to_string();
    ok(
        &e,
        "link.add",
        json!({ "from": format!("annotation:{annotation}"), "to": 2, "relation": "references" }),
    );

    ok(&e, "memory.remove", json!({ "id": doc }));
    assert_eq!(
        ok(&e, "link.list", json!({}))["total"],
        json!(1),
        "both links naming the removed doc must go, in the same transaction"
    );

    ok(
        &e,
        "annotation.remove",
        json!({ "ref": 1, "annotation_id": annotation }),
    );
    assert_eq!(
        ok(&e, "link.list", json!({}))["total"],
        json!(1),
        "an annotation tombstone leaves the node in place, so its links stay"
    );
}

// ---- events -----------------------------------------------------------------

/// Both writes append an event under the new `link` entity, so the audit log
/// and `event.list {entity:"link"}` can answer what happened to an edge that
/// belongs to no single task.
#[test]
fn link_writes_append_events_under_the_link_entity() {
    let e = engine();
    fixture(&e);
    let id = ok(
        &e,
        "link.add",
        json!({ "from": 1, "to": 2, "relation": "references" }),
    )["id"]
        .as_str()
        .expect("link id")
        .to_string();
    ok(&e, "link.remove", json!({ "id": id.clone() }));

    let events = ok(&e, "event.list", json!({ "entity": "link" }));
    let ops: Vec<&str> = events["events"]
        .as_array()
        .expect("events")
        .iter()
        .map(|ev| ev["op"].as_str().expect("op"))
        .collect();
    assert_eq!(ops, ["link.remove", "link.add"]);
    for ev in events["events"].as_array().expect("events") {
        assert_eq!(ev["entity"], json!("link"));
        assert_eq!(ev["entity_id"], json!(id));
    }
    assert_eq!(
        events["events"][1]["payload"]["relation"],
        json!("references")
    );
}
