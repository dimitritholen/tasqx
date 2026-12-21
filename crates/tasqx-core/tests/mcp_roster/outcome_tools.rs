//! Tools that do in one call what took several: start with a claim, add with a
//! note, complete with its checks and delivery note, modify with `clear`.

use crate::common::{engine, is_error, mcp_call as call, ok};
use crate::{common, json_of, listed};
use serde_json::json;
use tasqx_core::{McpServer, Scope};

#[test]
fn start_task_with_claim_claims_and_starts_in_one_call() {
    let e = engine();
    let id = common::add(&e, "pick me");
    let server = McpServer::new(&e, Scope::Write);
    let got = call(
        &server,
        1,
        "tasqx_start_task",
        json!({ "ref": id, "claim": true }),
    );
    assert!(!is_error(&got), "{got}");
    let task = ok(&e, "task.get", json!({ "ref": id }));
    assert_eq!(task["status"], "active");
    assert!(task["claimed_by"].is_string(), "{task}");
    let ops: Vec<String> = e
        .conn()
        .prepare("SELECT op FROM events ORDER BY rowid")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    let at = |op: &str| {
        ops.iter()
            .position(|o| o == op)
            .unwrap_or_else(|| panic!("no {op}: {ops:?}"))
    };
    assert!(at("claim") < at("start"), "{ops:?}");
}

#[test]
fn add_task_with_an_annotation_writes_both_in_one_transaction() {
    let e = engine();
    let server = McpServer::new(&e, Scope::Write);
    let got = call(
        &server,
        1,
        "tasqx_add_task",
        json!({ "title": "with context", "annotation": "why: src/x.rs", "checks": ["it works"] }),
    );
    assert!(!is_error(&got), "{got}");
    let out = json_of(&got);
    assert_eq!(out["annotation"]["body"], "why: src/x.rs");
    let task = ok(&e, "task.get", json!({ "ref": out["short_id"] }));
    assert_eq!(task["annotations"][0]["body"], "why: src/x.rs");
    // A refused add writes no annotation either.
    let before = common::count(&e, "SELECT COUNT(*) FROM annotations");
    let got = call(
        &server,
        2,
        "tasqx_add_task",
        json!({ "title": "bad", "project": "no-such-project", "annotation": "orphan" }),
    );
    assert!(is_error(&got));
    assert_eq!(
        common::count(&e, "SELECT COUNT(*) FROM annotations"),
        before
    );
}

#[test]
fn add_task_takes_the_rare_fields_in_set() {
    let e = engine();
    let server = McpServer::new(&e, Scope::Write);
    let got = call(
        &server,
        1,
        "tasqx_add_task",
        json!({ "title": "later", "set": { "estimate": "2h", "status": "triage" } }),
    );
    assert!(!is_error(&got), "{got}");
    let task = ok(&e, "task.get", json!({ "ref": json_of(&got)["short_id"] }));
    assert_eq!(task["estimate"], "PT2H");
    assert_eq!(task["status"], "triage");
}

#[test]
fn complete_task_takes_positions_and_an_annotation_that_becomes_the_delivery_note() {
    let e = engine();
    let id = common::add_with(&e, "finish me", json!({ "checks": ["a", "b"] }));
    let server = McpServer::new(&e, Scope::Write);
    let got = call(
        &server,
        1,
        "tasqx_complete_task",
        json!({
            "ref": id, "checks_passed": ["1", "2"], "evidence": "cargo test",
            "annotation": "delivered: src/y.rs", "tokens": { "total_tokens": 1200, "model": "m", "tool": "t" },
            "include_retro": false
        }),
    );
    assert!(!is_error(&got), "{got}");
    let task = ok(&e, "task.get", json!({ "ref": id }));
    assert_eq!(task["status"], "done");
    assert!(task["checks"]
        .as_array()
        .unwrap()
        .iter()
        .all(|c| c["state"] == "passed"));
    assert_eq!(
        task["delivered_annotation"]["body"], "delivered: src/y.rs",
        "{task}"
    );
    // A position is the 1-based index in the returned `checks` array, not
    // the stored `position` + 1: after the first check is removed the
    // second is "1", though it still stores position 1.
    let gapped = common::add_with(&e, "gapped", json!({ "checks": ["a", "b", "c"] }));
    let first = ok(&e, "task.get", json!({ "ref": gapped }))["checks"][0]["id"].clone();
    ok(
        &e,
        "check.remove",
        json!({ "ref": gapped, "check_id": first }),
    );
    let got = call(
        &server,
        3,
        "tasqx_complete_task",
        json!({ "ref": gapped, "checks_passed": ["1", "2"], "include_retro": false }),
    );
    assert!(!is_error(&got), "{got}");
    let checks = ok(&e, "task.get", json!({ "ref": gapped }))["checks"].clone();
    let states: Vec<(&str, &str)> = checks
        .as_array()
        .unwrap()
        .iter()
        .map(|c| (c["body"].as_str().unwrap(), c["state"].as_str().unwrap()))
        .collect();
    assert_eq!(states, [("b", "passed"), ("c", "passed")], "{checks}");
    // A refused completion keeps no annotation.
    let other = common::add_with(&e, "held", json!({ "checks": ["a"] }));
    let before = common::count(&e, "SELECT COUNT(*) FROM annotations");
    let got = call(
        &server,
        2,
        "tasqx_complete_task",
        json!({ "ref": other, "checks_passed": ["7"], "annotation": "never" }),
    );
    assert!(is_error(&got));
    assert_eq!(
        common::count(&e, "SELECT COUNT(*) FROM annotations"),
        before
    );
}

