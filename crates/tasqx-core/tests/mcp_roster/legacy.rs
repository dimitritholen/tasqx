//! The earlier contract, pinned against what the release before D291 served.

use crate::common::{engine, is_error, mcp_call as call, ok};
use crate::{common, json_of, listed};
use serde_json::{json, Value};
use tasqx_core::{McpServer, Scope};

/// Every earlier tool as the last release listed it (write scope): its
/// property and required names and its hints. Captured from the release
/// before D291, not from this implementation, so a key the roster drops from
/// a shared name shows up here.
const LEGACY_CONTRACT: &str = include_str!("../fixtures/mcp-legacy-contract.json");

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
