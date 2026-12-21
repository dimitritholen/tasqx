//! `link.add`: the relations and endpoints it takes, repeats and cycles, metadata
//! and `expected_rev`.

use crate::common::{call, engine, ok};
use crate::support::fixture;
use serde_json::{json, Value};
use tasqx_core::ErrorCode;

// ---- the relation registry --------------------------------------------------

/// D160 fixes the registry, and a typo in it must be refused the way every
/// other closed vocabulary here refuses one (D34): by naming the whole set, so
/// the correction is one glance away rather than one round trip.
#[test]
fn an_unregistered_relation_is_refused_and_names_the_seven() {
    let e = engine();
    fixture(&e);
    let err = call(
        &e,
        "link.add",
        json!({ "from": 1, "to": 2, "relation": "refrences" }),
    )
    .expect_err("an unknown relation must not be stored");
    assert_eq!(err.code, ErrorCode::BadRequest);
    for known in [
        "references",
        "supersedes",
        "implements_decision",
        "derived_from",
        "contradicts",
        "duplicates",
        "pins",
    ] {
        assert!(
            err.message.contains(known),
            "the refusal must list `{known}`: {}",
            err.message
        );
    }
}

// ---- endpoints --------------------------------------------------------------

/// A node cannot reference itself: the edge carries no information and every
/// traversal would have to special-case it.
#[test]
fn a_self_link_is_refused() {
    let e = engine();
    let (a, _, doc) = fixture(&e);
    for (from, to) in [(json!(1), json!(1)), (json!(a), json!(format!("task:{a}")))] {
        let err = call(
            &e,
            "link.add",
            json!({ "from": from, "to": to, "relation": "references" }),
        )
        .expect_err("a self-link must be refused");
        assert_eq!(err.code, ErrorCode::BadRequest);
    }
    // The same node reached by two spellings is still the same node.
    let err = call(
        &e,
        "link.add",
        json!({ "from": doc.clone(), "to": format!("memory:{doc}"), "relation": "references" }),
    )
    .expect_err("a self-link must be refused however it is spelled");
    assert_eq!(err.code, ErrorCode::BadRequest);
}

/// A reference that is well-formed and names nothing is `not_found` carrying
/// the reference back, on both halves and for both spellings the parser takes.
#[test]
fn a_missing_endpoint_is_not_found_by_short_id_and_by_uuid() {
    let e = engine();
    fixture(&e);
    let missing_task = call(
        &e,
        "link.add",
        json!({ "from": 1, "to": 9999, "relation": "references" }),
    )
    .expect_err("no task #9999");
    assert_eq!(missing_task.code, ErrorCode::NotFound);
    assert!(
        missing_task.message.contains("9999"),
        "the refusal must name the reference: {}",
        missing_task.message
    );

    let missing_doc = call(
        &e,
        "link.add",
        json!({
            "from": 1,
            "to": "memory:019f7c0a-3d51-7c42-9a08-1f0c4e5b62d7",
            "relation": "references",
        }),
    )
    .expect_err("no such doc");
    assert_eq!(missing_doc.code, ErrorCode::NotFound);
    assert!(
        missing_doc.message.contains("019f7c0a"),
        "the refusal must name the reference: {}",
        missing_doc.message
    );
}

/// `annotation.remove` keeps the row and sets `removed` (D113); `link.add`
/// must treat that row the way `store.import`'s own endpoint check now does
/// (task #799) — a tombstone is not a node, on either door.
#[test]
fn a_removed_annotation_is_not_found_as_a_link_endpoint() {
    let e = engine();
    fixture(&e);
    let annotation = ok(&e, "annotation.add", json!({ "ref": 1, "body": "note" }))["annotation"]
        ["id"]
        .as_str()
        .expect("annotation id")
        .to_string();
    ok(
        &e,
        "annotation.remove",
        json!({ "ref": 1, "annotation_id": annotation.clone() }),
    );

    let err = call(
        &e,
        "link.add",
        json!({
            "from": 2,
            "to": format!("annotation:{annotation}"),
            "relation": "references",
        }),
    )
    .expect_err("a tombstoned annotation is not a live node to link to");
    assert_eq!(err.code, ErrorCode::NotFound);
    assert!(
        err.message.contains(&annotation),
        "the refusal must name the reference: {}",
        err.message
    );
}