/// `claim: true` claims inside the start's own transaction: a start the
/// engine refuses (here a triage task) leaves no lease and no rev bump.
#[test]
fn a_refused_start_with_claim_leaves_no_claim_behind() {
    let e = engine();
    let id = common::add_with(&e, "a proposal", json!({ "status": "triage" }));
    let before = ok(&e, "task.get", json!({ "ref": id }));
    let server = McpServer::new(&e, Scope::Write);
    let got = call(
        &server,
        1,
        "tasqx_start_task",
        json!({ "ref": id, "claim": true }),
    );
    assert!(is_error(&got), "{got}");
    let after = ok(&e, "task.get", json!({ "ref": id }));
    assert!(after["claimed_by"].is_null(), "{after}");
    assert_eq!(after["_rev"], before["_rev"]);
    assert_eq!(
        common::count(&e, "SELECT COUNT(*) FROM events WHERE op = 'claim'"),
        0
    );
    // The API takes the same flag, for a client that is not MCP.
    let err = common::call(&e, "task.start", json!({ "ref": id, "claim": true }));
    assert!(err.is_err());
    assert!(ok(&e, "task.get", json!({ "ref": id }))["claimed_by"].is_null());
}

/// The note a completion writes is the one it pins, whatever ids sort after
/// it: a backdated clock gives the new note an id older than existing ones.
#[test]
fn the_completion_s_own_note_is_its_delivery_note_even_when_older_ids_sort_after() {
    let e = engine();
    let id = common::add(&e, "backdated");
    ok(
        &e,
        "annotation.add",
        json!({ "ref": id, "body": "an earlier note" }),
    );
    e.conn()
        .execute(
            "UPDATE annotations SET id = 'ffffffff-ffff-7fff-bfff-ffffffffffff'",
            [],
        )
        .unwrap();
    ok(
        &e,
        "task.done",
        json!({ "ref": id, "annotation": "delivered: the real note" }),
    );
    let task = ok(&e, "task.get", json!({ "ref": id }));
    assert_eq!(
        task["delivered_annotation"]["body"], "delivered: the real note",
        "{task}"
    );
}

/// D292: the schema does not allow `null` in a typed `set` field, so
/// `clear` names the fields to clear; `tracked`, which `task.modify` takes,
/// is listed with the rest.
#[test]
fn modify_task_clears_fields_named_in_clear_and_lists_tracked() {
    let e = engine();
    let id = common::add(&e, "dated");
    ok(
        &e,
        "task.modify",
        json!({ "ref": id, "set": { "due": "2027-01-01T00:00:00Z", "priority": "H" } }),
    );
    let server = McpServer::new(&e, Scope::Write);
    let tool = listed(&server)
        .into_iter()
        .find(|t| t["name"] == "tasqx_modify_task")
        .unwrap();
    let props = &tool["inputSchema"]["properties"];
    assert_eq!(props["clear"]["type"], "array", "{props}");
    assert_eq!(props["clear"]["items"]["type"], "string", "{props}");
    assert!(props["set"]["properties"]["tracked"].is_object(), "{props}");
    assert!(
        !props["set"]["description"]
            .as_str()
            .unwrap()
            .contains("null"),
        "{props}"
    );

    let got = call(
        &server,
        1,
        "tasqx_modify_task",
        json!({ "ref": id, "set": { "priority": "L" }, "clear": ["due"] }),
    );
    assert!(!is_error(&got), "{got}");
    let task = ok(&e, "task.get", json!({ "ref": id }));
    assert!(task["due"].is_null(), "{task}");
    assert_eq!(task["priority"], "L", "{task}");

    let both = call(
        &server,
        2,
        "tasqx_modify_task",
        json!({ "ref": id, "set": { "priority": "M" }, "clear": ["priority"] }),
    );
    assert!(is_error(&both), "{both}");
    let only = call(
        &server,
        3,
        "tasqx_modify_task",
        json!({ "ref": id, "clear": ["priority"] }),
    );
    assert!(!is_error(&only), "{only}");
    assert!(ok(&e, "task.get", json!({ "ref": id }))["priority"].is_null());
}
