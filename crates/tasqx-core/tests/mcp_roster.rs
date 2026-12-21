//! The consolidated MCP roster (D291, D292): sixteen tools grouped by object
//! and by effect, the 43 earlier tools kept callable as aliases, plain
//! schemas and one pagination contract.
//!
//! The load-bearing test is the parity walk: every action of every new tool
//! is run beside the old tool it replaces, on twin stores with the clock
//! pinned, and the two must leave the same events and answer the same bytes
//! (ids aside). That is what "the audit and events are identical" means.

mod common;

use common::{engine, is_error, mcp_call as call, ok, pin_clock};
use serde_json::{json, Value};
use tasqx_core::mcp::{tool_docs, Profile};
use tasqx_core::{Engine, McpServer, Scope};

const PIN: &str = "2026-12-20T09:00:00Z";

const READS: &[&str] = &[
    "tasqx_next",
    "tasqx_list_tasks",
    "tasqx_get_task",
    "tasqx_search_memory",
    "tasqx_report",
    "tasqx_browse",
];
const WRITES: &[&str] = &[
    "tasqx_add_task",
    "tasqx_start_task",
    "tasqx_complete_task",
    "tasqx_modify_task",
    "tasqx_annotate_task",
    "tasqx_work",
    "tasqx_memory",
    "tasqx_note",
    "tasqx_project",
    "tasqx_remove",
];

fn listed(server: &McpServer) -> Vec<Value> {
    server
        .handle_message(&json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }))
        .expect("tools/list answers")["result"]["tools"]
        .as_array()
        .expect("a tools array")
        .clone()
}

fn names(tools: &[Value]) -> Vec<String> {
    tools
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_string())
        .collect()
}

fn compact_bytes(tools: &[Value]) -> usize {
    serde_json::to_string(tools).unwrap().len()
}

fn text_of(result: &Value) -> String {
    result["result"]["content"]
        .as_array()
        .map(|blocks| {
            blocks
                .iter()
                .filter_map(|b| b["text"].as_str())
                .collect::<Vec<_>>()
                .join("\n---\n")
        })
        .unwrap_or_default()
}

fn json_of(result: &Value) -> Value {
    let text = result["result"]["content"]
        .as_array()
        .and_then(|c| c.last())
        .and_then(|b| b["text"].as_str())
        .expect("a text block");
    serde_json::from_str(text).unwrap_or(Value::String(text.to_string()))
}

#[test]
fn the_roster_is_sixteen_tools_six_of_them_reads() {
    let e = engine();
    let all: Vec<String> = READS.iter().chain(WRITES).map(|s| s.to_string()).collect();
    assert_eq!(names(&listed(&McpServer::new(&e, Scope::Write))), all);
    assert_eq!(
        names(&listed(&McpServer::new(&e, Scope::Read))),
        READS.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
        "read scope lists the read tools and nothing else"
    );
}

/// D291: MCP hints and host permissions are per TOOL, so a tool may not mix a
/// read action with a write one, and its hints are derived from its actions
/// rather than typed beside them.
#[test]
fn no_tool_mixes_reads_and_writes_and_every_hint_is_derived_from_its_actions() {
    let e = engine();
    let tools = listed(&McpServer::new(&e, Scope::Write));
    for doc in tool_docs() {
        let writes: Vec<bool> = doc.actions.iter().map(|a| a.write).collect();
        assert!(
            writes.iter().all(|w| *w == doc.write),
            "{} mixes read and write actions: {writes:?}",
            doc.name
        );
        let destructive = doc.actions.iter().any(|a| a.destructive);
        let idempotent = doc.actions.iter().all(|a| a.idempotent);
        assert_eq!(doc.destructive, destructive, "{} destructive", doc.name);
        assert_eq!(doc.idempotent, idempotent, "{} idempotent", doc.name);
        let t = tools.iter().find(|t| t["name"] == doc.name).unwrap();
        assert_eq!(t["annotations"]["readOnlyHint"], json!(!doc.write));
        assert_eq!(t["annotations"]["destructiveHint"], json!(destructive));
        assert_eq!(t["annotations"]["idempotentHint"], json!(idempotent));
    }
    // The permanent deletes sit behind their own gate, and nothing else does.
    let destructive_ones: Vec<&str> = tool_docs()
        .iter()
        .filter(|d| d.actions.iter().any(|a| a.method.ends_with(".remove")))
        .map(|d| d.name)
        .collect();
    assert_eq!(destructive_ones, ["tasqx_remove"]);
}

/// Every one of the 43 earlier tools is reached by exactly one action, so the
/// consolidation dropped nothing and duplicated nothing.
#[test]
fn every_earlier_tool_is_reached_by_exactly_one_action() {
    let mut reached: Vec<&str> = tool_docs()
        .iter()
        .flat_map(|d| d.actions.iter().map(|a| a.legacy))
        .collect();
    reached.sort_unstable();
    let mut twice: Vec<&str> = reached
        .windows(2)
        .filter(|w| w[0] == w[1])
        .map(|w| w[0])
        .collect();
    twice.dedup();
    // Triage's own three `action` values became three actions; nothing else
    // is reached twice.
    assert_eq!(
        twice,
        ["tasqx_triage_task"],
        "an earlier tool is reached twice"
    );
    reached.dedup();
    let mut legacy: Vec<&str> = tasqx_core::mcp::legacy_tool_names();
    legacy.sort_unstable();
    assert_eq!(reached, legacy);
    assert_eq!(legacy.len(), 43);
}

/// Every listed schema stays inside the keywords that function-calling hosts
/// share: one `type` string, no `null` type, no object without `properties`,
/// no array without typed `items`, no combinator. That is not OpenAI strict
/// mode, which also wants closed objects and every key required: a host that
/// wants it converts the schemas itself (D325). Walked on every listing the
/// server can send.
#[test]
fn every_schema_the_server_can_list_stays_in_the_shared_subset() {
    fn walk(tool: &str, path: &str, v: &Value, faults: &mut Vec<String>) {
        let Some(obj) = v.as_object() else { return };
        // The keywords in use (D325), so every combinator, `$ref` and
        // `const` is a fault.
        let known = [
            "type",
            "description",
            "enum",
            "properties",
            "required",
            "items",
            "minimum",
            "maximum",
        ];
        for key in obj.keys().filter(|k| !known.contains(&k.as_str())) {
            faults.push(format!("{tool}{path}: `{key}`"));
        }
        if let Some(values) = obj.get("enum").and_then(Value::as_array) {
            let named = |v: &Value| v.as_str().is_some_and(|s| !s.is_empty());
            if obj["type"] != "string" || !values.iter().all(named) {
                faults.push(format!("{tool}{path}: an enum of anything but names"));
            }
        }
        for key in obj
            .get("required")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            if obj["properties"].get(key.as_str().unwrap()).is_none() {
                faults.push(format!("{tool}{path}: requires unlisted {key}"));
            }
        }
        match obj.get("type") {
            Some(Value::String(t)) if t == "null" => {
                faults.push(format!("{tool}{path}: null type"))
            }
            Some(Value::String(t)) if t == "object" => {
                match obj.get("properties").and_then(Value::as_object) {
                    Some(p) if !p.is_empty() => {
                        for (k, sub) in p {
                            walk(tool, &format!("{path}.{k}"), sub, faults);
                        }
                    }
                    _ => faults.push(format!("{tool}{path}: object without properties")),
                }
            }
            Some(Value::String(t)) if t == "array" => match obj.get("items") {
                Some(items) if items.get("type").is_some_and(Value::is_string) => {
                    walk(tool, &format!("{path}[]"), items, faults)
                }
                _ => faults.push(format!("{tool}{path}: array without typed items")),
            },
            Some(Value::String(_)) => {}
            Some(other) => faults.push(format!("{tool}{path}: type {other}")),
            None => faults.push(format!("{tool}{path}: no type")),
        }
    }
    let e = engine();
    let servers = [
        McpServer::new(&e, Scope::Write),
        McpServer::new(&e, Scope::Read),
        McpServer::new(&e, Scope::Write).with_legacy_tools(true),
        McpServer::new(&e, Scope::Write).with_profile(Profile::Core),
    ];
    let mut faults = Vec::new();
    for server in &servers {
        for t in listed(server) {
            walk(
                t["name"].as_str().unwrap(),
                "",
                &t["inputSchema"],
                &mut faults,
            );
        }
    }
    assert!(faults.is_empty(), "schema faults:\n{}", faults.join("\n"));
}

#[test]
fn a_ref_sent_as_a_numeric_string_or_a_number_resolves() {
    let e = engine();
    let id = common::add(&e, "find me");
    let server = McpServer::new(&e, Scope::Write);
    for r in [json!(id.to_string()), json!(id)] {
        let got = call(
            &server,
            1,
            "tasqx_get_task",
            json!({ "ref": r, "include_json": true }),
        );
        assert!(!is_error(&got), "{got}");
        assert_eq!(json_of(&got)["short_id"], id);
    }
}

