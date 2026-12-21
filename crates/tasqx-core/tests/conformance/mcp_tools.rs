//! The deliberate exclusion: the MCP tool layer is not frozen here, because every
//! tool routes through a frozen method and hands back its frozen result.

use crate::case::Case;
use crate::cases;
use crate::vocabulary::check_shape;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use tasqx_core::{Engine, McpServer, Scope, PARAMS};

/// Every MCP tool, as `(tool name, core method)`, read out of the `ToolSpec`
/// literals in `src/mcp/tools/`.
///
/// `tool_specs()` is private to the `mcp` module, so this scans the source — the
/// same technique the dispatch-table drift guard uses, and for the same reason:
/// a second hand-kept copy of the registry is exactly the drift this repo keeps
/// paying for. The scan is proved complete against the live `tools/list` output
/// below, so it cannot quietly miss a spec.
fn mcp_tool_methods() -> BTreeMap<String, String> {
    let flat: String = tool_sources()
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    let mut out = BTreeMap::new();
    for (i, _) in flat.match_indices("name:\"") {
        let rest = &flat[i + "name:\"".len()..];
        let Some(end) = rest.find('"') else { continue };
        let name = &rest[..end];
        let Some(after) = rest[end + 1..].strip_prefix(",method:\"") else {
            continue;
        };
        let Some(mend) = after.find('"') else {
            continue;
        };
        out.insert(name.to_string(), after[..mend].to_string());
    }
    out
}

/// The sources of the tool table, joined: every file in `src/mcp/tools/`.
fn tool_sources() -> String {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/src/mcp/tools");
    let sources: Vec<String> = std::fs::read_dir(dir)
        .expect("read src/mcp/tools/")
        .map(|entry| entry.expect("read an entry of src/mcp/tools/").path())
        .filter(|path| path.extension().is_some_and(|x| x == "rs"))
        .map(|path| std::fs::read_to_string(path).expect("read a source of src/mcp/tools/"))
        .collect();
    assert!(!sources.is_empty(), "no source found in src/mcp/tools/");
    sources.join("\n")
}

/// The tools a live server actually advertises.
///
/// `Scope::Write` advertises the full registry (a read-only scope filters the
/// write tools out), so `tools/list` under it is the real set — asking under
/// `Read` would silently shrink every conclusion drawn from it to the five read
/// tools.
fn live_tool_names() -> BTreeSet<String> {
    let engine = Engine::open_in_memory().expect("in-memory store");
    // D291: the per-method tools are listed only with the legacy aliases on;
    // the roster tools route each action to one of them, so the legacy listing
    // is the set that maps 1:1 onto frozen methods.
    let server = McpServer::new(&engine, Scope::Write).with_legacy_tools(true);
    let names: BTreeSet<String> = list_names(&server);
    let legacy: BTreeSet<String> = tasqx_core::mcp::legacy_tool_names()
        .iter()
        .map(|n| n.to_string())
        .collect();
    names.intersection(&legacy).cloned().collect()
}

fn list_names(server: &McpServer<'_>) -> BTreeSet<String> {
    let listed = server
        .handle_message(&json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }))
        .expect("tools/list is a request and yields a response");
    listed["result"]["tools"]
        .as_array()
        .expect("tools/list returns an array")
        .iter()
        .map(|t| {
            t["name"]
                .as_str()
                .expect("every tool has a name")
                .to_string()
        })
        .collect()
}

/// Half the exclusion: every tool *names* a method this suite freezes.
///
/// This suite freezes the JSON API (§4) and not the MCP tool layer (§7). That is
/// sound only while every MCP tool bottoms out in a method this suite freezes:
/// the tool wrapper may be renamed by a protocol revision, but the *data* an MCP
/// host receives is `dispatch`'s result, and `dispatch`'s results are pinned
/// above.
///
/// This test checks the routing table and nothing else. It was, for one commit,
/// the *whole* justification — and a review showed what that bought: inserting
/// a `count` → `total` rename into `tools_call`'s success arm left it green,
/// because a name map cannot see what happens to a result after `dispatch`
/// returns it. The half it does not cover is
/// [`every_mcp_tool_hands_back_the_frozen_result_of_its_method`]. Kept separate
/// rather than folded into it: this one fails in one line without running a
/// tool, and it is what proves [`mcp_tool_methods`]'s scan still agrees with the
/// live registry — which the other test *reads*, to find each tool's method, and
/// would otherwise trust unchecked.
#[test]
fn every_mcp_tool_routes_through_a_frozen_json_api_method() {
    let scanned = mcp_tool_methods();

    let live = live_tool_names();
    let scanned_names: BTreeSet<String> = scanned.keys().cloned().collect();
    assert_eq!(
        scanned_names, live,
        "the source scan of src/mcp/tools/ and the live tools/list disagree about which tools exist \
         — the scan has stopped reading the registry, and every conclusion below it is void"
    );

    let frozen: BTreeSet<&str> = PARAMS.iter().map(|(m, _, _)| *m).collect();
    let strays: Vec<(&String, &String)> = scanned
        .iter()
        .filter(|(_, method)| !frozen.contains(method.as_str()))
        .collect();
    assert!(
        strays.is_empty(),
        "these MCP tools do not route through a frozen JSON-API method: {strays:?}. This suite \
         excludes the MCP layer (D7: a host integration versioned by the MCP protocol revision, \
         not by `tasqx: \"1\"`) on the grounds that the data an MCP host sees IS a frozen \
         method's result. A tool with a shape of its own makes that false — either route it \
         through `dispatch`, or extend this suite to freeze the MCP surface too and say so in \
         DESIGN.md §11."
    );
}

