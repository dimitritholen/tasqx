//! What `tools/list` advertises: its snapshot, its size, the behaviour hints and
//! the facts the descriptions must carry.

use crate::common::engine;
use serde_json::{json, Value};
use tasqx_core::{McpServer, Scope};

/// Every tool the running server advertises, name -> annotations.
pub(super) fn listed_annotations() -> Vec<(String, Value)> {
    let engine = engine();
    // The earlier tools carry the per-action hints the roster derives its
    // own from (D291), so they are what this reads.
    let server = McpServer::new(&engine, Scope::Write).with_legacy_tools(true);
    let listed = server
        .handle_message(&json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }))
        .expect("tools/list is a request");
    listed["result"]["tools"]
        .as_array()
        .expect("tools array")
        .iter()
        .map(|t| {
            (
                t["name"].as_str().expect("a name").to_string(),
                t["annotations"].clone(),
            )
        })
        .collect()
}

/// D68: `destructiveHint` and `idempotentHint` stop being `write` under two
/// other names.
///
/// The emission was `"destructiveHint": s.write` with `idempotentHint` hard
/// false, so all fourteen writes carried one pair and a host gating on
/// `destructiveHint` gated every write or none — which is not a gate, and it
/// is the gate D64 chose as `tasqx_remove_memory`'s only safeguard.
///
/// Asserted as *distinctions* rather than as a table of nineteen literals: a
/// second copy of the table would have to be edited in lockstep with the thing
/// it checks, which is the drift this repository keeps paying for.
#[test]
fn the_behaviour_hints_are_not_the_write_flag_under_another_name() {
    let tools = listed_annotations();
    let hint = |name: &str, key: &str| -> bool {
        tools
            .iter()
            .find(|(n, _)| n == name)
            .unwrap_or_else(|| panic!("tool {name} is listed"))
            .1[key]
            .as_bool()
            .unwrap_or_else(|| panic!("{name}.{key} is a boolean"))
    };

    // A write that is additive, and a write that destroys. If these ever agree
    // the hint has collapsed back into the write flag.
    assert!(
        !hint("tasqx_add_task", "destructiveHint"),
        "creating a task is additive"
    );
    assert!(
        hint("tasqx_remove_memory", "destructiveHint"),
        "a permanent, un-undoable removal is the destructive case D64 named"
    );

    // Append-only writes are additive; the correctives are not.
    for additive in [
        "tasqx_add_task",
        // D291: `tasqx_annotate_task` now also updates a note in place, so
        // its derived hint is destructive; adding a note is still additive.
        "tasqx_add_note",
        "tasqx_add_memory",
        "tasqx_add_dependency",
        "tasqx_tag_task",
        "tasqx_start_timer",
        "tasqx_stop_timer",
        "tasqx_create_project",
    ] {
        assert!(
            !hint(additive, "destructiveHint"),
            "`{additive}` only adds to the store"
        );
        assert!(
            !hint(additive, "readOnlyHint"),
            "`{additive}` is still a write"
        );
    }
    for corrective in [
        "tasqx_remove_memory",
        "tasqx_untag_task",
        "tasqx_remove_dependency",
        "tasqx_reopen_task",
        "tasqx_modify_task",
        "tasqx_complete_task",
    ] {
        assert!(
            hint(corrective, "destructiveHint"),
            "`{corrective}` overwrites or removes what the store already held"
        );
    }

    // A read is never destructive, and repeating one changes nothing.
    for (name, ann) in &tools {
        if ann["readOnlyHint"].as_bool() == Some(true) {
            assert_eq!(
                ann["destructiveHint"],
                json!(false),
                "read tool `{name}` cannot be destructive"
            );
            assert_eq!(
                ann["idempotentHint"],
                json!(true),
                "read tool `{name}` has no effect to repeat"
            );
        }
    }

    // `idempotentHint` distinguishes too: set-shaped writes converge, appends
    // do not.
    assert!(
        hint("tasqx_tag_task", "idempotentHint"),
        "attaching a tag the task already carries changes nothing"
    );
    assert!(
        !hint("tasqx_annotate_task", "idempotentHint"),
        "every annotation is a new row"
    );
}

// ---- the roster's own size is a per-prompt cost (D155) ----------------------