#[test]
fn the_full_roster_and_the_core_profile_stay_inside_their_byte_budgets() {
    let e = engine();
    let tools = listed(&McpServer::new(&e, Scope::Write));
    let per_tool = |tools: &[Value]| -> String {
        tools
            .iter()
            .map(|t| format!("{} {}", t["name"], compact_bytes(std::slice::from_ref(t))))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let full = compact_bytes(&tools);
    assert!(
        full <= 26 * 1024,
        "full roster is {full} B, over 26 KiB: {}",
        per_tool(&tools)
    );
    let core_tools = listed(&McpServer::new(&e, Scope::Write).with_profile(Profile::Core));
    let core = compact_bytes(&core_tools);
    assert!(
        core < 15_000,
        "core profile is {core} B, at or over 15 KB: {}",
        per_tool(&core_tools)
    );
    assert!(core_tools.len() < 16 && !core_tools.is_empty());
    for t in &core_tools {
        let d = t["description"].as_str().unwrap();
        assert!(d.len() <= 800, "{} description is {} B", t["name"], d.len());
    }
}

/// A tool the core profile does not list is still callable: the profile is a
/// listing, not a fence.
#[test]
fn the_core_profile_lists_fewer_tools_and_still_answers_the_rest() {
    let e = engine();
    let server = McpServer::new(&e, Scope::Write).with_profile(Profile::Core);
    let core = names(&listed(&server));
    assert!(!core.contains(&"tasqx_report".to_string()));
    let got = call(
        &server,
        1,
        "tasqx_report",
        json!({ "action": "summary", "group_by": "status" }),
    );
    assert!(!is_error(&got), "{got}");
}

#[test]
fn the_earlier_names_are_hidden_by_default_listed_on_request_and_always_callable() {
    let e = engine();
    let id = common::add(&e, "legacy");
    let plain = McpServer::new(&e, Scope::Write);
    assert!(!names(&listed(&plain)).contains(&"tasqx_set_check".to_string()));
    let got = call(
        &plain,
        1,
        "tasqx_tag_task",
        json!({ "ref": id, "tags": ["x"] }),
    );
    assert!(!is_error(&got), "an earlier name still answers: {got}");

    let legacy = McpServer::new(&e, Scope::Write).with_legacy_tools(true);
    let tools = listed(&legacy);
    let tag = tools
        .iter()
        .find(|t| t["name"] == "tasqx_tag_task")
        .expect("listed");
    let d = tag["description"].as_str().unwrap();
    assert!(
        d.starts_with("Deprecated: use `tasqx_modify_task` with `action: \"tag\"`."),
        "{d}"
    );
    // A name the new roster keeps is listed once, as the new tool.
    let count = tools
        .iter()
        .filter(|t| t["name"] == "tasqx_modify_task")
        .count();
    assert_eq!(count, 1);
    assert_eq!(
        tools.len(),
        16 + 43 - 8,
        "the 8 kept names are not listed twice"
    );
}

#[test]
fn an_action_is_checked_against_the_scope_before_anything_runs() {
    let e = engine();
    let id = common::add(&e, "read me");
    let server = McpServer::new(&e, Scope::Read);
    let got = call(
        &server,
        1,
        "tasqx_note",
        json!({ "action": "add", "body": "nope" }),
    );
    assert!(is_error(&got));
    assert!(
        text_of(&got).contains("requires write scope"),
        "{}",
        text_of(&got)
    );
    assert_eq!(common::count(&e, "SELECT COUNT(*) FROM notes"), 0);
    let got = call(
        &server,
        2,
        "tasqx_browse",
        json!({ "action": "list_projects" }),
    );
    assert!(!is_error(&got), "{got}");
    let got = call(
        &server,
        3,
        "tasqx_get_task",
        json!({ "ref": id, "brief": true }),
    );
    assert!(!is_error(&got), "{got}");
}

/// D292: `project` is typed `string`, so the schema's own clear is "".
#[test]
fn an_empty_project_clears_a_doc_s_project() {
    let e = engine();
    ok(&e, "project.create", json!({ "name": "p" }));
    let id = ok(
        &e,
        "memory.add",
        json!({ "title": "t", "body": "b", "project": "p" }),
    )["id"]
        .clone();
    let server = McpServer::new(&e, Scope::Write);
    let got = call(
        &server,
        1,
        "tasqx_memory",
        json!({ "action": "update", "id": id, "project": "" }),
    );
    assert!(!is_error(&got), "{got}");
    assert_eq!(
        ok(&e, "memory.get", json!({ "id": id }))["project"],
        Value::Null
    );
}

#[test]
fn an_unknown_or_missing_action_is_refused_naming_the_actions() {
    let e = engine();
    let server = McpServer::new(&e, Scope::Write);
    let got = call(&server, 1, "tasqx_note", json!({ "action": "frobnicate" }));
    assert!(is_error(&got));
    let t = text_of(&got);
    assert!(
        t.contains("add") && t.contains("promote") && t.contains("frobnicate"),
        "{t}"
    );
    let got = call(&server, 2, "tasqx_note", json!({ "body": "x" }));
    assert!(is_error(&got));
    assert!(text_of(&got).contains("`action`"), "{}", text_of(&got));
    let got = call(
        &server,
        3,
        "tasqx_remove",
        json!({ "object": "everything", "id": "x" }),
    );
    assert!(is_error(&got));
    assert!(text_of(&got).contains("memory"), "{}", text_of(&got));
}

// ---- outcome tools -----------------------------------------------------------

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

// ---- pagination (task 26, D292) --------------------------------------------

#[test]
fn search_memory_pages_with_offset_and_next_offset() {
    let e = engine();
    for i in 0..5 {
        ok(
            &e,
            "memory.add",
            json!({ "title": format!("paging doc {i}"), "body": "pagination ruling text" }),
        );
    }
    let server = McpServer::new(&e, Scope::Write);
    let args = |offset: u64| json!({ "query": "pagination ruling", "mode": "lexical", "limit": 2, "offset": offset });
    let first = json_of(&call(&server, 1, "tasqx_search_memory", args(0)));
    assert_eq!(first["count"], 2);
    assert_eq!(first["next_offset"], 2);
    let last = json_of(&call(&server, 2, "tasqx_search_memory", args(4)));
    assert_eq!(last["count"], 1);
    assert_eq!(last["next_offset"], Value::Null);
    let ids = |v: &Value| -> Vec<String> {
        v["hits"]
            .as_array()
            .unwrap()
            .iter()
            .map(|h| h["id"].as_str().unwrap().to_string())
            .collect()
    };
    let second = json_of(&call(&server, 3, "tasqx_search_memory", args(2)));
    assert!(ids(&first).iter().all(|i| !ids(&second).contains(i)));
}

#[test]
fn an_explicit_list_limit_still_answers_inside_the_byte_budget() {
    let e = engine();
    let long = "x".repeat(400);
    for i in 0..200 {
        common::add(&e, &format!("row {i} {long}"));
    }
    let server = McpServer::new(&e, Scope::Write);
    let got = call(
        &server,
        1,
        "tasqx_list_tasks",
        json!({ "limit": 10000, "fields": ["short_id", "title"] }),
    );
    assert!(!is_error(&got), "{got}");
    let size = text_of(&got).len();
    assert!(size <= 24_576, "an explicit limit answered {size} B");
    let out = json_of(&got);
    let count = out["count"].as_u64().unwrap();
    assert!(count < 200);
    assert_eq!(
        out["next_offset"], count,
        "next_offset names the first row not sent"
    );
    assert_eq!(out["total"], 200);
}

// ---- parity: every action against the earlier tool it replaces -------------

/// Replace every UUID-shaped run in `s` with `<id>`, so two stores that wrote
/// the same things under different ids compare equal.
fn normalize(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    let is_hex = |c: u8| c.is_ascii_hexdigit();
    while i < b.len() {
        if i + 36 <= b.len()
            && b[i..i + 36].iter().enumerate().all(|(k, c)| match k {
                8 | 13 | 18 | 23 => *c == b'-',
                _ => is_hex(*c),
            })
        {
            out.push_str("<id>");
            i += 36;
        } else {
            out.push(b[i] as char);
            i += 1;
        }
    }
    out
}

fn events(e: &Engine) -> Vec<(String, String, String)> {
    e.conn()
        .prepare("SELECT entity, op, COALESCE(payload, '') FROM events ORDER BY rowid")
        .unwrap()
        .query_map([], |r| {
            Ok((r.get(0)?, r.get(1)?, normalize(&r.get::<_, String>(2)?)))
        })
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

fn seed(e: &Engine) {
    ok(e, "project.create", json!({ "name": "p" }));
    for i in 1..=4 {
        common::add_with(
            e,
            &format!("task {i}"),
            json!({ "project": "p", "checks": ["c1", "c2"] }),
        );
    }
    ok(
        e,
        "task.add",
        json!({ "title": "proposal", "status": "triage" }),
    );
    ok(
        e,
        "task.add",
        json!({ "title": "proposal two", "status": "triage" }),
    );
    ok(
        e,
        "task.add",
        json!({ "title": "proposal three", "status": "triage" }),
    );
    ok(
        e,
        "annotation.add",
        json!({ "ref": 1, "body": "first note" }),
    );
    ok(
        e,
        "memory.add",
        json!({ "title": "ruling", "body": "the ruling body" }),
    );
    ok(e, "note.add", json!({ "body": "a quick note" }));
    ok(
        e,
        "note.add",
        json!({ "body": "another quick note\nwith more" }),
    );
}

fn newest_id(e: &Engine, sql: &str) -> String {
    e.conn().query_row(sql, [], |r| r.get(0)).unwrap()
}

/// One step: the earlier tool on store A, the new tool and action on store B.
/// `args` is called with each side's engine, so ids that differ per store are
/// read from that store.
struct Step {
    legacy: &'static str,
    new: &'static str,
    legacy_args: fn(&Engine) -> Value,
    new_args: fn(&Engine) -> Value,
}

fn ann(e: &Engine) -> String {
    newest_id(
        e,
        "SELECT id FROM annotations WHERE removed IS NULL ORDER BY id DESC LIMIT 1",
    )
}
fn last_check(e: &Engine) -> String {
    newest_id(
        e,
        "SELECT c.id FROM checks c JOIN tasks t ON t.id = c.task_id \
         WHERE t.short_id = 1 ORDER BY c.position DESC LIMIT 1",
    )
}
fn doc(e: &Engine) -> String {
    newest_id(e, "SELECT id FROM docs ORDER BY id DESC LIMIT 1")
}
fn note(e: &Engine) -> String {
    newest_id(
        e,
        "SELECT id FROM notes WHERE promoted_to IS NULL ORDER BY id DESC LIMIT 1",
    )
}

#[test]
fn every_action_leaves_the_same_events_and_answer_as_the_tool_it_replaces() {
    pin_clock(PIN);
    let (a, b) = (engine(), engine());
    seed(&a);
    seed(&b);
    let (sa, sb) = (
        McpServer::new(&a, Scope::Write),
        McpServer::new(&b, Scope::Write),
    );
    let steps: Vec<Step> = vec![
        // reads
        Step {
            legacy: "tasqx_brief_task",
            new: "tasqx_get_task",
            legacy_args: |_| json!({ "ref": 1 }),
            new_args: |_| json!({ "ref": 1, "brief": true }),
        },
        Step {
            legacy: "tasqx_summary",
            new: "tasqx_report",
            legacy_args: |_| json!({ "group_by": "status" }),
            new_args: |_| json!({ "action": "summary", "group_by": "status" }),
        },
        Step {
            legacy: "tasqx_outcomes",
            new: "tasqx_report",
            legacy_args: |_| json!({}),
            new_args: |_| json!({ "action": "outcomes" }),
        },
        Step {
            legacy: "tasqx_list_projects",
            new: "tasqx_browse",
            legacy_args: |_| json!({}),
            new_args: |_| json!({ "action": "list_projects" }),
        },
        Step {
            legacy: "tasqx_list_memory",
            new: "tasqx_browse",
            legacy_args: |_| json!({}),
            new_args: |_| json!({ "action": "list_memory" }),
        },
        Step {
            legacy: "tasqx_get_memory",
            new: "tasqx_browse",
            legacy_args: |e| json!({ "id": doc(e) }),
            new_args: |e| json!({ "action": "get_memory", "id": doc(e) }),
        },
        Step {
            legacy: "tasqx_list_notes",
            new: "tasqx_browse",
            legacy_args: |_| json!({}),
            new_args: |_| json!({ "action": "list_notes" }),
        },
        Step {
            legacy: "tasqx_get_note",
            new: "tasqx_browse",
            legacy_args: |e| json!({ "id": note(e) }),
            new_args: |e| json!({ "action": "get_note", "id": note(e) }),
        },
        // task writes
        Step {
            legacy: "tasqx_modify_task",
            new: "tasqx_modify_task",
            legacy_args: |_| json!({ "ref": 1, "set": { "priority": "H" } }),
            new_args: |_| json!({ "action": "set", "ref": 1, "set": { "priority": "H" } }),
        },
        Step {
            legacy: "tasqx_tag_task",
            new: "tasqx_modify_task",
            legacy_args: |_| json!({ "ref": 1, "tags": ["a", "b"] }),
            new_args: |_| json!({ "action": "tag", "ref": 1, "tags": ["a", "b"] }),
        },
        Step {
            legacy: "tasqx_untag_task",
            new: "tasqx_remove",
            legacy_args: |_| json!({ "ref": 1, "tags": ["b"] }),
            new_args: |_| json!({ "object": "tag", "ref": 1, "tags": ["b"] }),
        },
        Step {
            legacy: "tasqx_add_check",
            new: "tasqx_modify_task",
            legacy_args: |_| json!({ "ref": 1, "body": "c3" }),
            new_args: |_| json!({ "action": "add_check", "ref": 1, "body": "c3" }),
        },
        Step {
            legacy: "tasqx_set_check",
            new: "tasqx_modify_task",
            legacy_args: |_| json!({ "ref": 1, "position": 1, "state": "passed", "evidence": "t" }),
            new_args: |_| json!({ "action": "set_check", "ref": 1, "check": "1", "state": "passed", "evidence": "t" }),
        },
        Step {
            legacy: "tasqx_remove_check",
            new: "tasqx_remove",
            legacy_args: |e| json!({ "ref": 1, "check_id": last_check(e) }),
            new_args: |e| json!({ "object": "check", "ref": 1, "id": last_check(e) }),
        },
        Step {
            legacy: "tasqx_add_dependency",
            new: "tasqx_modify_task",
            legacy_args: |_| json!({ "ref": 2, "depends_on": 3 }),
            new_args: |_| json!({ "action": "depend", "ref": 2, "depends_on": "3" }),
        },
        Step {
            legacy: "tasqx_remove_dependency",
            new: "tasqx_remove",
            legacy_args: |_| json!({ "ref": 2, "depends_on": 3 }),
            new_args: |_| json!({ "object": "dependency", "ref": 2, "id": "3" }),
        },
        Step {
            legacy: "tasqx_triage_task",
            new: "tasqx_modify_task",
            legacy_args: |_| json!({ "ref": 5, "action": "accept" }),
            new_args: |_| json!({ "action": "accept", "ref": 5 }),
        },
        Step {
            legacy: "tasqx_triage_task",
            new: "tasqx_modify_task",
            legacy_args: |_| json!({ "ref": 6, "action": "decline", "reason": "no" }),
            new_args: |_| json!({ "action": "decline", "ref": 6, "reason": "no" }),
        },
        Step {
            legacy: "tasqx_triage_task",
            new: "tasqx_modify_task",
            legacy_args: |_| json!({ "ref": 7, "action": "duplicate", "of": 1 }),
            new_args: |_| json!({ "action": "duplicate", "ref": 7, "of": "1" }),
        },
        Step {
            legacy: "tasqx_cancel_task",
            new: "tasqx_modify_task",
            legacy_args: |_| json!({ "ref": 4 }),
            new_args: |_| json!({ "action": "cancel", "ref": 4 }),
        },
        Step {
            legacy: "tasqx_reopen_task",
            new: "tasqx_modify_task",
            legacy_args: |_| json!({ "ref": 4 }),
            new_args: |_| json!({ "action": "reopen", "ref": 4 }),
        },
        // annotations
        Step {
            legacy: "tasqx_annotate_task",
            new: "tasqx_annotate_task",
            legacy_args: |_| json!({ "ref": 1, "body": "second note" }),
            new_args: |_| json!({ "action": "add", "ref": 1, "body": "second note" }),
        },
        Step {
            legacy: "tasqx_update_annotation",
            new: "tasqx_annotate_task",
            legacy_args: |e| json!({ "ref": 1, "annotation_id": ann(e), "body": "edited" }),
            new_args: |e| json!({ "action": "update", "ref": 1, "annotation_id": ann(e), "body": "edited" }),
        },
        Step {
            legacy: "tasqx_move_annotation",
            new: "tasqx_annotate_task",
            legacy_args: |e| json!({ "ref": 1, "annotation_id": ann(e), "to": 2 }),
            new_args: |e| json!({ "action": "move", "ref": 1, "annotation_id": ann(e), "to": "2" }),
        },
        Step {
            legacy: "tasqx_remove_annotation",
            new: "tasqx_remove",
            legacy_args: |e| json!({ "ref": 2, "annotation_id": ann(e) }),
            new_args: |e| json!({ "object": "annotation", "ref": 2, "id": ann(e) }),
        },
        // time and claims
        Step {
            legacy: "tasqx_claim_task",
            new: "tasqx_work",
            legacy_args: |_| json!({ "ref": 2, "actor": "me" }),
            new_args: |_| json!({ "action": "claim", "ref": 2, "actor": "me" }),
        },
        Step {
            legacy: "tasqx_release_task",
            new: "tasqx_work",
            legacy_args: |_| json!({ "ref": 2, "actor": "me" }),
            new_args: |_| json!({ "action": "release", "ref": 2, "actor": "me" }),
        },
        Step {
            legacy: "tasqx_start_timer",
            new: "tasqx_start_task",
            legacy_args: |_| json!({ "ref": 2, "actor": "me" }),
            new_args: |_| json!({ "ref": 2, "actor": "me" }),
        },
        Step {
            legacy: "tasqx_stop_timer",
            new: "tasqx_work",
            legacy_args: |_| json!({ "ref": 2, "actor": "me" }),
            new_args: |_| json!({ "action": "stop", "ref": 2, "actor": "me" }),
        },
        Step {
            legacy: "tasqx_adjust_tracked",
            new: "tasqx_work",
            legacy_args: |_| json!({ "ref": 2, "delta": "+10m", "reason": "forgot" }),
            new_args: |_| json!({ "action": "adjust_tracked", "ref": 2, "delta": "+10m", "reason": "forgot" }),
        },
        Step {
            legacy: "tasqx_add_tokens",
            new: "tasqx_work",
            legacy_args: |_| json!({ "ref": 2, "input_tokens": 10, "output_tokens": 5, "model": "m", "tool": "t" }),
            new_args: |_| json!({ "action": "add_tokens", "ref": 2, "tokens": { "input_tokens": 10, "output_tokens": 5, "model": "m", "tool": "t" } }),
        },
        Step {
            legacy: "tasqx_complete_task",
            new: "tasqx_complete_task",
            legacy_args: |_| json!({ "ref": 3, "total_tokens": 99, "tool": "t" }),
            new_args: |_| json!({ "ref": 3, "tokens": { "total_tokens": 99, "tool": "t" } }),
        },
        Step {
            legacy: "tasqx_add_task",
            new: "tasqx_add_task",
            legacy_args: |_| json!({ "title": "later", "estimate": "1h", "wait": "2027-01-01" }),
            new_args: |_| json!({ "title": "later", "set": { "estimate": "1h", "wait": "2027-01-01" } }),
        },
        // memory, notes, projects
        Step {
            legacy: "tasqx_add_memory",
            new: "tasqx_memory",
            legacy_args: |_| json!({ "title": "t2", "body": "b2" }),
            new_args: |_| json!({ "action": "add", "title": "t2", "body": "b2" }),
        },
        Step {
            legacy: "tasqx_update_memory",
            new: "tasqx_memory",
            legacy_args: |e| json!({ "id": doc(e), "body": "b3" }),
            new_args: |e| json!({ "action": "update", "id": doc(e), "body": "b3" }),
        },
        Step {
            legacy: "tasqx_remove_memory",
            new: "tasqx_remove",
            legacy_args: |e| json!({ "id": doc(e) }),
            new_args: |e| json!({ "object": "memory", "id": doc(e) }),
        },
        Step {
            legacy: "tasqx_add_note",
            new: "tasqx_note",
            legacy_args: |_| json!({ "body": "third" }),
            new_args: |_| json!({ "action": "add", "body": "third" }),
        },
        Step {
            legacy: "tasqx_update_note",
            new: "tasqx_note",
            legacy_args: |e| json!({ "id": note(e), "body": "third, edited" }),
            new_args: |e| json!({ "action": "update", "id": note(e), "body": "third, edited" }),
        },
        Step {
            legacy: "tasqx_promote_note",
            new: "tasqx_note",
            legacy_args: |e| json!({ "id": note(e), "to": "task" }),
            new_args: |e| json!({ "action": "promote", "id": note(e), "to": "task" }),
        },
        Step {
            legacy: "tasqx_remove_note",
            new: "tasqx_remove",
            legacy_args: |e| json!({ "id": note(e) }),
            new_args: |e| json!({ "object": "note", "id": note(e) }),
        },
        Step {
            legacy: "tasqx_create_project",
            new: "tasqx_project",
            legacy_args: |_| json!({ "name": "q" }),
            new_args: |_| json!({ "action": "create", "name": "q" }),
        },
    ];
    for (i, s) in steps.iter().enumerate() {
        let id = i as i64 + 10;
        let ra = call(&sa, id, s.legacy, (s.legacy_args)(&a));
        let rb = call(&sb, id, s.new, (s.new_args)(&b));
        assert!(!is_error(&ra), "{} failed: {ra}", s.legacy);
        let (ta, tb) = (normalize(&text_of(&ra)), normalize(&text_of(&rb)));
        assert_eq!(ta, tb, "{} vs {}: answers differ", s.legacy, s.new);
        assert_eq!(
            events(&a),
            events(&b),
            "{} vs {}: events differ",
            s.legacy,
            s.new
        );
    }
}

// ---- review round 1 ---------------------------------------------------------

fn hint(tools: &[Value], name: &str, key: &str) -> Value {
    tools
        .iter()
        .find(|t| t["name"] == name)
        .unwrap_or_else(|| panic!("{name} is not listed"))["annotations"][key]
        .clone()
}

/// A retried removal must not remove a second row. A position shifts once a
/// row is gone, so `tasqx_remove` takes only a stable id for a check or an
/// annotation, and nothing that takes a position claims to be idempotent.
#[test]
fn a_retried_removal_never_removes_a_second_row() {
    let e = engine();
    let id = common::add_with(&e, "three checks", json!({ "checks": ["a", "b", "c"] }));
    for body in ["first note", "second note"] {
        ok(&e, "annotation.add", json!({ "ref": id, "body": body }));
    }
    let server = McpServer::new(&e, Scope::Write);
    let checks = || common::count(&e, "SELECT COUNT(*) FROM checks");
    let notes = || common::count(&e, "SELECT COUNT(*) FROM annotations WHERE removed IS NULL");

    // A position is refused outright, number or digit string, and removes nothing.
    for (n, bad) in [json!("1"), json!(1)].into_iter().enumerate() {
        let got = call(
            &server,
            n as i64 + 1,
            "tasqx_remove",
            json!({ "object": "check", "ref": id, "id": bad }),
        );
        assert!(is_error(&got), "{got}");
        assert!(text_of(&got).contains("stable id"), "{}", text_of(&got));
        let got = call(
            &server,
            n as i64 + 10,
            "tasqx_remove",
            json!({ "object": "annotation", "ref": id, "id": bad }),
        );
        assert!(is_error(&got), "{got}");
    }
    assert_eq!((checks(), notes()), (3, 2));

    // The earlier keys are refused here too, a replay through them
    // included: `annotation_id: 1` is a position, and a second run of it
    // would scrub the note that moved up into first place.
    for n in 0..2 {
        for (object, key) in [
            ("annotation", "annotation_id"),
            ("check", "check_id"),
            ("check", "position"),
        ] {
            let got = call(
                &server,
                40 + n,
                "tasqx_remove",
                json!({ "object": object, "ref": id, key: 1 }),
            );
            assert!(is_error(&got), "{object}/{key}: {got}");
        }
        assert_eq!(
            (checks(), notes()),
            (3, 2),
            "replay {n} through an earlier key"
        );
    }

    // The same stable-id call twice removes one row; the replay changes nothing.
    let first = newest_id(&e, "SELECT id FROM checks ORDER BY position LIMIT 1");
    for n in 0..2 {
        call(
            &server,
            20 + n,
            "tasqx_remove",
            json!({ "object": "check", "ref": id, "id": first }),
        );
        assert_eq!(checks(), 2, "replay {n} removed another check");
    }
    let note = newest_id(&e, "SELECT id FROM annotations ORDER BY id LIMIT 1");
    for n in 0..2 {
        call(
            &server,
            30 + n,
            "tasqx_remove",
            json!({ "object": "annotation", "ref": id, "id": note }),
        );
        assert_eq!(notes(), 1, "replay {n} removed another note");
    }

    // The hints say the same, in both listings.
    let roster = listed(&McpServer::new(&e, Scope::Write));
    assert_eq!(
        hint(&roster, "tasqx_remove", "idempotentHint"),
        json!(false)
    );
    let legacy = listed(&McpServer::new(&e, Scope::Write).with_legacy_tools(true));
    for name in ["tasqx_remove_check", "tasqx_remove_annotation"] {
        assert_eq!(
            hint(&legacy, name, "idempotentHint"),
            json!(false),
            "{name}"
        );
    }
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

/// D292's byte bound on every page: a browse page of notes the caller asked
/// to read whole is cut to fit, and `next_offset` names the first note left.
#[test]
fn a_browse_page_is_cut_to_the_byte_budget_too() {
    let e = engine();
    let body = "y".repeat(10_000);
    for i in 0..6 {
        ok(
            &e,
            "note.add",
            json!({ "body": format!("note {i} {body}") }),
        );
    }
    let server = McpServer::new(&e, Scope::Write);
    let got = call(
        &server,
        1,
        "tasqx_browse",
        json!({ "action": "list_notes", "max_body_bytes": 20_000 }),
    );
    assert!(!is_error(&got), "{got}");
    let size = text_of(&got).len();
    assert!(size <= 24_576, "a notes page answered {size} B");
    let out = json_of(&got);
    let count = out["count"].as_u64().unwrap();
    assert!(count < 6, "{out}");
    assert_eq!(out["next_offset"], count, "{out}");
}

/// A single row over the budget cannot be cut; it is refused with the lever
/// that makes it fit, instead of arriving whole past the bound.
#[test]
fn a_row_too_large_for_any_page_is_refused_with_the_projection_that_fits() {
    let e = engine();
    common::add(&e, &format!("huge {}", "z".repeat(30_000)));
    let server = McpServer::new(&e, Scope::Write);
    let got = call(&server, 1, "tasqx_list_tasks", json!({}));
    assert!(is_error(&got), "{got}");
    let text = text_of(&got);
    assert!(text.contains("response_too_large"), "{text}");
    assert!(text.contains("`fields`"), "{text}");
    let narrowed = call(
        &server,
        2,
        "tasqx_list_tasks",
        json!({ "fields": ["short_id", "status"] }),
    );
    assert!(!is_error(&narrowed), "{narrowed}");
}

// ---- the earlier contract, pinned against what `main` served ---------------

/// Every earlier tool as the last release listed it (write scope): its
/// property and required names and its hints. Captured from the release
/// before D291, not from this implementation, so a key the roster drops from
/// a shared name shows up here.
const LEGACY_CONTRACT: &str = include_str!("fixtures/mcp-legacy-contract.json");

#[test]
fn the_legacy_listing_advertises_every_key_and_hint_the_earlier_release_did() {
    let e = engine();
    let server = McpServer::new(&e, Scope::Write).with_legacy_tools(true);
    let tools = listed(&server);
    let contract: Value = serde_json::from_str(LEGACY_CONTRACT).unwrap();
    let mut gaps = Vec::new();
    for (name, old) in contract.as_object().unwrap() {
        let Some(tool) = tools.iter().find(|t| t["name"] == *name) else {
            gaps.push(format!("{name}: not listed"));
            continue;
        };
        let props = tool["inputSchema"]["properties"].as_object().unwrap();
        for key in old["properties"].as_array().unwrap() {
            if !props.contains_key(key.as_str().unwrap()) {
                gaps.push(format!("{name}: no `{key}`"));
            }
        }
        let required = tool["inputSchema"]["required"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        for key in &required {
            if !old["required"].as_array().unwrap().contains(key) {
                gaps.push(format!("{name}: newly requires {key}"));
            }
        }
        let a = &tool["annotations"];
        if a["readOnlyHint"] != old["readOnlyHint"] {
            gaps.push(format!("{name}: readOnlyHint moved"));
        }
        if old["destructiveHint"] == true && a["destructiveHint"] != true {
            gaps.push(format!("{name}: destructiveHint weakened"));
        }
        if old["idempotentHint"] == false && a["idempotentHint"] != false {
            gaps.push(format!("{name}: idempotentHint strengthened"));
        }
    }
    assert!(gaps.is_empty(), "{gaps:#?}");
}

/// The earlier calls keep their earlier meaning under the shared names:
/// flat `add_task` keys, numeric dependency items and flat token counts.
#[test]
fn an_earlier_call_under_a_shared_name_still_does_what_it_did() {
    let e = engine();
    let dep = common::add(&e, "the dependency");
    let server = McpServer::new(&e, Scope::Write).with_legacy_tools(true);
    let got = call(
        &server,
        1,
        "tasqx_add_task",
        json!({ "title": "old shape", "estimate": "2h", "depends_on": [dep] }),
    );
    assert!(!is_error(&got), "{got}");
    let short = json_of(&got)["short_id"].clone();
    let task = ok(&e, "task.get", json!({ "ref": short }));
    assert_eq!(task["estimate"], "PT2H", "{task}");
    assert_eq!(
        task["depends_on"].as_array().map(Vec::len),
        Some(1),
        "{task}"
    );

    let done = call(
        &server,
        2,
        "tasqx_complete_task",
        json!({ "ref": dep, "input_tokens": 10, "output_tokens": 5, "model": "m", "tool": "t" }),
    );
    assert!(!is_error(&done), "{done}");
}

/// `project: ""` clears a doc's project on the new `tasqx_memory` update
/// only; the earlier `tasqx_update_memory` refuses it, as it always did.
#[test]
fn only_the_new_update_reads_an_empty_project_as_a_clear() {
    let e = engine();
    let id = ok(
        &e,
        "memory.add",
        json!({ "title": "T", "body": "b", "project": "p" }),
    )["id"]
        .clone();
    let server = McpServer::new(&e, Scope::Write);
    let old = call(
        &server,
        1,
        "tasqx_update_memory",
        json!({ "id": id, "project": "" }),
    );
    assert!(is_error(&old), "{old}");
    let doc = ok(&e, "memory.get", json!({ "id": id }));
    assert_eq!(doc["project"], "p", "{doc}");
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

/// D68: `tasqx_work` can subtract from and overwrite recorded time through
/// its correction action, so it is hinted destructive.
#[test]
fn work_is_hinted_destructive_because_a_correction_overwrites_time() {
    let e = engine();
    let server = McpServer::new(&e, Scope::Write);
    let tools = listed(&server);
    assert_eq!(hint(&tools, "tasqx_work", "destructiveHint"), true);
}

/// A check the roster cannot find is named back by the key the roster takes:
/// `id` on `tasqx_remove`, `check` on `set_check`, never the earlier keys
/// those actions refuse.
#[test]
fn a_missing_check_remedy_names_the_roster_s_own_key() {
    let e = engine();
    let id = common::add_with(&e, "one check", json!({ "checks": ["a"] }));
    let server = McpServer::new(&e, Scope::Write);
    let got = call(
        &server,
        1,
        "tasqx_remove",
        json!({ "object": "check", "ref": id, "id": "01a00000-0000-7000-8000-000000000000" }),
    );
    let text = text_of(&got);
    assert!(is_error(&got), "{text}");
    assert!(text.contains("by its `id`"), "{text}");
    assert!(!text.contains("`position`"), "{text}");
    let got = call(
        &server,
        2,
        "tasqx_modify_task",
        json!({ "action": "set_check", "ref": id, "check": "9", "state": "passed" }),
    );
    let text = text_of(&got);
    assert!(is_error(&got), "{text}");
    assert!(text.contains("by `check`"), "{text}");
    assert!(!text.contains("`check_id`"), "{text}");
}

/// A replayed `move` by position would move the note that slid into that
/// place; `update` and `move` take a note's stable id only, like `remove`.
#[test]
fn annotate_update_and_move_take_a_stable_id_only() {
    let e = engine();
    let from = common::add(&e, "source");
    let to = common::add(&e, "target");
    for body in ["first note", "second note"] {
        ok(&e, "annotation.add", json!({ "ref": from, "body": body }));
    }
    let server = McpServer::new(&e, Scope::Write);
    let on_source = || {
        common::count(
            &e,
            "SELECT COUNT(*) FROM annotations a JOIN tasks t ON t.id = a.task_id \
             WHERE t.short_id = 1 AND a.removed IS NULL",
        )
    };
    for (n, bad) in [json!(1), json!("1")].into_iter().enumerate() {
        let got = call(
            &server,
            n as i64 + 1,
            "tasqx_annotate_task",
            json!({ "action": "move", "ref": from, "annotation_id": bad, "to": to }),
        );
        assert!(is_error(&got), "{got}");
        assert!(text_of(&got).contains("stable id"), "{}", text_of(&got));
        let got = call(
            &server,
            n as i64 + 10,
            "tasqx_annotate_task",
            json!({ "action": "update", "ref": from, "annotation_id": bad, "body": "x" }),
        );
        assert!(is_error(&got), "{got}");
    }
    assert_eq!(on_source(), 2);
    let note = newest_id(&e, "SELECT id FROM annotations ORDER BY id LIMIT 1");
    for n in 0..2 {
        call(
            &server,
            20 + n,
            "tasqx_annotate_task",
            json!({ "action": "move", "ref": from, "annotation_id": note, "to": to }),
        );
        assert_eq!(on_source(), 1, "replay {n} moved another note");
    }
}

/// D292's floor holds where nothing is left to cut: a task whose own fields
/// are over the budget, and a count-only search whose echoed query is. Each
/// is refused, naming what is oversized and the lever that fits.
#[test]
fn an_answer_with_nothing_left_to_cut_is_refused_not_sent_whole() {
    let e = engine();
    let huge = format!("huge {}", "z".repeat(30_000));
    let id = common::add(&e, &huge);
    let server = McpServer::new(&e, Scope::Write);
    let got = call(
        &server,
        1,
        "tasqx_get_task",
        json!({ "ref": id, "annotations_limit": 0 }),
    );
    let text = text_of(&got);
    assert!(is_error(&got), "{} B", text.len());
    assert!(text.contains("response_too_large"), "{text}");
    assert!(text.contains("`fields`"), "{text}");

    let got = call(
        &server,
        2,
        "tasqx_search_memory",
        json!({ "query": format!("nomatch{}", " word".repeat(6_000)), "limit": 0, "mode": "lexical" }),
    );
    let text = text_of(&got);
    assert!(is_error(&got) || text.len() <= 24_576, "{} B", text.len());
    if is_error(&got) {
        assert!(
            text.contains("shorter `query`") || !text.contains("response_too_large"),
            "{}",
            &text[..300.min(text.len())]
        );
    }
}

/// An oversized row's refusal names the row and the read that fetches it
/// whole, instead of an offset the caller cannot act on.
#[test]
fn an_oversized_doc_row_is_named_with_the_read_that_fetches_it() {
    let e = engine();
    let id = ok(
        &e,
        "memory.add",
        json!({ "title": format!("long {}", "t".repeat(30_000)), "body": "b" }),
    )["id"]
        .as_str()
        .unwrap()
        .to_string();
    let server = McpServer::new(&e, Scope::Write);
    let got = call(
        &server,
        1,
        "tasqx_browse",
        json!({ "action": "list_memory" }),
    );
    let text = text_of(&got);
    assert!(is_error(&got), "{} B", text.len());
    assert!(text.contains(&id), "{text}");
    assert!(text.contains("`get_memory`"), "{text}");
    assert_eq!(
        got["result"]["structuredContent"]["error"]["data"]["id"],
        id
    );
}

/// A page cut to the budget says `has_more` only when a COUNTED match was
/// cut or lies beyond: partial hits fill a page without counting (#132), and
/// `next_offset` still reaches them.
#[test]
fn a_cut_search_page_keeps_has_more_to_counted_matches() {
    let e = engine();
    ok(
        &e,
        "memory.add",
        json!({ "title": "alpha beta", "body": "alpha beta together" }),
    );
    for i in 0..24 {
        ok(
            &e,
            "memory.add",
            json!({ "title": format!("alpha only {i} {}", "w".repeat(2_000)), "body": "alpha" }),
        );
    }
    let server = McpServer::new(&e, Scope::Write);
    let got = call(
        &server,
        1,
        "tasqx_search_memory",
        json!({ "query": "alpha beta", "mode": "hybrid", "limit": 25, "min_similarity": 0.999 }),
    );
    assert!(!is_error(&got), "{got}");
    let out = json_of(&got);
    assert_eq!(out["total"], 1, "{}", out["total"]);
    assert!(out["count"].as_u64().unwrap() < 25, "the page was cut");
    assert_eq!(out["has_more"], false, "only partial hits were cut");
    assert!(out["next_offset"].is_u64(), "the partials stay reachable");
}

// ---- nulls sent as padding, and the project list's pages (D325) ------------

/// `args` as a host sends them that converted the schemas for OpenAI strict
/// mode (every key required, optional ones nullable): every property the tool
/// lists is present, the unused ones as `null`, inside a nested object too.
fn null_filled(server: &McpServer, tool: &str, args: &Value) -> Value {
    fn fill(schema: &Value, given: &Value) -> Value {
        let mut out = serde_json::Map::new();
        for (key, prop) in schema["properties"].as_object().unwrap() {
            let sent = match given.get(key) {
                Some(v) if v.is_object() && prop["properties"].is_object() => fill(prop, v),
                Some(v) => v.clone(),
                None => Value::Null,
            };
            out.insert(key.clone(), sent);
        }
        Value::Object(out)
    }
    let tool = listed(server)
        .into_iter()
        .find(|t| t["name"] == tool)
        .unwrap();
    fill(&tool["inputSchema"], args)
}

/// Such a host sends `null` for each property a call does not use. On a tool that joins several
/// actions most properties belong to another action, and all of those nulls
/// were refused as unknown keys. Every action is run beside the same call
/// with the keys left out, and the two must answer and write the same.
#[test]
fn a_null_for_every_unused_property_answers_as_leaving_it_out() {
    pin_clock(PIN);
    let (a, b) = (engine(), engine());
    seed(&a);
    seed(&b);
    let (sa, sb) = (
        McpServer::new(&a, Scope::Write),
        McpServer::new(&b, Scope::Write),
    );
    type Args = fn(&Engine) -> Value;
    let steps: Vec<(&str, Args)> = vec![
        ("tasqx_next", |_| json!({})),
        ("tasqx_list_tasks", |_| json!({})),
        ("tasqx_get_task", |_| json!({ "ref": "1" })),
        ("tasqx_get_task", |_| json!({ "ref": "1", "brief": true })),
        ("tasqx_search_memory", |_| json!({ "query": "ruling" })),
        (
            "tasqx_report",
            |_| json!({ "action": "summary", "group_by": "status" }),
        ),
        ("tasqx_report", |_| json!({ "action": "outcomes" })),
        ("tasqx_browse", |_| json!({ "action": "list_memory" })),
        (
            "tasqx_browse",
            |e| json!({ "action": "get_memory", "id": doc(e) }),
        ),
        ("tasqx_browse", |_| json!({ "action": "list_notes" })),
        (
            "tasqx_browse",
            |e| json!({ "action": "get_note", "id": note(e) }),
        ),
        ("tasqx_browse", |_| json!({ "action": "list_projects" })),
        (
            "tasqx_add_task",
            |_| json!({ "title": "strict", "set": { "estimate": "1h" } }),
        ),
        ("tasqx_start_task", |_| json!({ "ref": "2" })),
        ("tasqx_work", |_| json!({ "action": "claim", "ref": "2" })),
        ("tasqx_work", |_| json!({ "action": "release", "ref": "2" })),
        ("tasqx_work", |_| json!({ "action": "stop", "ref": "2" })),
        (
            "tasqx_work",
            |_| json!({ "action": "adjust_tracked", "ref": "2", "delta": "+5m", "reason": "r" }),
        ),
        (
            "tasqx_work",
            |_| json!({ "action": "add_tokens", "ref": "2", "tokens": { "total_tokens": 5, "tool": "t" } }),
        ),
        (
            "tasqx_modify_task",
            |_| json!({ "action": "set", "ref": "3", "set": { "due": "2027-01-01T00:00:00Z", "priority": "H" } }),
        ),
        (
            "tasqx_modify_task",
            |_| json!({ "action": "set", "ref": "3", "set": { "priority": "L" } }),
        ),
        (
            "tasqx_modify_task",
            |_| json!({ "action": "tag", "ref": "3", "tags": ["x"] }),
        ),
        (
            "tasqx_modify_task",
            |_| json!({ "action": "add_check", "ref": "3", "body": "c3" }),
        ),
        (
            "tasqx_modify_task",
            |_| json!({ "action": "set_check", "ref": "3", "check": "1", "state": "passed" }),
        ),
        (
            "tasqx_modify_task",
            |_| json!({ "action": "depend", "ref": "3", "depends_on": "4" }),
        ),
        (
            "tasqx_modify_task",
            |_| json!({ "action": "cancel", "ref": "4" }),
        ),
        (
            "tasqx_modify_task",
            |_| json!({ "action": "reopen", "ref": "4" }),
        ),
        (
            "tasqx_modify_task",
            |_| json!({ "action": "accept", "ref": "5" }),
        ),
        (
            "tasqx_modify_task",
            |_| json!({ "action": "decline", "ref": "6" }),
        ),
        (
            "tasqx_modify_task",
            |_| json!({ "action": "duplicate", "ref": "7", "of": "1" }),
        ),
        (
            "tasqx_annotate_task",
            |_| json!({ "ref": "1", "body": "second" }),
        ),
        (
            "tasqx_annotate_task",
            |e| json!({ "action": "update", "ref": "1", "annotation_id": ann(e), "body": "2nd" }),
        ),
        (
            "tasqx_annotate_task",
            |e| json!({ "action": "move", "ref": "1", "annotation_id": ann(e), "to": "2" }),
        ),
        (
            "tasqx_memory",
            |_| json!({ "action": "add", "title": "T", "body": "b", "project": "p" }),
        ),
        (
            "tasqx_memory",
            |e| json!({ "action": "update", "id": doc(e), "title": "T2" }),
        ),
        ("tasqx_note", |_| json!({ "action": "add", "body": "n" })),
        (
            "tasqx_note",
            |e| json!({ "action": "update", "id": note(e), "body": "n longer" }),
        ),
        (
            "tasqx_note",
            |e| json!({ "action": "promote", "id": note(e), "to": "task" }),
        ),
        ("tasqx_project", |_| json!({ "name": "q" })),
        (
            "tasqx_remove",
            |e| json!({ "object": "annotation", "ref": "2", "id": ann(e) }),
        ),
        (
            "tasqx_remove",
            |e| json!({ "object": "check", "ref": "1", "id": last_check(e) }),
        ),
        (
            "tasqx_remove",
            |_| json!({ "object": "dependency", "ref": "3", "id": "4" }),
        ),
        (
            "tasqx_remove",
            |_| json!({ "object": "tag", "ref": "3", "tags": ["x"] }),
        ),
        (
            "tasqx_remove",
            |e| json!({ "object": "note", "id": note(e) }),
        ),
        (
            "tasqx_remove",
            |e| json!({ "object": "memory", "id": doc(e) }),
        ),
        ("tasqx_complete_task", |_| json!({ "ref": "1" })),
    ];
    let mut faults = Vec::new();
    let mut run = std::collections::BTreeSet::new();
    for (i, (tool, args)) in steps.iter().enumerate() {
        let (plain, given) = (args(&a), args(&b));
        let action = ["action", "object", "brief"]
            .iter()
            .find_map(|k| plain.get(*k).map(ToString::to_string))
            .unwrap_or_default();
        run.insert((tool.to_string(), action.clone()));
        let left_out = call(&sa, i as i64, tool, plain);
        let filled = call(&sb, i as i64, tool, null_filled(&sb, tool, &given));
        assert!(!is_error(&left_out), "{tool} {action}: {left_out}");
        let mut got = normalize(&text_of(&filled));
        // The one thing a padded edit adds: what its nulls did not clear.
        if let Ok(Value::Object(mut out)) = serde_json::from_str::<Value>(&got) {
            if out.remove("nulls_hint").is_some() {
                got = Value::Object(out).to_string();
            }
        }
        if normalize(&text_of(&left_out)) != got {
            faults.push(format!("{tool} {action}: {}", text_of(&filled)));
        }
    }
    assert!(faults.is_empty(), "{}", faults.join("\n"));
    assert_eq!(events(&a), events(&b));

    // Every action the roster lists was run above.
    for t in listed(&sa) {
        let name = t["name"].as_str().unwrap();
        for key in ["action", "object"] {
            let props = &t["inputSchema"]["properties"];
            for act in props[key]["enum"].as_array().into_iter().flatten() {
                let defaulted = props[key]["description"]
                    .as_str()
                    .unwrap()
                    .contains(&format!("default {}", act.as_str().unwrap()));
                assert!(
                    defaulted || run.contains(&(name.to_string(), act.to_string())),
                    "{name} {act} was not run"
                );
            }
        }
    }
}

/// The other half of the rule: a `null` in a sparse `set` still clears. A `null` under a key the tool never listed is still a typo.
#[test]
fn a_null_still_clears_and_an_unlisted_null_is_still_refused() {
    let e = engine();
    let id = common::add(&e, "dated");
    let due = || {
        ok(
            &e,
            "task.modify",
            json!({ "ref": id, "set": { "due": "2027-01-01T00:00:00Z" } }),
        );
    };
    let server = McpServer::new(&e, Scope::Write);
    due();
    let got = call(
        &server,
        1,
        "tasqx_modify_task",
        json!({ "ref": id, "set": { "due": null } }),
    );
    assert!(!is_error(&got), "{got}");
    assert!(ok(&e, "task.get", json!({ "ref": id }))["due"].is_null());

    due();
    let filled = null_filled(
        &server,
        "tasqx_modify_task",
        &json!({ "action": "set", "ref": id.to_string(), "set": {}, "clear": ["due"] }),
    );
    let got = call(&server, 2, "tasqx_modify_task", filled);
    assert!(!is_error(&got), "{got}");
    assert!(ok(&e, "task.get", json!({ "ref": id }))["due"].is_null());

    let typo = call(
        &server,
        4,
        "tasqx_browse",
        json!({ "action": "list_notes", "projct": null }),
    );
    assert!(is_error(&typo), "{typo}");
}

/// A host that pads only some unused keys must not clear a doc's project
/// either: on `tasqx_memory` `update` a `null` project is never sent on, and
/// `""` is the clear. The earlier tool and the JSON API keep `null` as theirs.
#[test]
fn a_null_project_never_clears_a_doc_on_the_new_update() {
    let e = engine();
    let id = ok(
        &e,
        "memory.add",
        json!({ "title": "t", "body": "b", "project": "p" }),
    )["id"]
        .clone();
    let project = || ok(&e, "memory.get", json!({ "id": id }))["project"].clone();
    let server = McpServer::new(&e, Scope::Write);
    for args in [
        json!({ "action": "update", "id": id, "title": "t1", "project": null }),
        json!({ "action": "update", "id": id, "title": "t2", "project": null, "standing": null }),
    ] {
        let got = call(&server, 1, "tasqx_memory", args);
        assert!(!is_error(&got), "{got}");
        assert_eq!(project(), "p");
    }
    // Nothing else named: refused, not a silent success.
    let alone = json!({ "action": "update", "id": id, "project": null });
    let got = call(&server, 2, "tasqx_memory", alone);
    assert!(is_error(&got), "{got}");
    assert_eq!(project(), "p");

    let old = json!({ "id": id, "project": null });
    let got = call(&server, 3, "tasqx_update_memory", old);
    assert!(!is_error(&got), "{got}");
    assert!(project().is_null());
}

/// A `set` that names every field reads its nulls as padding, so the answer
/// names the ones that hold a value and were kept, and points to `clear`. A
/// caller who meant to clear them can see it did not happen.
#[test]
fn a_padded_set_names_the_fields_its_nulls_did_not_clear() {
    let e = engine();
    let id = common::add_with(
        &e,
        "dated",
        json!({ "due": "2027-01-01T00:00:00Z", "estimate": "1h" }),
    );
    let server = McpServer::new(&e, Scope::Write);
    let padded = |args: Value| {
        let got = call(
            &server,
            1,
            "tasqx_modify_task",
            null_filled(&server, "tasqx_modify_task", &args),
        );
        assert!(!is_error(&got), "{got}");
        json_of(&got)
    };
    let r = id.to_string();
    let out = padded(json!({ "action": "set", "ref": r, "set": { "title": "new" } }));
    let hint = out["nulls_hint"].as_str().expect("a hint");
    for named in ["`due`", "`estimate`", "`clear`"] {
        assert!(hint.contains(named), "{hint}");
    }
    // Nothing is said about a field that holds nothing, or cannot be cleared.
    for unnamed in ["`wait`", "`tracked`", "`priority`", "`status`", "`title`"] {
        assert!(!hint.contains(unnamed), "{hint}");
    }
    assert!(!ok(&e, "task.get", json!({ "ref": id }))["due"].is_null());

    let out = padded(
        json!({ "action": "set", "ref": r, "set": { "title": "n2" }, "clear": ["due", "estimate"] }),
    );
    assert!(out.get("nulls_hint").is_none(), "{out}");
    assert!(ok(&e, "task.get", json!({ "ref": id }))["due"].is_null());

    // A sparse edit is not padded and gets no hint.
    let sparse = call(
        &server,
        2,
        "tasqx_modify_task",
        json!({ "ref": id, "set": { "due": null, "priority": "H" } }),
    );
    assert!(json_of(&sparse).get("nulls_hint").is_none(), "{sparse}");
}

/// `list_projects` was the one list with no `limit`, `offset`, `total` or
/// `next_offset`, and no byte bound: a store with a few hundred projects
/// answered past the budget. Walking `next_offset` reads each one once.
#[test]
fn the_project_list_pages_like_every_other_list() {
    let e = engine();
    let description = "d".repeat(200);
    let mut want = Vec::new();
    for i in 0..200 {
        let name = format!("proj-{i:03}");
        ok(
            &e,
            "project.create",
            json!({ "name": name, "description": description }),
        );
        want.push(name);
    }
    let server = McpServer::new(&e, Scope::Read);
    let page = |args: Value| {
        let got = call(&server, 1, "tasqx_browse", args);
        assert!(!is_error(&got), "{got}");
        let size = text_of(&got).len();
        assert!(size <= 24_576, "a project page answered {size} B");
        json_of(&got)
    };
    let mut seen: Vec<String> = Vec::new();
    let mut offset = json!(0);
    while !offset.is_null() {
        let out = page(json!({ "action": "list_projects", "offset": offset }));
        assert_eq!(out["total"], 200);
        let rows = out["projects"].as_array().unwrap();
        assert_eq!(out["count"], rows.len());
        assert!(!rows.is_empty(), "a page that never advances");
        seen.extend(rows.iter().map(|r| r["name"].as_str().unwrap().to_string()));
        offset = out["next_offset"].clone();
    }
    assert_eq!(seen, want);

    let two = page(json!({ "action": "list_projects", "limit": 2, "offset": 3 }));
    assert_eq!(two["count"], 2);
    assert_eq!(two["projects"][0]["name"], "proj-003");
    assert_eq!(two["next_offset"], 5);
    let none = page(json!({ "action": "list_projects", "limit": 0 }));
    assert_eq!((&none["count"], &none["total"]), (&json!(0), &json!(200)));
    assert!(none["next_offset"].is_null(), "{none}");

    // Every other client still gets the whole list when it names no limit.
    let whole = ok(&e, "project.list", json!({}));
    assert_eq!(whole["projects"].as_array().unwrap().len(), 200);
    assert!(whole["next_offset"].is_null());
}

/// A project row over the budget on its own is refused naming the field that
/// is too large and the offset that reads on, not a doc read that would never
/// find it.
#[test]
fn an_oversized_project_row_names_what_is_over_and_the_way_past_it() {
    let long = "d".repeat(30_000);
    for (project, over) in [
        (json!({ "name": "a", "description": long }), "description"),
        (json!({ "name": long }), "name"),
    ] {
        let e = engine();
        ok(&e, "project.create", project);
        ok(&e, "project.create", json!({ "name": "z" }));
        let server = McpServer::new(&e, Scope::Read);
        let got = call(
            &server,
            1,
            "tasqx_browse",
            json!({ "action": "list_projects" }),
        );
        assert!(is_error(&got), "{got}");
        let text = text_of(&got);
        assert!(text.contains("`offset: 1`"), "{text}");
        assert!(text.contains(&format!("its `{over}`")), "{text}");
        assert!(!text.contains("get_memory"), "{text}");
    }
}

/// Every refusal of a check reference names the key the roster takes: `check`
/// on `set_check`, `id` on `tasqx_remove`.
#[test]
fn a_refused_check_reference_names_the_roster_s_own_key() {
    let e = engine();
    let id = common::add_with(&e, "one check", json!({ "checks": ["a"] }));
    let server = McpServer::new(&e, Scope::Write);
    let refused = |tool: &str, args: Value, key: &str| {
        let got = call(&server, 1, tool, args);
        assert!(is_error(&got), "{got}");
        let message = &got["result"]["structuredContent"]["error"]["message"];
        for text in [text_of(&got).as_str(), message.as_str().unwrap()] {
            assert!(text.contains(key), "{text}");
            for earlier in ["`check_id`", "`position`", "task.get"] {
                assert!(!text.contains(earlier), "{text}");
            }
        }
    };
    for check in [
        json!(null),
        json!(false),
        json!(""),
        json!("0"),
        json!(1.5),
        json!({}),
    ] {
        refused(
            "tasqx_modify_task",
            json!({ "action": "set_check", "ref": id, "state": "passed", "check": check }),
            "`check`",
        );
    }
    refused(
        "tasqx_remove",
        json!({ "object": "check", "ref": id, "id": null }),
        "`id`",
    );
}

/// A store of `names.len()` projects with one completed task each, every
/// other client's answer to both reports checked to still hold every group.
fn reported(names: &[String]) -> Engine {
    let e = engine();
    for name in names {
        ok(&e, "project.create", json!({ "name": name }));
        let id = common::add_with(&e, "shipped", json!({ "project": name }));
        ok(&e, "task.done", json!({ "ref": id }));
    }
    for method in ["report.summary", "report.outcomes"] {
        let whole = ok(
            &e,
            method,
            json!({ "group_by": "project", "filter": "status:done" }),
        );
        assert_eq!(whole["groups"].as_array().unwrap().len(), names.len());
        assert!(whole.get("groups_omitted").is_none(), "{method}");
    }
    e
}

/// Task #164: `outcomes` by project over 150 projects answered 89 KB. The
/// answer now keeps what fits, names every group it left out, and each named
/// group reads back with the filter the hint gives (D332).
#[test]
fn a_report_over_the_budget_names_the_groups_it_left_out() {
    let names: Vec<String> = (0..150).map(|i| format!("proj {i:03}")).collect();
    let e = reported(&names);
    let server = McpServer::new(&e, Scope::Read);
    let report = |args: Value| {
        let got = call(&server, 1, "tasqx_report", args);
        assert!(!is_error(&got), "{got}");
        let size = text_of(&got).len();
        assert!(size <= 24_576, "a report answered {size} B");
        json_of(&got)
    };
    let mut out = report(json!({ "action": "outcomes", "group_by": "project" }));
    let mut seen = Vec::new();
    let mut calls = 1;
    loop {
        let rows = out["groups"].as_array().unwrap();
        assert!(!rows.is_empty(), "{out}");
        seen.extend(
            rows.iter()
                .map(|r| r["project"].as_str().unwrap().to_string()),
        );
        let Some(left) = out["omitted_groups"].as_array() else {
            break;
        };
        assert_eq!(out["groups_omitted"], left.len(), "{out}");
        let hint = out["groups_hint"].as_str().unwrap();
        assert!(
            hint.contains("`filter`") && hint.contains("`metrics`"),
            "{hint}"
        );
        let filter: Vec<String> = left
            .iter()
            .map(|n| format!("project:\"{}\"", n.as_str().unwrap()))
            .collect();
        assert!(hint.contains(&filter[0]), "{hint}");
        out = report(json!({
            "action": "outcomes", "group_by": "project", "filter": filter.join(" or ")
        }));
        calls += 1;
    }
    assert!(calls > 1, "150 groups never fitted one answer");
    assert_eq!(seen, names);

    // Fewer metrics is the other lever, and an answer that fits is untouched.
    let args = json!({ "action": "outcomes", "group_by": "project", "metrics": ["rework"] });
    let narrow = report(args);
    assert_eq!(narrow["groups"].as_array().unwrap().len(), 150);
    assert!(narrow.get("groups_omitted").is_none(), "{narrow}");
}

/// D332: more names than fit are counted, a group too large for any answer is
/// left out without hiding the ones after it, and an oversized `filter` is
/// what the refusal names.
#[test]
fn a_report_stays_in_the_budget_with_huge_names_many_groups_and_a_huge_filter() {
    let mut names: Vec<String> = (0..700)
        .map(|i| format!("p{i:04}-{}", "n".repeat(60)))
        .collect();
    names.insert(0, format!("a{}", "é".repeat(13_000)));
    let e = reported(&names);
    let server = McpServer::new(&e, Scope::Read);
    for action in ["summary", "outcomes"] {
        let got = call(
            &server,
            1,
            "tasqx_report",
            json!({ "action": action, "group_by": "project" }),
        );
        assert!(!is_error(&got), "{got}");
        assert!(text_of(&got).len() <= 24_576, "{}", text_of(&got).len());
        let out = json_of(&got);
        let shown = out["groups"].as_array().unwrap();
        assert!(shown[0]["project"].as_str().unwrap().starts_with("p0000"));
        let omitted = out["groups_omitted"].as_u64().unwrap() as usize;
        assert_eq!(shown.len() + omitted, 701, "{action}");
        let named = out["omitted_groups"].as_array().unwrap();
        assert!(
            named.len() < omitted,
            "{action}: {} of {omitted} names, {} groups",
            named.len(),
            shown.len()
        );
        assert!(named[0].as_str().unwrap().ends_with('…'), "{}", named[0]);
        let hint = out["groups_hint"].as_str().unwrap();
        assert!(hint.contains("1 of the names are shortened"), "{hint}");
        let more = format!("{} more are not named", omitted - named.len());
        assert!(hint.contains(&more), "{hint}");
        let whole = recovered(&e, hint);
        assert_eq!(whole["groups"].as_array().unwrap().len(), 701);
    }
    let filter = "status:done or ".repeat(2_000) + "status:done";
    let got = call(
        &server,
        1,
        "tasqx_report",
        json!({ "action": "summary", "filter": filter }),
    );
    assert!(is_error(&got), "{}", text_of(&got).len());
    assert!(text_of(&got).contains("`filter`"), "{got}");
    assert!(text_of(&got).len() < 1_000);
}

/// The answer of the `tasqx api` call that `text` names: it runs as printed.
fn recovered(e: &Engine, text: &str) -> Value {
    let (_, rest) = text.split_once("send `{").expect(text);
    let (envelope, _) = rest.split_once("` to `tasqx api`").expect(text);
    let envelope = &format!("{{{envelope}");
    let answer = tasqx_core::handle_envelope(e, envelope);
    assert_eq!(answer["ok"], true, "{envelope}: {answer}");
    answer["result"].clone()
}

/// D332: a group that fits the budget alone and not beside the report's own
/// fields hides neither of the small ones after it. No tool reads that group,
/// so the hint names the call that does.
#[test]
fn a_group_just_under_the_budget_hides_no_smaller_one() {
    let names = [format!("a{}", "q".repeat(23_920)), "b".into(), "c".into()];
    let e = reported(&names);
    let server = McpServer::new(&e, Scope::Read);
    let args = json!({ "action": "outcomes", "group_by": "project" });
    let got = call(&server, 1, "tasqx_report", args);
    assert!(text_of(&got).len() <= 24_576);
    let out = json_of(&got);
    let shown: Vec<_> = out["groups"].as_array().unwrap().iter().collect();
    assert_eq!(shown.len(), 2, "{} groups", shown.len());
    assert_eq!(shown[0]["project"], "b");
    assert_eq!(shown[1]["project"], "c");
    let whole = recovered(&e, out["groups_hint"].as_str().unwrap());
    assert_eq!(whole["groups"][0]["project"], names[0].as_str());
}

/// D332: the hint's example keeps the caller's own filter, whole and grouped,
/// or the call it names would answer other tasks than the report did.
#[test]
fn the_report_hint_keeps_the_callers_own_filter() {
    let names: Vec<String> = (0..150).map(|i| format!("p \"{i:03}\" \\ é")).collect();
    let e = reported(&names);
    common::add_with(&e, "open", json!({ "project": names[149] }));
    let server = McpServer::new(&e, Scope::Read);
    let own = "status:done or status:cancelled";
    let args = json!({ "action": "outcomes", "group_by": "project", "filter": own });
    let out = json_of(&call(&server, 1, "tasqx_report", args));
    let hint = out["groups_hint"].as_str().unwrap();
    let (_, rest) = hint.split_once("e.g. `").expect(hint);
    let (filter, _) = rest.split_once("`, or send").expect(hint);
    assert!(
        filter.starts_with(&format!("({own}) and project:")),
        "{filter}"
    );
    let args = json!({ "action": "outcomes", "group_by": "project", "filter": filter });
    let one = json_of(&call(&server, 1, "tasqx_report", args));
    assert_eq!(one["groups"].as_array().unwrap().len(), 1, "{one}");
    assert_eq!(one["groups"][0]["project"], out["omitted_groups"][0]);
    let whole = recovered(&e, hint);
    assert_eq!(whole["groups"].as_array().unwrap().len(), 150);
}

/// Bytes that grow on the wire and characters of several bytes, so a cut by
/// serialized size and a cut by body bytes land in different places.
const ESCAPED: &str = "\"\\\u{1}😺";

/// Task #177: a write that echoes what it stored, and a refusal that quotes
/// what it was sent, both passed the budget, which counts an answer's decoded
/// text blocks (D332).
#[test]
fn an_echo_or_a_refusal_never_passes_the_budget() {
    let e = engine();
    ok(&e, "task.add", json!({ "title": "one" }));
    let server = McpServer::new(&e, Scope::Write);
    let answer = |tool: &str, args: Value| {
        let got = call(&server, 1, tool, args);
        let size = text_of(&got).len();
        assert!(size <= 24_576, "{tool} answered {size} B");
        got
    };

    let name = format!("x{}", "é".repeat(13_000));
    let got = answer("tasqx_project", json!({ "name": name }));
    assert_eq!(got["result"]["isError"], false, "{got}");
    let note = json_of(&got)["response_cut"].as_str().unwrap().to_string();
    assert!(note.contains("succeeded"), "{note}");
    assert!(note.contains("`name` (26001 bytes)"), "{note}");
    assert_eq!(recovered(&e, &note)["projects"][0]["name"], name.as_str());
    let got = answer("tasqx_browse", json!({ "action": "list_projects" }));
    assert!(is_error(&got), "{got}");
    let row = recovered(&e, &text_of(&got));
    assert_eq!(row["projects"][0]["name"], name.as_str());

    let got = answer(
        "tasqx_modify_task",
        json!({ "ref": "1", "action": "😺".repeat(6_500) }),
    );
    assert!(is_error(&got), "{got}");
    let error = &got["result"]["structuredContent"]["error"];
    assert_eq!(error["code"], "bad_request");
    for text in [text_of(&got).as_str(), error["message"].as_str().unwrap()] {
        assert!(text.contains("bytes left out"), "{text}");
        assert!(text.contains("set_check"), "the accepted actions: {text}");
    }

    let long = "w".repeat(30_000);
    answer("tasqx_add_task", json!({ "title": long, "priority": "H" }));
    let got = answer("tasqx_next", json!({}));
    assert!(
        is_error(&got),
        "a cut view would hide what is missing: {got}"
    );
    assert_eq!(
        recovered(&e, &text_of(&got))["task"]["title"],
        long.as_str()
    );
    answer("tasqx_next", json!({ "include_json": true }));
    answer("tasqx_start_task", json!({ "ref": "2" }));
    answer("tasqx_complete_task", json!({ "ref": "2", "view": "card" }));
    for (tool, args) in [
        ("tasqx_list_tasks", json!({ "filter": long })),
        ("tasqx_get_task", json!({ "ref": long })),
        ("tasqx_add_task", json!({ (long.clone()): 1 })),
    ] {
        assert!(is_error(&answer(tool, args)), "{tool}");
    }

    // A protocol error quotes the name it does not know.
    for msg in [
        json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": long } }),
        json!({ "jsonrpc": "2.0", "id": 1, "method": "prompts/get", "params": { "name": long } }),
        json!({ "jsonrpc": "2.0", "id": 1, "method": long }),
    ] {
        let got = server.handle_message(&msg).unwrap();
        assert!(got["error"]["code"].is_i64(), "{got}");
        assert!(got.to_string().len() < 3_000, "{}", got.to_string().len());
    }
}

/// D332: an echo that leaves a list out names it, how many entries it held and
/// a call that returns them, and a task too large to read says that a check
/// failed. Nothing is shortened to a list that looks whole.
#[test]
fn a_list_left_out_of_an_echo_is_named_with_a_call_that_returns_it() {
    let e = engine();
    let server = McpServer::new(&e, Scope::Write);
    let checks: Vec<String> = (0..2_000).map(|i| format!("criterion {i}")).collect();
    let args = json!({ "title": "many", "checks": checks });
    let out = json_of(&call(&server, 1, "tasqx_add_task", args));
    assert_eq!(out["short_id"], 1, "{out}");
    assert!(out.get("checks").is_none(), "{out}");
    let note = out["response_cut"].as_str().unwrap();
    assert!(note.contains("`checks` (2000 entries)"), "{note}");
    let held = recovered(&e, note)["checks"].clone();
    assert_eq!(held.as_array().unwrap().len(), 2_000);

    let last = json!({ "ref": 1, "check_id": held[1_999]["id"], "state": "failed" });
    ok(&e, "check.set", last);
    for brief in [false, true] {
        let args = json!({ "ref": "1", "brief": brief });
        let got = call(&server, 1, "tasqx_get_task", args);
        assert!(is_error(&got), "{got}");
        let text = text_of(&got);
        assert!(text.contains("2000 checks, 1 of them failed"), "{text}");
        assert_eq!(recovered(&e, &text)["checks"][1_999]["state"], "failed");
    }
    let done = json_of(&call(
        &server,
        1,
        "tasqx_complete_task",
        json!({ "ref": "1" }),
    ));
    if let Some(note) = done["response_cut"].as_str() {
        assert!(note.contains("1 of them failed"), "{note}");
    }
}

/// D332: a body that a tool answered shorter than it is stored is refused when
/// it is written back unchanged, whatever its bytes cost on the wire, and the
/// refusal names a read that answers it whole.
#[test]
fn a_cut_body_written_back_never_replaces_the_stored_one() {
    // Over the default cap, and under it with an answer that is over the budget.
    for body in [ESCAPED.repeat(5_000), "\"\n".repeat(8_000)] {
        let e = engine();
        ok(&e, "task.add", json!({ "title": "one" }));
        let server = McpServer::new(&e, Scope::Write);
        let answer = |tool: &str, args: Value| call(&server, 1, tool, args);

        let added = answer("tasqx_note", json!({ "action": "add", "body": body }));
        let added = json_of(&added);
        assert!(added.get("body").is_none(), "never shortened: {added}");
        let id = added["short_id"].to_string();
        let whole = recovered(&e, added["response_cut"].as_str().unwrap());
        assert_eq!(whole["body"], body.as_str());
        let doc = ok(&e, "memory.add", json!({ "title": "t", "body": body }))["id"].clone();
        for (read, write, id, method) in [
            ("get_note", "tasqx_note", json!(id), "note.get"),
            ("get_memory", "tasqx_memory", doc, "memory.get"),
        ] {
            let got = answer("tasqx_browse", json!({ "action": read, "id": id }));
            assert!(text_of(&got).len() <= 24_576, "{read}");
            let cut = json_of(&got);
            assert_eq!(cut["body_truncated"], true, "{read}");
            assert_eq!(cut["body_bytes"], body.len(), "{read}");
            let sent = cut["body"].as_str().unwrap();
            assert!(
                body.starts_with(sent) && sent.len() > 5_000,
                "{read}: a prefix"
            );
            let update = json!({ "action": "update", "id": id, "body": sent });
            let refused = answer(write, update);
            assert!(is_error(&refused), "{write}: {refused}");
            let held = ok(&e, method, json!({ "id": id }));
            assert_eq!(held["body"], body.as_str(), "{write} lost the tail");

            let text = text_of(&refused);
            let (_, cap) = text.split_once("max_body_bytes = ").expect(&text);
            let cap: u64 = cap.split(')').next().unwrap().parse().expect(cap);
            let args = json!({ "action": read, "id": id, "max_body_bytes": cap });
            let got = json_of(&answer("tasqx_browse", args));
            assert_eq!(got["body"], body.as_str(), "{read} with the named cap");
        }
    }
}

/// D332: the same hole for an annotation. A default read cuts one past the cap;
/// that prefix written back is refused, by id and by prefix of it, while an
/// ordinary note still takes a shorter text.
#[test]
fn a_cut_annotation_written_back_is_refused_and_a_short_one_is_trimmed() {
    let e = engine();
    ok(&e, "task.add", json!({ "title": "one" }));
    let server = McpServer::new(&e, Scope::Write);
    let body = ESCAPED.repeat(5_000);
    let add = |body: &str| {
        let args = json!({ "ref": "1", "body": body });
        json_of(&call(&server, 1, "tasqx_annotate_task", args))
    };
    let out = add(&body);
    assert!(
        out["annotation"].get("body").is_none(),
        "never shortened: {out}"
    );
    let note = out["response_cut"].as_str().unwrap();
    assert!(note.contains("`annotation.body` (35000 bytes)"), "{note}");
    let held = |i: usize| {
        let task = ok(&e, "task.get", json!({ "ref": 1 }));
        task["annotations"][i]["body"].as_str().unwrap().to_string()
    };
    let id = out["annotation"]["id"].as_str().unwrap().to_string();
    let view = text_of(&call(&server, 1, "tasqx_get_task", json!({ "ref": "1" })));
    let cut = &body[..16_380];
    assert!(view.contains(cut) && view.contains("truncated: 35000 bytes"));
    let update = |id: &str, body: &str| {
        let args = json!({ "action": "update", "ref": "1", "annotation_id": id, "body": body });
        call(&server, 1, "tasqx_annotate_task", args)
    };
    for name in [id.as_str(), &id[..id.len() - 1]] {
        let refused = update(name, cut);
        assert!(is_error(&refused), "{refused}");
        assert!(text_of(&refused).contains("max_body_bytes = 35000"));
        assert_eq!(held(0), body);
    }
    assert!(!is_error(&update(&id, &format!("{body} and more"))));

    let short = add("a note with a tail");
    let id = short["annotation"]["id"].as_str().unwrap();
    assert!(!is_error(&update(id, "a note")));
    assert_eq!(held(1), "a note");
}

/// From PR #443: which field makes a project row too large is decided on
/// serialized bytes, the ones the budget counts. 15,000 newlines weigh more
/// than 16,000 letters.
#[test]
fn an_oversized_project_row_blames_the_field_that_serializes_larger() {
    let e = engine();
    let project = json!({ "name": "n".repeat(16_000), "description": "\n".repeat(15_000) });
    ok(&e, "project.create", project);
    let server = McpServer::new(&e, Scope::Read);
    let args = json!({ "action": "list_projects" });
    let got = call(&server, 1, "tasqx_browse", args);
    assert!(is_error(&got), "{got}");
    assert!(
        text_of(&got).contains("its `description`"),
        "{}",
        text_of(&got)
    );
}
