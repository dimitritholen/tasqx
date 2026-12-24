//! Every link, tag or status an agent can set, it can take back: dependencies,
//! tags, reopening and cancelling.

use crate::common::{engine, is_error, mcp_call as call};
use crate::tool_text;
use serde_json::json;
use tasqx_core::{McpServer, Scope};

#[test]
fn add_dependency_tool_blocks_task_and_refuses_cycles() {
    let engine = engine();
    let server = McpServer::new(&engine, Scope::Write);

    let a = tool_text(&call(
        &server,
        1,
        "tasqx_add_task",
        json!({ "title": "design" }),
    ))["short_id"]
        .as_i64()
        .unwrap();
    let b = tool_text(&call(
        &server,
        2,
        "tasqx_add_task",
        json!({ "title": "implement" }),
    ))["short_id"]
        .as_i64()
        .unwrap();

    // b depends on a: b is now blocked and reports the edge.
    let dep = call(
        &server,
        3,
        "tasqx_add_dependency",
        json!({ "ref": b, "depends_on": a }),
    );
    assert!(!is_error(&dep), "dependency add failed: {dep}");
    let dep_body = tool_text(&dep);
    assert_eq!(dep_body["blocked"], true);
    assert_eq!(dep_body["depends_on"][0].as_i64(), Some(a));

    // The reverse edge would be a cycle: refused as a conflict, not applied.
    let cycle = call(
        &server,
        4,
        "tasqx_add_dependency",
        json!({ "ref": a, "depends_on": b }),
    );
    assert!(is_error(&cycle), "a cycle must be an isError result");
    let msg = cycle["result"]["content"][0]["text"].as_str().unwrap();
    assert!(
        msg.contains("conflict"),
        "cycle should be a conflict: {msg}"
    );

    // Completing a unblocks b — the dependency is live, not decorative.
    let done = call(&server, 5, "tasqx_complete_task", json!({ "ref": a }));
    assert_eq!(tool_text(&done)["unblocked"][0].as_i64(), Some(b));
}

// ---- the corrective half of every exposed pair --------------------------------

/// An agent that can add a tag can take one off again.
///
/// The MCP surface was additive-only: `tag.add`, `dependency.add` and the
/// completion were reachable and their inverses were not, so an agent that
/// filed something wrong could describe the mistake and never undo it.
#[test]
fn untag_removes_what_tag_added() {
    let engine = engine();
    let server = McpServer::new(&engine, Scope::Write);
    engine
        .task_add(&json!({ "title": "mislabelled" }))
        .expect("add");

    call(
        &server,
        1,
        "tasqx_tag_task",
        json!({ "ref": 1, "tags": ["api", "typo"] }),
    );
    let out = call(
        &server,
        2,
        "tasqx_untag_task",
        json!({ "ref": 1, "tags": ["typo"] }),
    );
    assert!(!is_error(&out));
    let tags = tool_text(&out)["tags"]
        .as_array()
        .expect("the resulting set")
        .clone();
    assert_eq!(tags, vec![json!("api")]);
}

/// The published `tasqx_untag_task` description must say what D52 actually
/// does — `not_found`, all-or-nothing — not its opposite (audit #170).
///
/// Before this fix the description read "Removing a tag the task does not
/// carry is not an error", which is the exact behaviour D52 refused: an
/// agent designing a tag-sync routine against that sentence would fire
/// `tag.remove` over a union of tags and read a miss as a harmless no-op,
/// when the real contract removes nothing and errors.
#[test]
fn untag_task_description_matches_d52_rather_than_contradicting_it() {
    let engine = engine();
    let server = McpServer::new(&engine, Scope::Write).with_legacy_tools(true);
    let listed = server
        .handle_message(&json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }))
        .expect("tools/list is a request");
    let tools = listed["result"]["tools"].as_array().expect("tools array");
    let untag = tools
        .iter()
        .find(|t| t["name"] == "tasqx_untag_task")
        .expect("tasqx_untag_task is listed");
    let desc = untag["description"].as_str().expect("a description");
    assert!(
        !desc.contains("is not an error"),
        "the description still claims the opposite of D52: {desc}"
    );
    assert!(
        desc.contains("not_found") && desc.to_lowercase().contains("all"),
        "the description should name the real contract (not_found, all-or-nothing): {desc}"
    );
}

/// A dependency added by mistake blocks the task forever unless it can be cut.
#[test]
fn remove_dependency_unblocks_what_add_dependency_blocked() {
    let engine = engine();
    let server = McpServer::new(&engine, Scope::Write);
    engine
        .task_add(&json!({ "title": "blocker" }))
        .expect("add");
    engine
        .task_add(&json!({ "title": "dependent" }))
        .expect("add");

    let blocked = tool_text(&call(
        &server,
        1,
        "tasqx_add_dependency",
        json!({ "ref": 2, "depends_on": 1 }),
    ));
    assert_eq!(blocked["blocked"], json!(true));

    let out = call(
        &server,
        2,
        "tasqx_remove_dependency",
        json!({ "ref": 2, "depends_on": 1 }),
    );
    assert!(!is_error(&out));
    let after = tool_text(&out);
    assert_eq!(after["blocked"], json!(false));
    assert_eq!(after["depends_on"].as_array().unwrap().len(), 0);
}

