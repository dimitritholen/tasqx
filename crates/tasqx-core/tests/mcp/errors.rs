//! What a refusal says over MCP: its code, message and data, and a remedy that
//! names a tool an agent can call, a stale `_rev` included.

use crate::common::{engine, is_error, mcp_call as call};
use crate::tool_text;
use serde_json::json;
use tasqx_core::{McpServer, Scope};

#[test]
fn bad_ref_get_task_is_not_found_iserror() {
    let engine = engine();
    let server = McpServer::new(&engine, Scope::Write);
    let resp = call(&server, 1, "tasqx_get_task", json!({ "ref": 999999 }));
    assert!(is_error(&resp), "bad ref must yield isError");
    let msg = resp["result"]["content"][0]["text"].as_str().unwrap();
    assert!(
        msg.contains("not_found"),
        "message should carry the not_found code: {msg}"
    );
}

// ---- optimistic concurrency by default ---------------------------------------

#[test]
fn modify_pins_expected_rev_by_default() {
    let engine = engine();
    let server = McpServer::new(&engine, Scope::Write);

    // Create a task (starts at _rev 1).
    let added = call(
        &server,
        1,
        "tasqx_add_task",
        json!({ "title": "concurrency guard" }),
    );
    let short_id = tool_text(&added)["short_id"].as_i64().expect("short_id");

    // A modify with NO expected_rev supplied still succeeds — the server reads
    // the current _rev and pins it — advancing the task to _rev 2.
    let m1 = call(
        &server,
        2,
        "tasqx_modify_task",
        json!({ "ref": short_id, "set": { "priority": "M" } }),
    );
    assert!(!is_error(&m1), "default modify should succeed");
    assert_eq!(tool_text(&m1)["_rev"].as_i64(), Some(2));

    // A caller pinning a now-stale rev (simulating a human edit under it) gets a
    // conflict instead of a silent clobber — the §7 guarantee, model-visible.
    let stale = call(
        &server,
        3,
        "tasqx_modify_task",
        json!({ "ref": short_id, "set": { "priority": "L" }, "expected_rev": 1 }),
    );
    assert!(is_error(&stale), "stale expected_rev must conflict");
    let msg = stale["result"]["content"][0]["text"].as_str().unwrap();
    assert!(
        msg.contains("conflict"),
        "message should carry the conflict code: {msg}"
    );

    // D75: the surface an agent reads must say what this test just drove, and
    // it is guarded HERE, beside the behaviour, so wording and injection
    // cannot drift apart (D30's rule, applied to a description instead of a
    // table). The old description read "Pass expected_rev for optimistic
    // concurrency" — literally: omit it and the guard is off — the exact
    // inverse of the pinning asserted above, measured costing an agent 199
    // conflicts in 200 contended rounds it never opted into (field test
    // 2026-08-31, finding #7).
    let tools = server
        .handle_message(&json!({ "jsonrpc": "2.0", "id": 9, "method": "tools/list" }))
        .expect("tools/list answers");
    let modify = tools["result"]["tools"]
        .as_array()
        .expect("tools is an array")
        .iter()
        .find(|t| t["name"] == "tasqx_modify_task")
        .expect("tasqx_modify_task is listed");
    let description = modify["description"].as_str().expect("description");
    for load_bearing in [
        "omitted",
        "conflict",
        "re-read",
        "retry",
        "no way to opt out",
    ] {
        assert!(
            description.contains(load_bearing),
            "the tool description must state the injection and the retry it \
             expects — missing `{load_bearing}`: {description}"
        );
    }
    let guard = modify["inputSchema"]["properties"]["expected_rev"]["description"]
        .as_str()
        .expect("expected_rev has a description");
    assert!(
        guard.contains("Supplied by the server") && guard.contains("no last-writer-wins"),
        "`expected_rev` must not read as opt-in — the truth is the reverse: {guard}"
    );
}

// ---- structured errors carry code, message and data (audit #175) ------------

