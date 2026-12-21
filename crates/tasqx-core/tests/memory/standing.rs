//! Standing docs (#101, D156): the flag survives every way a doc is written again,
//! and a long title or too many of them brings a warning.

use crate::common::{call, engine};
use serde_json::{json, Value};
use tasqx_core::{Engine, ErrorCode};

/// The `id` of every doc a `memory.list` page carries, in order.
fn listed_ids(out: &Value) -> Vec<String> {
    out["docs"]
        .as_array()
        .expect("a list page carries a docs array")
        .iter()
        .map(|d| d["id"].as_str().expect("every row has an id").to_string())
        .collect()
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