/// `tools/list` is paid on EVERY prompt by a client that does not defer tool
/// schemas — Codex, Gemini and most others inject the whole block — so the
/// roster's serialized size is a budget, not a detail.
///
/// Measured 2026-09-16 with a `tools/list` handshake against this build:
/// 29 tools, **30,897 bytes** for `result.tools` serialized compact, the
/// largest single entry 2,679 bytes (`tasqx_complete_task`) and the largest
/// `description` 498 bytes. Before D155 the same measurement read 42,737
/// bytes, with descriptions up to 1,034 bytes.
///
/// The bounds are deliberately close to the measurement: they exist to catch
/// the essay creeping back, which is how the 42 KB accumulated in the first
/// place. Re-measure with the pipeline in D155 before raising one, and raise
/// it because a tool was ADDED, not because a description grew.
/// D165 added `tasqx_update_annotation` and raised the roster cap by 1 KB for
/// it; the per-tool caps did not move.
///
/// D167 added `tasqx_add_tokens` (1,226 bytes) and the `total_tokens`
/// argument on `tasqx_complete_task`. Measured with both tools present: 31
/// tools, 34,000 bytes, so the roster cap moved from 32,768 to 34,304.
///
/// D166 added `tasqx_adjust_tracked`. Measured with it beside D165's and
/// D167's tools: 32 tools, 34,704 bytes, so the cap moved from 34,304 to
/// 34,816.
///
/// D186 added `include_memory` to `tasqx_start_timer`. Measured beside every
/// tool above: 32 tools, 34,946 bytes, so the cap moved from 34,816 to
/// 35,072.
///
/// D196 added `mode` and `min_similarity` to `tasqx_search_memory`, and the
/// meaning half of search to its description and the server instructions.
/// Measured beside every tool above: 32 tools, 35,434 bytes, so the cap moved
/// from 35,072 to 35,584.
///
/// D211 added `tasqx_move_annotation` and widened `annotation_id` on the two
/// tools beside it. Measured beside every tool above: 33 tools, 36,392 bytes,
/// so the cap moved from 35,584 to 36,608.
///
/// D213 added `tasqx_next` and the `checks` and `depends_on` arguments on
/// `tasqx_add_task`. Measured beside every tool above: 34 tools, 37,947 bytes,
/// so the cap moved from 36,608 to 38,016.
///
/// D220 added `annotations_limit` and `annotations_offset` to
/// `tasqx_brief_task`. Measured beside every tool above: 34 tools, 38,268
/// bytes, so the cap moved from 38,016 to 38,272.
///
/// D222 added `include_retro` to `tasqx_complete_task` (and dropped a sentence
/// from its `force` description to keep that entry under the 3,072-byte
/// per-tool cap). Measured beside every tool above: 34 tools, 38,310 bytes,
/// so the cap moved from 38,272 to 38,400.
///
/// D237 added the `similar` sentence to `tasqx_add_task` and
/// `tasqx_add_memory`. Measured beside every tool above: 34 tools, 38,477
/// bytes, so the cap moved from 38,400 to 38,528.
/// D236 added `tasqx_claim_task` and `tasqx_release_task`, and `actor` on
/// `tasqx_list_tasks` and `tasqx_next`. Measured beside every tool above: 36
/// tools, 39,516 bytes, so the cap moved from 38,400 to 39,552. Its review
/// added `force` on `tasqx_release_task` and the stable-holder advice on three
/// `actor`s: 36 tools, 39,756 bytes, so the cap moved to 39,808. Its third
/// review added `actor` on the three closing tools and `force` on cancel and
/// modify (D236): 36 tools, 40,038 bytes, so the cap moved to 40,064. The
/// fourth split `force_claim` from `force`, put `actor`/`force_claim` on
/// `tasqx_stop_timer` and said the reconnect lockout on `tasqx_claim_task`
/// (two `tasqx_complete_task` properties went undescribed to keep its entry
/// under the per-tool cap): 36 tools, 40,383 bytes, so the cap moved to 40,448.
/// Its eighth added `expected_rev` on claim and release and the same-`actor`
/// advice; measured beside D237: 36 tools, 40,723 bytes, so 40,832.
///
/// D238 added `tasqx_triage_task` and the `status`, `discovered_from` and
/// `client` arguments on `tasqx_add_task` (whose description was tightened to
/// stay under the per-tool cap). Measured beside every tool above: 37 tools,
/// 41,679 bytes, so the cap moved from 40,832 to 41,728. Its second review
/// added `actor` and `force_claim` on `tasqx_triage_task` (D236's claim guard
/// on decline and duplicate): 37 tools, 41,818 bytes, so 41,856.
///
/// D241 added the five note tools. Measured beside every tool above: 42
/// tools, 45,323 bytes, so the cap moved from 41,856 to 45,568. Its addendum
/// added `tasqx_get_note` and `max_body_bytes` on `tasqx_list_notes`: 43
/// tools, 46,060 bytes, so 46,080. Its review said on both note tools not to
/// write a cut body back: 46,179 bytes, so 46,208.
///
/// The floor is not zero. With every `description` key removed from the roster
/// the same serialization is 11,597 bytes of schema skeleton — property names,
/// `type`, the closed `enum` lists D30 renders from the engine's own consts,
/// and the MCP `annotations` hints — none of which is prose that can be cut.
/// That is why the per-entry bound is thousands and not hundreds: a tool with
/// nine parameters costs ~1 KB before it says anything at all.
#[test]
fn the_whole_tool_roster_stays_inside_its_per_prompt_budget() {
    const MAX_DESCRIPTION: usize = 800;
    const MAX_ENTRY: usize = 3_072;
    const MAX_ROSTER: usize = 46_208;

    let engine = engine();
    let server = McpServer::new(&engine, Scope::Write);
    let listed = server
        .handle_message(&json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }))
        .expect("tools/list is a request");
    let tools = listed["result"]["tools"].as_array().expect("tools array");

    for tool in tools {
        let name = tool["name"].as_str().expect("every tool is named");
        let described = tool["description"]
            .as_str()
            .expect("every tool carries a description")
            .len();
        assert!(
            described <= MAX_DESCRIPTION,
            "`{name}`'s description is {described} bytes, over the {MAX_DESCRIPTION}-byte \
             cap (D155). A description states the contract and cites the D-number; the \
             reasoning behind the rule belongs in DESIGN.md §12."
        );
        let entry = serde_json::to_string(tool)
            .expect("a tool entry serializes")
            .len();
        assert!(
            entry <= MAX_ENTRY,
            "`{name}` serializes to {entry} bytes, over the {MAX_ENTRY}-byte per-tool cap \
             (D155). Its parameter descriptions are the half of that cost that is prose."
        );
    }

    let roster = serde_json::to_string(tools)
        .expect("the roster serializes")
        .len();
    assert!(
        roster <= MAX_ROSTER,
        "`result.tools` serializes to {roster} bytes, over the {MAX_ROSTER}-byte roster cap \
         (D155) — about {} tokens on every prompt of every client that does not defer tool \
         schemas.",
        roster / 4
    );
}