/// The machine-readable block of a `tools/call` result, parsed.
///
/// The LAST content block, not the first. `tool_ok` emits one text block;
/// `tool_ok_with_view` — the `task.get` tool, the one rendered surface — puts a
/// human markdown view first and the JSON second. Reading `[0]` would work
/// today for seventeen tools and quietly start checking a markdown table
/// against a JSON shape the day an eighteenth grows a view.
fn tool_call_json(call: &Value, label: &str) -> Value {
    assert_eq!(
        call["isError"],
        json!(false),
        "{label}: the tool answered isError. The content was {:?} — a fixture that stopped \
         producing a successful call checks no shape at all, so fix the case's setup rather than \
         this assertion.",
        call["content"]
    );
    let content = call["content"].as_array().unwrap_or_else(|| {
        panic!("{label}: a CallToolResult carries a `content` array, got {call}")
    });
    // The JSON block is the LAST one, and `tasqx_get_task` is allowed to omit
    // it: it is sent only when the caller asks (D151, which is why the loop
    // below asks), and over the response budget the transport spends it before
    // it spends annotations (D66). Every case in this suite is small enough to
    // stay under that budget and therefore still carries both blocks — which
    // is what keeps this guard live rather than quietly checking a view. D56
    // pre-committed to saying so if that ever changed:
    // a fixture that grows past the budget will land here as "does not parse",
    // and the answer is to shrink the fixture, never to read a different block.
    let text = content
        .last()
        .and_then(|b| b.get("text"))
        .and_then(Value::as_str)
        .unwrap_or_else(|| panic!("{label}: the last content block carries no text: {call}"));
    serde_json::from_str(text)
        .unwrap_or_else(|e| panic!("{label}: the tool's JSON block does not parse ({e}): {text}"))
}