/// An MCP error result must carry the same `code`/`message`/`data` a
/// `tasqx api` caller gets, as `structuredContent`, not only as a substring of
/// the text block's `error [code]: message` prose.
///
/// Before this fix `data` (here, the project name a caller would need to
/// retry usefully) was dropped entirely on the way to an MCP client, and
/// `code` survived only as an undocumented regex target.
#[test]
fn an_mcp_error_carries_structured_code_message_and_data() {
    let engine = engine();
    let server = McpServer::new(&engine, Scope::Write);
    let resp = call(
        &server,
        1,
        "tasqx_add_task",
        json!({ "title": "x", "project": "no-such-project" }),
    );
    assert!(is_error(&resp), "an unknown project must refuse");
    let structured = &resp["result"]["structuredContent"];
    assert_eq!(
        structured["error"]["code"], "not_found",
        "structuredContent.error.code must carry the machine-readable code: {resp}"
    );
    assert_eq!(
        structured["error"]["data"]["name"], "no-such-project",
        "structuredContent.error.data must survive the trip over MCP: {resp}"
    );
    assert!(
        structured["error"]["message"]
            .as_str()
            .is_some_and(|m| !m.is_empty()),
        "structuredContent.error.message must not be empty: {resp}"
    );
    // The text block is unchanged — this is additive, not a replacement.
    let text = resp["result"]["content"][0]["text"].as_str().expect("text");
    assert!(text.starts_with("error [not_found]:"), "got: {text}");
}

// ---- MCP-surface error remedies name a tool an agent can call (audit #225.3) -

/// A `task.modify` refusal that tells the caller to use `task.start/stop/done`
/// is correct advice over `tasqx api` and wrong advice over MCP, where those
/// are not callable names. The MCP presentation must rewrite it to the tools
/// that actually exist on this surface.
#[test]
fn an_mcp_transition_refusal_names_mcp_tools_not_api_methods() {
    let engine = engine();
    engine.task_add(&json!({ "title": "t" })).expect("add");
    let server = McpServer::new(&engine, Scope::Write);
    let resp = call(
        &server,
        1,
        "tasqx_modify_task",
        json!({ "ref": 1, "set": { "status": "pending" } }),
    );
    assert!(is_error(&resp));
    let text = resp["result"]["content"][0]["text"].as_str().unwrap();
    assert!(
        !text.contains("task.start/stop/done"),
        "the refusal still names JSON-API method names an MCP agent cannot call: {text}"
    );
    assert!(
        text.contains("tasqx_start_task")
            && text.contains("tasqx_work stop")
            && text.contains("tasqx_complete_task"),
        "the refusal should name the real MCP tools: {text}"
    );
}

/// `require_live_project`'s refusal names `tasqx init NAME` — a CLI verb with
/// no MCP equivalent and no shell to run it in. Over MCP it must name the
/// tool that actually creates a project.
#[test]
fn an_mcp_missing_project_refusal_names_the_create_project_tool() {
    let engine = engine();
    let server = McpServer::new(&engine, Scope::Write);
    let resp = call(
        &server,
        1,
        "tasqx_add_task",
        json!({ "title": "x", "project": "no-such-project" }),
    );
    assert!(is_error(&resp));
    let text = resp["result"]["content"][0]["text"].as_str().unwrap();
    assert!(
        !text.contains("tasqx init"),
        "the refusal still names a CLI verb with no MCP equivalent: {text}"
    );
    // D291: the roster tool a default listing shows, not the hidden alias.
    assert!(
        text.contains("`tasqx_project` tool with `action: \"create\"`"),
        "the refusal should name the MCP tool that creates a project: {text}"
    );
}

// ---- a stale rev names the MCP retry, not the CLI's (#613) ------------------

