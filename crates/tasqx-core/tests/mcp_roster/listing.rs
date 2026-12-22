//! What `tools/list` shows: the sixteen tools, their hints and schemas, the core
//! profile, the byte budgets, and the earlier names on request.

use crate::common::{engine, is_error, mcp_call as call};
use crate::{common, json_of, listed, names};
use serde_json::{json, Value};
use tasqx_core::mcp::{tool_docs, Profile};
use tasqx_core::{McpServer, Scope};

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

fn compact_bytes(tools: &[Value]) -> usize {
    serde_json::to_string(tools).unwrap().len()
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

pub(super) fn hint(tools: &[Value], name: &str, key: &str) -> Value {
    tools
        .iter()
        .find(|t| t["name"] == name)
        .unwrap_or_else(|| panic!("{name} is not listed"))["annotations"][key]
        .clone()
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

/// The decision numbers and design sections `text` names: `D236`, `§9`,
/// `DESIGN.md`.
fn decisions_in(text: &str) -> Vec<&str> {
    let numbered = |word: &&str| {
        word.strip_prefix('D')
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
    };
    let sections = text.matches(['§']).chain(text.matches("DESIGN"));
    text.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(numbered)
        .chain(sections)
        .collect()
}

/// D367: an agent cannot look a decision number up, and pays for it on every
/// prompt. Names, parameters and descriptions, on every listing the
/// server can send, and the instructions and prompts beside them.
#[test]
fn nothing_the_server_lists_names_a_decision() {
    assert_eq!(
        decisions_in("a (D1) b_D236, §9 DESIGN.md D2x"),
        ["D1", "D236", "§", "DESIGN"]
    );
    let e = engine();
    let mut faults = Vec::new();
    for scope in [Scope::Read, Scope::Write] {
        let server = McpServer::new(&e, scope).with_legacy_tools(true);
        let current = McpServer::new(&e, scope);
        for tool in listed(&server).iter().chain(&listed(&current)) {
            let text = tool.to_string();
            for found in decisions_in(&text) {
                faults.push(format!("{}: {found}", tool["name"]));
            }
        }
        for method in ["initialize", "prompts/list"] {
            let request = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": {} });
            let answer = current.handle_message(&request).expect(method);
            assert!(answer["error"].is_null(), "{answer}");
            let text = answer.to_string();
            faults.extend(decisions_in(&text).iter().map(|d| format!("{method}: {d}")));
        }
    }
    faults.sort_unstable();
    faults.dedup();
    assert!(
        faults.is_empty(),
        "say the reason in words, and keep the number in a source comment:\n{}",
        faults.join("\n")
    );
}