/// An unknown prefix is a malformed request, not a store miss — the split
/// `require_uuid_shape` already makes for memory ids, so a script can branch on
/// the exit code without parsing JSON.
#[test]
fn an_unknown_node_prefix_is_a_bad_request() {
    let e = engine();
    fixture(&e);
    let err = call(
        &e,
        "link.add",
        json!({ "from": 1, "to": "doc:12", "relation": "references" }),
    )
    .expect_err("`doc:` is not a node type");
    assert_eq!(err.code, ErrorCode::BadRequest);
    assert!(
        err.message.contains("task") && err.message.contains("memory"),
        "the refusal must name the accepted prefixes: {}",
        err.message
    );
}

/// Every spelling D160 gives a node resolves to the same stable id, so a client
/// that holds a short id and one that holds a uuid describe one edge.
#[test]
fn every_node_spelling_resolves_to_the_same_stable_id() {
    let e = engine();
    let (a, _, doc) = fixture(&e);
    let project = ok(&e, "project.create", json!({ "name": "work" }))["id"]
        .as_str()
        .expect("project id")
        .to_string();
    let annotation = ok(
        &e,
        "annotation.add",
        json!({ "ref": 1, "body": "the opening note" }),
    )["annotation"]["id"]
        .as_str()
        .expect("annotation id")
        .to_string();

    let from = |v: Value| -> String {
        ok(
            &e,
            "link.add",
            json!({ "from": v, "to": 2, "relation": "references" }),
        )["from"]
            .as_str()
            .expect("from")
            .to_string()
    };
    assert_eq!(from(json!(1)), format!("task:{a}"));
    assert_eq!(from(json!("1")), format!("task:{a}"));
    assert_eq!(from(json!(a.clone())), format!("task:{a}"));
    assert_eq!(from(json!(format!("task:{a}"))), format!("task:{a}"));
    assert_eq!(from(json!("task:1")), format!("task:{a}"));
    assert_eq!(from(json!(doc.clone())), format!("memory:{doc}"));
    assert_eq!(
        from(json!(format!("memory:{doc}"))),
        format!("memory:{doc}")
    );
    assert_eq!(
        from(json!(format!("annotation:{annotation}"))),
        format!("annotation:{annotation}")
    );
    assert_eq!(
        from(json!(format!("project:{project}"))),
        format!("project:{project}")
    );
    assert_eq!(from(json!("project:work")), format!("project:{project}"));
}

// ---- duplicates and cycles --------------------------------------------------

/// A duplicate is idempotent and SAYS SO: `created:false` beside the id the
/// first call minted, so a caller re-running after losing scrollback can tell
/// the two apart — `dependency.add`'s `inserted` for the explicit edges.
#[test]
fn a_duplicate_link_is_idempotent_and_reports_created_false() {
    let e = engine();
    fixture(&e);
    let first = ok(
        &e,
        "link.add",
        json!({ "from": 1, "to": 2, "relation": "references" }),
    );
    assert_eq!(first["created"], json!(true));

    let second = ok(
        &e,
        "link.add",
        json!({ "from": 1, "to": 2, "relation": "references", "metadata": { "note": "again" } }),
    );
    assert_eq!(second["created"], json!(false));
    assert_eq!(second["id"], first["id"], "the existing link comes back");
    assert_eq!(
        second["metadata"], first["metadata"],
        "a duplicate must not overwrite the metadata the first call stored"
    );
    assert_eq!(
        ok(&e, "link.list", json!({ "ref": 1 }))["total"],
        json!(1),
        "the second call must not have inserted a row"
    );
}

/// A different relation between the same two nodes is a different link: the
/// UNIQUE key carries the relation, so `references` and `contradicts` coexist.
#[test]
fn the_same_pair_can_carry_two_relations() {
    let e = engine();
    fixture(&e);
    ok(
        &e,
        "link.add",
        json!({ "from": 1, "to": 2, "relation": "references" }),
    );
    ok(
        &e,
        "link.add",
        json!({ "from": 1, "to": 2, "relation": "contradicts" }),
    );
    assert_eq!(ok(&e, "link.list", json!({ "ref": 1 }))["total"], json!(2));
}

/// Cycles are permitted, unlike dependency edges: "A references B" and "B
/// references A" are both true statements about knowledge, and nothing
/// schedules work off a link.
#[test]
fn a_cycle_is_permitted() {
    let e = engine();
    fixture(&e);
    ok(
        &e,
        "link.add",
        json!({ "from": 1, "to": 2, "relation": "references" }),
    );
    let back = ok(
        &e,
        "link.add",
        json!({ "from": 2, "to": 1, "relation": "references" }),
    );
    assert_eq!(back["created"], json!(true));
    assert_eq!(ok(&e, "link.list", json!({ "ref": 1 }))["total"], json!(2));
}