/// `tasqx_modify_task` with a stale `expected_rev` answered `re-read with
/// "tasqx show 603 --json" and retry with --expected-rev 5` — a shell command
/// and a CLI flag, over a transport that has neither. The MCP rendering names
/// the tool and the parameter; the core message (what the CLI prints) keeps
/// the CLI's own vocabulary.
#[test]
fn an_mcp_stale_rev_conflict_names_get_task_and_expected_rev() {
    let engine = engine();
    engine.task_add(&json!({ "title": "t" })).expect("add");
    engine
        .task_modify(&json!({ "ref": 1, "set": { "priority": "H" } }))
        .expect("bump the rev");
    let server = McpServer::new(&engine, Scope::Write);
    let resp = call(
        &server,
        1,
        "tasqx_modify_task",
        json!({ "ref": 1, "set": { "priority": "M" }, "expected_rev": 1 }),
    );
    assert!(is_error(&resp));
    let text = resp["result"]["content"][0]["text"].as_str().unwrap();
    assert!(
        text.contains("tasqx_get_task") && text.contains("expected_rev 2"),
        "the MCP remedy must name the tool and parameter an agent has: {text}"
    );
    assert!(
        !text.contains("tasqx show") && !text.contains("--expected-rev"),
        "the MCP remedy still names the CLI: {text}"
    );

    let core = engine
        .task_modify(&json!({ "ref": 1, "set": { "priority": "M" }, "expected_rev": 1 }))
        .expect_err("stale");
    assert!(
        core.message.contains("tasqx show 1 --json") && core.message.contains("--expected-rev 2"),
        "the CLI rendering keeps the CLI's vocabulary: {}",
        core.message
    );
}

/// The same split for `memory.update`, which used to hard-code the MCP tool
/// name into the core message and so printed `tasqx_get_memory` on the CLI.
#[test]
fn a_stale_memory_rev_is_rendered_per_transport() {
    let engine = engine();
    let id = engine
        .memory_add(&json!({ "title": "t", "body": "b" }))
        .expect("add")["id"]
        .clone();
    engine
        .memory_update(&json!({ "id": id.clone(), "body": "b2" }))
        .expect("bump the rev");
    let stale = json!({ "id": id.clone(), "body": "b3", "expected_rev": 0 });

    let core = engine.memory_update(&stale).expect_err("stale");
    assert!(
        core.message.contains("tasqx memory show") && core.message.contains("--expected-rev 1"),
        "the CLI rendering names the CLI: {}",
        core.message
    );

    let server = McpServer::new(&engine, Scope::Write);
    let resp = call(&server, 1, "tasqx_update_memory", stale);
    assert!(is_error(&resp));
    let text = resp["result"]["content"][0]["text"].as_str().unwrap();
    assert!(
        text.contains("tasqx_browse get_memory") && text.contains("expected_rev 1"),
        "the MCP remedy names the tool: {text}"
    );
    assert!(!text.contains("--expected-rev"), "{text}");
}

/// D165 on D169: `tasqx_update_annotation` guards the same task `_rev` and
/// its stale-rev conflict is `task.modify`'s, so it gets the same MCP remedy.
#[test]
fn an_mcp_stale_rev_on_update_annotation_names_get_task_and_expected_rev() {
    let engine = engine();
    engine.task_add(&json!({ "title": "t" })).expect("add");
    let note = engine
        .annotation_add(&json!({ "ref": 1, "body": "first" }))
        .expect("note")["annotation"]["id"]
        .clone();
    let server = McpServer::new(&engine, Scope::Write);
    let resp = call(
        &server,
        1,
        "tasqx_update_annotation",
        json!({ "ref": 1, "annotation_id": note, "body": "second", "expected_rev": 1 }),
    );
    assert!(is_error(&resp));
    let text = resp["result"]["content"][0]["text"].as_str().unwrap();
    assert!(
        text.contains("tasqx_get_task") && text.contains("expected_rev 2"),
        "the MCP remedy must name the tool and parameter an agent has: {text}"
    );
    assert!(
        !text.contains("tasqx show") && !text.contains("--expected-rev"),
        "the MCP remedy still names the CLI: {text}"
    );
}