// ---- schema descriptions carry facts the audit found missing ----------------

/// `tasqx_summary`'s `metrics` param was the only property on the whole
/// surface with no `description` at all, and it is the one param that
/// controls whether a summary is a bare headcount or the full report (audit
/// #189).
#[test]
fn summary_metrics_schema_names_its_own_default() {
    let engine = engine();
    let server = McpServer::new(&engine, Scope::Write).with_legacy_tools(true);
    let listed = server
        .handle_message(&json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }))
        .expect("tools/list is a request");
    let tools = listed["result"]["tools"].as_array().expect("tools array");
    let summary = tools
        .iter()
        .find(|t| t["name"] == "tasqx_summary")
        .expect("tasqx_summary is listed");
    let desc = summary["inputSchema"]["properties"]["metrics"]["description"]
        .as_str()
        .unwrap_or_default();
    assert!(
        !desc.is_empty(),
        "`metrics` must document that it is opt-in, since omitting it silently drops every \
         metric but `count`"
    );
}

/// `memory.search`'s `rank` is FTS5's raw bm25 score, where LOWER is BETTER —
/// the opposite of most scoring conventions — and nothing said so (audit
/// #225.12).
#[test]
fn search_memory_description_names_the_rank_direction() {
    let engine = engine();
    let server = McpServer::new(&engine, Scope::Write);
    let listed = server
        .handle_message(&json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }))
        .expect("tools/list is a request");
    let tools = listed["result"]["tools"].as_array().expect("tools array");
    let search = tools
        .iter()
        .find(|t| t["name"] == "tasqx_search_memory")
        .expect("tasqx_search_memory is listed");
    let desc = search["description"].as_str().unwrap_or_default();
    assert!(
        desc.to_lowercase().contains("lower") || desc.to_lowercase().contains("negative"),
        "the description must say which direction of `rank` is better: {desc}"
    );
}

/// The three tools that read or write the `standing` flag (D156) must
/// advertise it with a real description, not a bare boolean.
#[test]
fn memory_tools_document_the_standing_flag() {
    let engine = engine();
    let server = McpServer::new(&engine, Scope::Write).with_legacy_tools(true);
    let listed = server
        .handle_message(&json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }))
        .expect("tools/list is a request");
    let tools = listed["result"]["tools"].as_array().expect("tools array");

    for name in [
        "tasqx_add_memory",
        "tasqx_update_memory",
        "tasqx_list_memory",
    ] {
        let tool = tools
            .iter()
            .find(|t| t["name"] == name)
            .unwrap_or_else(|| panic!("{name} is listed"));
        let standing = &tool["inputSchema"]["properties"]["standing"];
        assert_eq!(
            standing["type"],
            json!("boolean"),
            "`{name}`'s `standing` param must be a boolean: {standing}"
        );
        assert!(
            !standing["description"]
                .as_str()
                .unwrap_or_default()
                .is_empty(),
            "`{name}`'s `standing` param must carry a description: {standing}"
        );
    }
}