/// Completion and cancellation both had reachable destructive halves and no
/// inverse: `task.modify status:cancelled` is exposed by design (§7) and
/// `task.reopen` was not, so an agent could close a task it should not have and
/// had no way back.
#[test]
fn reopen_undoes_a_completion_and_a_cancellation() {
    let engine = engine();
    let server = McpServer::new(&engine, Scope::Write);
    engine
        .task_add(&json!({ "title": "closed too early" }))
        .expect("add");
    engine
        .task_add(&json!({ "title": "cancelled too early" }))
        .expect("add");

    call(&server, 1, "tasqx_complete_task", json!({ "ref": 1 }));
    let reopened = tool_text(&call(&server, 2, "tasqx_reopen_task", json!({ "ref": 1 })));
    assert_eq!(reopened["status"], json!("pending"));

    call(
        &server,
        3,
        "tasqx_modify_task",
        json!({ "ref": 2, "set": { "status": "cancelled" } }),
    );
    let back = tool_text(&call(&server, 4, "tasqx_reopen_task", json!({ "ref": 2 })));
    assert_eq!(back["status"], json!("pending"));
}

/// D114: `task.cancel` was on `UNEXPOSED_METHODS` (its reasoning: already
/// reachable via `tasqx_modify_task status:cancelled`) until the MCP tool's
/// discoverability gap — no status enum on `tasqx_modify_task`'s schema — was
/// judged to outweigh that. This is the same round trip the read-only
/// `task.modify status:cancelled` path already had, now via the purpose-built
/// tool, and it exercises the D11 unblock cascade `tasqx_complete_task`
/// already reports for the analogous close.
#[test]
fn cancel_tool_closes_a_task_and_reports_the_unblock_cascade() {
    let engine = engine();
    let server = McpServer::new(&engine, Scope::Write);
    engine
        .task_add(&json!({ "title": "blocker" }))
        .expect("add");
    engine
        .task_add(&json!({ "title": "blocked" }))
        .expect("add");
    engine
        .dependency_add(&json!({ "ref": 2, "depends_on": 1 }))
        .expect("dependency_add");

    let cancelled = tool_text(&call(&server, 1, "tasqx_cancel_task", json!({ "ref": 1 })));
    assert_eq!(cancelled["status"], json!("cancelled"));
    let unblocked = cancelled["unblocked"].as_array().expect("unblocked array");
    assert_eq!(unblocked.len(), 1, "{cancelled:?}");

    // A task that is already terminal is a conflict, not a silent no-op.
    let out = call(&server, 2, "tasqx_cancel_task", json!({ "ref": 1 }));
    assert!(is_error(&out), "re-cancelling a cancelled task must error");
}

/// The tool used to be absent entirely (D67); this guards the other direction
/// of D114's narrowing — it must not still be excused in `UNEXPOSED_METHODS`
/// now that it ships a tool.
#[test]
fn cancel_is_no_longer_excused_as_unexposed() {
    let engine = engine();
    let server = McpServer::new(&engine, Scope::Write);
    let tools = server
        .handle_message(&json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }))
        .expect("tools/list is a request");
    let names: Vec<&str> = tools["result"]["tools"]
        .as_array()
        .expect("tools array")
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert!(
        names.contains(&"tasqx_modify_task"),
        "task.cancel must be exposed, not excused: {names:?}"
    );
    // D291: as `tasqx_modify_task` action `cancel`.
    let modify = tools["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "tasqx_modify_task")
        .unwrap();
    let actions = &modify["inputSchema"]["properties"]["action"]["enum"];
    assert!(
        actions.as_array().unwrap().contains(&json!("cancel")),
        "{actions}"
    );
}

/// D375: a second count adds to the first, and `correct` is how an agent takes
/// its own wrong one back, also one that it gave with the completion. Another
/// connection is another holder, until it passes the `actor` of the first.
#[test]
fn add_tokens_with_correct_replaces_the_callers_own_count() {
    let engine = engine();
    let server = McpServer::new(&engine, Scope::Write);
    engine.task_add(&json!({ "title": "t" })).expect("add");
    let done = json!({ "ref": "1", "tokens": { "input_tokens": 4200, "tool": "t" } });
    call(&server, 1, "tasqx_complete_task", done);
    let fix = |server: &McpServer, more: serde_json::Value| {
        let mut args = json!({ "action": "add_tokens", "ref": "1", "correct": true,
                               "tokens": { "input_tokens": 100, "tool": "t" } });
        if more.is_string() {
            args["actor"] = more;
        }
        call(server, 2, "tasqx_work", args)
    };
    let counts = || {
        let task = engine.task_get(&json!({ "ref": 1 })).expect("task");
        let rows = task["tokens"].as_array().expect("tokens").clone();
        rows.iter()
            .map(|m| m["input_tokens"].clone())
            .collect::<Vec<_>>()
    };

    let other = McpServer::new(&engine, Scope::Write);
    let refused = fix(&other, json!(null));
    assert!(is_error(&refused), "{refused}");
    assert_eq!(counts(), [4200]);

    let fixed = fix(&server, json!(null));
    assert!(!is_error(&fixed), "{fixed}");
    let answer = tool_text(&fixed);
    assert_eq!(answer["replaced"][0]["input_tokens"], 4200, "{answer}");
    assert_eq!(counts(), [100]);

    let text = refused["result"]["content"][0]["text"].as_str().unwrap();
    let mut holders = text.split('`').filter(|w| w.starts_with("mcp:"));
    let first = holders.next_back().expect("the refusal names the holder");
    assert!(!is_error(&fix(&other, json!(first))));
}
