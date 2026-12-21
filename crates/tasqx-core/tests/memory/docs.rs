//! One doc at a time: `memory.add`, `memory.get`, `memory.update` and
//! `memory.remove`, what each refuses and what it leaves in the event log.

use crate::common::{call, engine};
use serde_json::{json, Value};
use tasqx_core::{Engine, ErrorCode};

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