/// The two parameters that together decide how much history a page buys —
/// `annotations_limit` and `include_json` — must cross-reference each other,
/// since the one that leads a caller into the trap never used to mention the
/// one that governs the other half of the spend (audit #225.13).
///
/// The direction flipped with D151: `include_json: false` used to be the
/// escape from a duplicate the caller got by default, and now the duplicate is
/// what `include_json: true` buys at the history's expense. Either way the
/// page-size description has to name it, which is what this asserts.
#[test]
fn annotations_limit_description_names_include_json_as_the_other_spend() {
    let engine = engine();
    let server = McpServer::new(&engine, Scope::Write);
    let listed = server
        .handle_message(&json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }))
        .expect("tools/list is a request");
    let tools = listed["result"]["tools"].as_array().expect("tools array");
    let get_task = tools
        .iter()
        .find(|t| t["name"] == "tasqx_get_task")
        .expect("tasqx_get_task is listed");
    let desc = get_task["inputSchema"]["properties"]["annotations_limit"]["description"]
        .as_str()
        .unwrap_or_default();
    assert!(
        desc.contains("include_json"),
        "`annotations_limit`'s description should name `include_json` as the other claim on \
         the same budget: {desc}"
    );
}

/// `tasqx_create_project` gives the agent nothing to act on: the new project
/// is not the default and there is no MCP tool to change that. The
/// description must say so rather than leave the agent to discover it by a
/// failed `tasqx_add_task` (audit #225's item 2).
#[test]
fn create_project_description_says_it_is_never_the_default() {
    let engine = engine();
    let server = McpServer::new(&engine, Scope::Write).with_legacy_tools(true);
    let listed = server
        .handle_message(&json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }))
        .expect("tools/list is a request");
    let tools = listed["result"]["tools"].as_array().expect("tools array");
    let create = tools
        .iter()
        .find(|t| t["name"] == "tasqx_create_project")
        .expect("tasqx_create_project is listed");
    let desc = create["description"].as_str().unwrap_or_default();
    assert!(
        desc.to_lowercase().contains("default") && desc.contains("project"),
        "the description should say the new project does not become the default: {desc}"
    );
}

// ---- tools/list snapshot -------------------------------------------------------

/// The whole advertised tool surface, both scopes, as the bytes `tools/list`
/// answers: every name, description, input schema and annotation, in order.
///
/// It pins what a client reads, so a refactor of how the specs are built
/// (#43 split one 1,490-line table into a fn per tool) cannot move a byte of
/// it unseen. A deliberate surface change re-blesses it: run this test with
/// `TASQX_MCP_BLESS=1`, then review the fixture's diff as the change it is.
const TOOLS_LIST_SNAPSHOT: &str = include_str!("../fixtures/mcp-tools-list.json");

#[test]
fn tools_list_matches_its_snapshot_byte_for_byte() {
    let engine = engine();
    let mut scopes = serde_json::Map::new();
    for (name, scope) in [("read", Scope::Read), ("write", Scope::Write)] {
        let listed = McpServer::new(&engine, scope)
            .handle_message(&json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }))
            .expect("tools/list is a request");
        scopes.insert(name.to_string(), listed["result"].clone());
    }
    let mut got = serde_json::to_string_pretty(&Value::Object(scopes)).unwrap();
    got.push('\n');
    if std::env::var_os("TASQX_MCP_BLESS").is_some() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/mcp-tools-list.json"
        );
        std::fs::write(path, &got).expect("write the tools/list snapshot");
        return;
    }
    // A CRLF checkout changes only line ends: JSON escapes every `\r` inside a
    // string, so stripping the raw ones compares the same document.
    let want = TOOLS_LIST_SNAPSHOT.replace("\r\n", "\n");
    if want != got {
        let at = want
            .lines()
            .zip(got.lines())
            .position(|(w, g)| w != g)
            .unwrap_or_else(|| want.lines().count().min(got.lines().count()));
        panic!(
            "tools/list moved from its snapshot at line {}:\n  want: {}\n  got:  {}\n\
             Re-bless with TASQX_MCP_BLESS=1 only if the change is meant.",
            at + 1,
            want.lines().nth(at).unwrap_or("<end>"),
            got.lines().nth(at).unwrap_or("<end>"),
        );
    }
}