// ---- metadata ---------------------------------------------------------------

/// `metadata` is a JSON object or nothing. A string is a caller who meant to
/// send one and did not, and storing it would make the column's type depend on
/// who wrote the row.
#[test]
fn metadata_must_be_an_object_and_round_trips() {
    let e = engine();
    fixture(&e);
    let err = call(
        &e,
        "link.add",
        json!({ "from": 1, "to": 2, "relation": "references", "metadata": "why" }),
    )
    .expect_err("a non-object metadata must be refused");
    assert_eq!(err.code, ErrorCode::BadRequest);

    let added = ok(
        &e,
        "link.add",
        json!({
            "from": 1,
            "to": 2,
            "relation": "references",
            "metadata": { "why": "the design note" },
        }),
    );
    assert_eq!(added["metadata"], json!({ "why": "the design note" }));
    let listed = ok(&e, "link.list", json!({ "ref": 1 }));
    assert_eq!(
        listed["links"][0]["metadata"],
        json!({ "why": "the design note" })
    );

    let bare = ok(
        &e,
        "link.add",
        json!({ "from": 1, "to": 2, "relation": "supersedes" }),
    );
    assert_eq!(
        bare["metadata"],
        Value::Null,
        "no metadata is null, not {{}}"
    );
}

// ---- expected_rev -----------------------------------------------------------

/// The optimistic-concurrency guard, on the two endpoint kinds that carry a
/// `rev`: a stale one is a `conflict` naming both revs, never a silent write.
#[test]
fn a_stale_expected_rev_is_a_conflict_on_a_task_and_on_a_doc() {
    let e = engine();
    let (_, _, doc) = fixture(&e);
    let rev = |r: Value| -> i64 {
        ok(&e, "task.get", json!({ "ref": r }))["_rev"]
            .as_i64()
            .expect("rev")
    };
    let current = rev(json!(1));

    let err = call(
        &e,
        "link.add",
        json!({ "from": 1, "to": 2, "relation": "references", "expected_rev": current + 7 }),
    )
    .expect_err("a stale rev must refuse");
    assert_eq!(err.code, ErrorCode::Conflict);
    assert!(
        err.message.contains(&(current + 7).to_string())
            && err.message.contains(&current.to_string()),
        "the conflict must name both revs: {}",
        err.message
    );
    assert_eq!(
        ok(&e, "link.list", json!({ "ref": 1 }))["total"],
        json!(0),
        "nothing may be written behind a refused guard"
    );

    ok(
        &e,
        "link.add",
        json!({ "from": 1, "to": 2, "relation": "references", "expected_rev": current }),
    );

    let doc_rev = ok(&e, "memory.get", json!({ "id": doc.clone() }))["_rev"]
        .as_i64()
        .expect("doc rev");
    let stale_doc = call(
        &e,
        "link.add",
        json!({ "from": doc.clone(), "to": 2, "relation": "references", "expected_rev": doc_rev + 1 }),
    )
    .expect_err("a stale doc rev must refuse");
    assert_eq!(stale_doc.code, ErrorCode::Conflict);
    ok(
        &e,
        "link.add",
        json!({ "from": doc, "to": 2, "relation": "references", "expected_rev": doc_rev }),
    );
}

/// An annotation and a project carry no `rev` at all, so the guard has nothing
/// to compare and is ignored rather than refused — refusing would make
/// `expected_rev` unusable by a client that sends it uniformly.
#[test]
fn expected_rev_is_ignored_for_an_annotation_or_project_endpoint() {
    let e = engine();
    fixture(&e);
    let annotation = ok(&e, "annotation.add", json!({ "ref": 1, "body": "note" }))["annotation"]
        ["id"]
        .as_str()
        .expect("annotation id")
        .to_string();
    ok(&e, "project.create", json!({ "name": "work" }));

    for from in [
        format!("annotation:{annotation}"),
        "project:work".to_string(),
    ] {
        let added = ok(
            &e,
            "link.add",
            json!({ "from": from, "to": 2, "relation": "references", "expected_rev": 99 }),
        );
        assert_eq!(added["created"], json!(true));
    }
}