/// The other half of the exclusion: what a tool hands back IS the frozen result.
///
/// [`every_mcp_tool_routes_through_a_frozen_json_api_method`] proves each tool
/// *names* a frozen method. That is not the same claim as "an MCP host receives
/// a frozen shape", and the gap between them is a live seam:
/// `McpServer::tools_call` already post-processes one method (`task.get`, which
/// gains a rendered view block), so nothing structural stops a second one from
/// renaming a key on the way out. A review proved the point by inserting a
/// `count` → `total` rename into the success arm — every conformance test stayed
/// green while the doc above went on asserting that the data a host sees is
/// `dispatch`'s result.
///
/// So: drive each tool through the real `tools/call` path with a case's own
/// fixture and params, and check what comes back against that case's frozen
/// shape. Params carry over verbatim because §7 maps tool arguments 1:1 onto the
/// method's params — the same property the tool-schema guard in
/// `src/mcp/tests/schema_params.rs` enforces — so this needs no second table of arguments to drift.
///
/// Driven from the LIVE `tools/list`, not from the source scan: a scan that
/// broke and returned nothing would make a scan-driven loop pass over zero
/// tools, which is the vacuous-green failure this project keeps paying for.
#[test]
fn every_mcp_tool_hands_back_the_frozen_result_of_its_method() {
    let methods = mcp_tool_methods();
    let all_cases = cases();
    let live = live_tool_names();
    assert!(
        !live.is_empty(),
        "tools/list advertised no tools, so this test checked nothing"
    );

    for tool in &live {
        let method = methods.get(tool).unwrap_or_else(|| {
            panic!("the source scan of src/mcp/tools/ has no method for the live tool `{tool}`")
        });
        // EVERY case for the method, not the first: `task.get` and `task.done`
        // each have two, and the second one is where the conditional keys live
        // (`spawned`, `tokens_hint`). Picking one would leave those unchecked on
        // the MCP path while reporting a tool covered.
        let matching: Vec<&Case> = all_cases.iter().filter(|c| c.method == method).collect();
        assert!(
            !matching.is_empty(),
            "the MCP tool `{tool}` routes to `{method}`, which no case in this suite covers — \
             every_frozen_method_is_covered should already be red, and if it is not then \
             `{method}` is not in PARAMS and this tool reaches something unfrozen"
        );

        for c in matching {
            let engine = Engine::open_in_memory().expect("in-memory store");
            let server = McpServer::new(&engine, Scope::Write).with_legacy_tools(true);
            let mut params = (c.setup)(&engine);
            // D151: the two rendered tools answer the view ALONE unless asked
            // for the machine block, so the block this suite checks has to be
            // asked for. `include_json` is transport-only (D72) — it never
            // reaches the method's params gate — so the result being checked
            // is still `dispatch`'s own, unaltered. A THIRD tool growing a
            // rendered view lands here as "the tool's JSON block does not
            // parse", which is the right way to find out.
            if matches!(
                tool.as_str(),
                "tasqx_get_task" | "tasqx_brief_task" | "tasqx_next"
            ) {
                if let Some(obj) = params.as_object_mut() {
                    obj.insert("include_json".to_string(), json!(true));
                }
            }
            // D152, the same seam one tool over: `tasqx_list_tasks` now
            // narrows a row the caller did not project, so the frozen FULL row
            // has to be asked for here. `fields: []` is the engine's own "no
            // restriction" (#76.1) and a real param, so unlike `include_json`
            // it reaches `dispatch` unaltered — the shape checked below is
            // still the method's own. A case that names its own `fields` is
            // left alone.
            if tool == "tasqx_list_tasks" {
                if let Some(obj) = params.as_object_mut() {
                    if !obj.contains_key("fields") {
                        obj.insert("fields".to_string(), json!([]));
                    }
                }
            }
            // D154, the same seam on the three memory reads: the transport now
            // drops a hit's `rank` and narrows a `memory.list` row, so the
            // frozen rows — `MEMORY_HIT_ROW` and `MEMORY_LIST_ROW` — have to
            // be asked for here. Both arguments are transport-only, like
            // `include_json` and unlike `fields`, so neither reaches the
            // params gate and what is checked below is still `dispatch`'s own
            // result.
            if matches!(tool.as_str(), "tasqx_search_memory" | "tasqx_brief_task") {
                if let Some(obj) = params.as_object_mut() {
                    obj.insert("include_rank".to_string(), json!(true));
                }
            }
            if tool == "tasqx_list_memory" {
                if let Some(obj) = params.as_object_mut() {
                    obj.insert("include_preview".to_string(), json!(true));
                }
            }
            // D167: `tasqx_add_tokens` pins `source` and `confidence` and
            // refuses them from the caller; the server fills in the same
            // self-report/medium pair this case sends, so the result checked
            // below is still `token.add`'s own.
            if tool == "tasqx_add_tokens" {
                if let Some(obj) = params.as_object_mut() {
                    obj.remove("source");
                    obj.remove("confidence");
                }
            }
            // D248: `tasqx_brief_task` pins `rulings` (the session got its
            // rulings in `initialize`), so the call goes without it and the
            // optional `rulings_section` is absent.
            if tool == "tasqx_brief_task" {
                if let Some(obj) = params.as_object_mut() {
                    obj.remove("rulings");
                }
            }
            // D186: `tasqx_start_timer` gains a `memory` block by default, so
            // the frozen `task.start` shape checked below has to ask this
            // ONE call not to carry it — the inverse of `include_json`
            // above, which asks a call to carry a block the default omits.
            if tool == "tasqx_start_timer" {
                if let Some(obj) = params.as_object_mut() {
                    obj.insert("include_memory".to_string(), json!(false));
                }
            }
            // D222: likewise `tasqx_complete_task` gains a `retro` block by default.
            if tool == "tasqx_complete_task" {
                if let Some(obj) = params.as_object_mut() {
                    obj.insert("include_retro".to_string(), json!(false));
                }
            }
            let response = server
                .handle_message(&json!({
                    "jsonrpc": "2.0",
                    "id": 1,
                    "method": "tools/call",
                    "params": { "name": tool, "arguments": params },
                }))
                .expect("tools/call is a request and yields a response");
            let label = format!("MCP tool {tool} -> {} ({})", c.method, c.note);
            let value = tool_call_json(&response["result"], &label);
            check_shape(&value, c.shape, &format!("{label}: result"));
        }
    }
}
