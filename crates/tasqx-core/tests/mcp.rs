//! Tests for the bundled MCP server (DESIGN.md §7, §12-D7).
//!
//! These drive the pure `McpServer::handle_message` function directly against a
//! real in-memory Engine — no stdio piping — exercising the initialize
//! handshake, tools/list, tools/call, scope enforcement, and ApiError
//! passthrough as `isError` results.

mod common;

use common::{engine, is_error, mcp_call as call};
use serde_json::{json, Value};
use tasqx_core::{Engine, McpServer, Scope};

/// Extract and parse the first text-content block of a tools/call result.
fn tool_text(result: &Value) -> Value {
    let text = result["result"]["content"][0]["text"]
        .as_str()
        .expect("tools/call result carries text content");
    serde_json::from_str(text).unwrap_or(Value::String(text.to_string()))
}

/// Parse the machine-readable JSON block of a tools/call result.
///
/// `tasqx_get_task` leads with the rendered markdown view and carries its JSON
/// behind it, so for that one tool the JSON is the LAST block, not the first.
/// Every other tool returns a single block, where first and last coincide —
/// which is why this is a separate helper and `tool_text` still pins "block
/// zero is the JSON" for all of them.
fn tool_json(result: &Value) -> Value {
    let text = result["result"]["content"]
        .as_array()
        .and_then(|c| c.last())
        .and_then(|b| b["text"].as_str())
        .expect("tools/call result carries text content");
    serde_json::from_str(text).unwrap_or(Value::String(text.to_string()))
}

// ---- full protocol sequence --------------------------------------------------

#[test]
fn full_protocol_sequence() {
    let engine = engine();
    let server = McpServer::new(&engine, Scope::Write);

    // 1. initialize
    let init = server
        .handle_message(&json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": {
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": { "name": "test-harness", "version": "0.0.0" }
            }
        }))
        .expect("initialize is a request");
    assert_eq!(init["jsonrpc"], "2.0");
    assert_eq!(init["id"], 1);
    assert_eq!(init["result"]["serverInfo"]["name"], "tasqx");
    assert!(init["result"]["serverInfo"]["version"].is_string());
    assert!(init["result"]["protocolVersion"].is_string());
    // capabilities.tools must be present (an object).
    assert!(init["result"]["capabilities"]["tools"].is_object());
    // …and the handshake carries the workflow, not just the inventory.
    assert!(init["result"]["instructions"].is_string());

    // 2. notifications/initialized — a notification yields NO response.
    let note = server.handle_message(&json!({
        "jsonrpc": "2.0", "method": "notifications/initialized"
    }));
    assert!(note.is_none(), "notifications must not produce a response");

    // 3. tools/list — the sixteen roster tools (D291), each with an inputSchema.
    let listed = server
        .handle_message(&json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }))
        .expect("tools/list is a request");
    let tools = listed["result"]["tools"].as_array().expect("tools array");
    assert_eq!(tools.len(), 16, "expected 16 tools");
    assert!(tools.iter().any(|t| t["name"] == "tasqx_next"));
    let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    for expected in [
        "tasqx_list_tasks",
        "tasqx_get_task",
        "tasqx_search_memory",
        "tasqx_report",
        "tasqx_browse",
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
    ] {
        assert!(names.contains(&expected), "missing tool {expected}");
    }
    for t in tools {
        assert_eq!(
            t["inputSchema"]["type"], "object",
            "tool {} must have an object inputSchema",
            t["name"]
        );
    }
    // Reads are read-only; `destructiveHint` is a per-tool fact and NOT the
    // write flag restated (D68). Creating a task is additive.
    let get_add = |n: &str| tools.iter().find(|t| t["name"] == n).unwrap().clone();
    assert_eq!(
        get_add("tasqx_add_task")["annotations"]["destructiveHint"],
        false,
        "creating a task is additive: labelling it destructive is what made the hint          indistinguishable from `readOnlyHint` and cost the host its gate"
    );
    assert_eq!(
        get_add("tasqx_remove")["annotations"]["destructiveHint"],
        true
    );
    assert_eq!(
        get_add("tasqx_list_tasks")["annotations"]["readOnlyHint"],
        true
    );

    // 4. tools/call tasqx_add_task
    let added = call(
        &server,
        3,
        "tasqx_add_task",
        json!({ "title": "Ship the v1 JSON API freeze", "priority": "H" }),
    );
    assert!(!is_error(&added));
    let added_body = tool_text(&added);
    let short_id = added_body["short_id"]
        .as_i64()
        .expect("short_id in add result");

    // 5. tools/call tasqx_list_tasks — the added task appears.
    let listed_tasks = call(
        &server,
        4,
        "tasqx_list_tasks",
        json!({ "filter": "status:pending" }),
    );
    assert!(!is_error(&listed_tasks));
    let body = tool_text(&listed_tasks);
    let titles: Vec<&str> = body["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["title"].as_str().unwrap_or(""))
        .collect();
    assert!(
        titles.contains(&"Ship the v1 JSON API freeze"),
        "added task should appear in the list"
    );

    // 6. tools/call tasqx_complete_task
    let done = call(
        &server,
        5,
        "tasqx_complete_task",
        json!({ "ref": short_id }),
    );
    assert!(!is_error(&done));
    let done_body = tool_text(&done);
    assert_eq!(done_body["status"], "done");
}

// ---- unknown method ----------------------------------------------------------

#[test]
fn unknown_method_is_jsonrpc_error() {
    let engine = engine();
    let server = McpServer::new(&engine, Scope::Write);
    let resp = server
        .handle_message(&json!({ "jsonrpc": "2.0", "id": 9, "method": "resources/list" }))
        .expect("a request yields a response");
    assert_eq!(resp["id"], 9);
    assert_eq!(resp["error"]["code"], -32601);
    assert!(resp.get("result").is_none());
}

// ---- scope enforcement -------------------------------------------------------

#[test]
fn read_scope_rejects_writes_and_does_not_mutate() {
    let engine = engine();
    let server = McpServer::new(&engine, Scope::Read);

    // A write tool under read scope => isError, no mutation.
    let attempt = call(
        &server,
        1,
        "tasqx_add_task",
        json!({ "title": "should not exist" }),
    );
    assert!(is_error(&attempt), "write under read scope must be isError");
    let msg = attempt["result"]["content"][0]["text"].as_str().unwrap();
    assert!(msg.contains("read-only") || msg.contains("write scope"));

    // A read tool is still allowed, and shows nothing was created.
    let listed = call(
        &server,
        2,
        "tasqx_list_tasks",
        json!({ "filter": "status:pending" }),
    );
    assert!(!is_error(&listed));
    let body = tool_text(&listed);
    assert_eq!(
        body["count"].as_i64().unwrap(),
        0,
        "no task should have been created"
    );
}

// ---- ApiError passthrough ----------------------------------------------------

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

// ---- tools/list is scope-filtered --------------------------------------------

#[test]
fn read_scope_tools_list_hides_write_tools() {
    let engine = engine();
    let server = McpServer::new(&engine, Scope::Read);
    let listed = server
        .handle_message(&json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }))
        .expect("tools/list is a request");
    let tools = listed["result"]["tools"].as_array().expect("tools array");
    // A read-only session advertises only the nine read tools — including all
    // three memory readers: a read-only agent may consult knowledge (D41), D71
    // made "consult" mean the document rather than an excerpt of it, and #133
    // added browsing to that same read-only set. D137's `tasqx_outcomes` joined
    // them for the same reason: an agent that cannot write should still be able
    // to see its own record, and D136's `tasqx_brief_task` for the reason
    // beside it — orienting is a read. D241's `tasqx_list_notes` and
    // `tasqx_get_note` are reads. D291 folds them into six read tools.
    assert_eq!(tools.len(), 6, "read scope should list only the read tools");
    for t in tools {
        assert_eq!(
            t["annotations"]["readOnlyHint"], true,
            "read scope must not advertise a write tool: {}",
            t["name"]
        );
    }
    let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert!(
        !names.contains(&"tasqx_add_task"),
        "write tool leaked into read-scope list"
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

// ---- protocol version negotiation --------------------------------------------

#[test]
fn initialize_negotiates_supported_protocol_version() {
    let engine = engine();
    let server = McpServer::new(&engine, Scope::Read);

    // A supported requested version is echoed back.
    let older = server
        .handle_message(&json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": { "protocolVersion": "2025-03-26", "capabilities": {} }
        }))
        .expect("initialize is a request");
    assert_eq!(older["result"]["protocolVersion"], "2025-03-26");

    // An unknown requested version falls back to the server's own default.
    let server = McpServer::new(&engine, Scope::Read);
    let unknown = server
        .handle_message(&json!({
            "jsonrpc": "2.0", "id": 2, "method": "initialize",
            "params": { "protocolVersion": "1999-01-01", "capabilities": {} }
        }))
        .expect("initialize is a request");
    assert_eq!(unknown["result"]["protocolVersion"], "2025-11-25");
}

/// Round 2: a second `initialize` overwrote the session's revision, so a
/// session that settled on 2025-11-25 could switch itself to 2025-03-26 and
/// start taking batches. Initialization happens once per connection (the
/// lifecycle's first phase); a repeat is refused and changes nothing.
#[test]
fn a_second_initialize_is_refused_and_keeps_the_negotiated_framing() {
    let engine = engine();
    let server = McpServer::new(&engine, Scope::Read);
    let first = server
        .handle_message(&json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": { "protocolVersion": "2025-11-25", "capabilities": {},
                        "clientInfo": { "name": "first", "version": "1" } }
        }))
        .expect("initialize is a request");
    assert_eq!(first["result"]["protocolVersion"], "2025-11-25");

    let again = server
        .handle_message(&json!({
            "jsonrpc": "2.0", "id": 2, "method": "initialize",
            "params": { "protocolVersion": "2025-03-26", "capabilities": {} }
        }))
        .expect("a repeat is answered");
    assert_eq!(again["id"], 2);
    assert_eq!(again["error"]["code"], -32600, "{again}");
    assert!(again.get("result").is_none(), "{again}");

    // The framing is still 2025-11-25's: no batching, no `id` on an unread one.
    let batch = server
        .handle_message(&json!([{ "jsonrpc": "2.0", "id": 3, "method": "ping" }]))
        .expect("answered");
    assert!(
        batch.is_object(),
        "a batch was served after a repeat: {batch}"
    );
    assert_eq!(batch["error"]["code"], -32600);
    assert!(batch.get("id").is_none(), "{batch}");
}

/// D309: 2025-11-25 is the newest revision that opens with `initialize`, so a
/// host asking for it gets it back instead of being pushed down to 2025-06-18.
/// The spec's current revision, 2026-07-28, has no handshake to negotiate in;
/// a modern client probes with `server/discover` and falls back to
/// `initialize` on any non-modern error, which `-32601` is.
#[test]
fn initialize_negotiates_the_newest_handshake_revision_and_discover_is_not_found() {
    let engine = engine();
    let server = McpServer::new(&engine, Scope::Read);
    let init = server
        .handle_message(&json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": { "protocolVersion": "2025-11-25", "capabilities": {} }
        }))
        .expect("initialize is a request");
    assert_eq!(init["result"]["protocolVersion"], "2025-11-25");

    let probe = server
        .handle_message(&json!({ "jsonrpc": "2.0", "id": 2, "method": "server/discover" }))
        .expect("a probe is a request");
    assert_eq!(probe["error"]["code"], -32601, "{probe}");
}

// ---- JSON-RPC framing ----------------------------------------------------------

/// A server that has answered `initialize` with `version`, or none at all.
fn negotiated<'e>(engine: &'e Engine, version: Option<&str>) -> McpServer<'e> {
    let server = McpServer::new(engine, Scope::Write);
    if let Some(v) = version {
        let init = server
            .handle_message(&json!({
                "jsonrpc": "2.0", "id": 0, "method": "initialize",
                "params": { "protocolVersion": v, "capabilities": {} }
            }))
            .expect("initialize is a request");
        assert_eq!(init["result"]["protocolVersion"], v);
    }
    server
}

fn project_names(engine: &Engine) -> Vec<String> {
    let listed = common::ok(engine, "project.list", json!({}));
    listed["projects"]
        .as_array()
        .expect("projects array")
        .iter()
        .map(|p| p["name"].as_str().unwrap().to_string())
        .collect()
}

/// A batch got silence: `handle_message` looked for an `id` on the array, found
/// none, and took the whole batch for a notification. 2025-03-26 defines
/// batching (and 2024-11-05 is plain JSON-RPC 2.0), so after either handshake a
/// batch gets an array of its requests' responses.
#[test]
fn a_batch_under_a_revision_that_has_batching_gets_an_array() {
    for version in ["2025-03-26", "2024-11-05"] {
        let engine = engine();
        let server = negotiated(&engine, Some(version));
        let reply = server
            .handle_message(&json!([
                { "jsonrpc": "2.0", "id": 1, "method": "ping" },
                { "jsonrpc": "2.0", "method": "notifications/initialized" },
                { "jsonrpc": "2.0", "id": "two", "method": "no/such" },
                7
            ]))
            .expect("a batch with requests in it is answered");
        let replies = reply.as_array().expect("a batch reply is an array");
        assert_eq!(
            replies.len(),
            3,
            "{version}: one reply per request: {reply}"
        );
        assert_eq!(replies[0]["id"], 1);
        assert!(replies[0]["result"].is_object(), "{reply}");
        assert_eq!(replies[1]["id"], "two");
        assert_eq!(replies[1]["error"]["code"], -32601);
        assert_eq!(replies[2]["id"], Value::Null);
        assert_eq!(replies[2]["error"]["code"], -32600);
    }
}

/// D309: 2025-06-18 removed batching, and 2025-11-25 says each stdio message
/// is one request, notification or response. A batch there is one Invalid
/// Request, and none of its members run. Before any handshake the server
/// speaks its default, 2025-11-25, so the same holds.
#[test]
fn a_batch_under_a_revision_without_batching_is_one_invalid_request_and_runs_nothing() {
    for version in [Some("2025-06-18"), Some("2025-11-25"), None] {
        let engine = engine();
        let server = negotiated(&engine, version);
        let reply = server
            .handle_message(&json!([
                { "jsonrpc": "2.0", "id": 1, "method": "tools/call",
                  "params": { "name": "tasqx_project",
                              "arguments": { "action": "create", "name": "batched" } } },
                { "jsonrpc": "2.0", "id": 2, "method": "ping" }
            ]))
            .unwrap_or_else(|| panic!("{version:?}: a batch got silence"));
        assert!(reply.is_object(), "{version:?}: not an array: {reply}");
        assert_eq!(reply["error"]["code"], -32600, "{version:?}: {reply}");
        assert!(
            !project_names(&engine).contains(&"batched".to_string()),
            "{version:?}: a member of a refused batch ran"
        );
    }
}

/// JSON-RPC 2.0 §6: an empty batch is one Invalid Request, not an empty array,
/// and a batch of notifications only is answered with nothing at all.
#[test]
fn an_empty_batch_is_invalid_and_a_batch_of_notifications_is_silent() {
    let engine = engine();
    let server = negotiated(&engine, Some("2025-03-26"));
    let empty = server
        .handle_message(&json!([]))
        .expect("an empty batch is answered");
    assert_eq!(empty["id"], Value::Null);
    assert_eq!(empty["error"]["code"], -32600, "{empty}");

    let quiet = server.handle_message(&json!([
        { "jsonrpc": "2.0", "method": "notifications/initialized" },
        { "jsonrpc": "2.0", "method": "notifications/cancelled" }
    ]));
    assert!(quiet.is_none(), "notifications get no reply: {quiet:?}");
}

/// 2025-03-26: "the initialize request MUST NOT be part of a JSON-RPC batch".
#[test]
fn initialize_inside_a_batch_is_refused_and_the_rest_is_served() {
    let engine = engine();
    let server = negotiated(&engine, Some("2025-03-26"));
    let reply = server
        .handle_message(&json!([
            { "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} },
            { "jsonrpc": "2.0", "id": 2, "method": "ping" }
        ]))
        .expect("answered");
    assert_eq!(reply[0]["id"], 1);
    assert_eq!(reply[0]["error"]["code"], -32600, "{reply}");
    assert_eq!(reply[1]["id"], 2);
    assert!(reply[1]["result"].is_object(), "{reply}");
}

/// A message that is JSON but not an object has no `id` to read, so it was
/// taken for a notification and dropped. It is an Invalid Request.
#[test]
fn a_message_that_is_not_an_object_is_an_invalid_request() {
    let engine = engine();
    let server = negotiated(&engine, Some("2025-06-18"));
    for msg in [json!(5), json!("ping"), json!(null), json!(true)] {
        let reply = server
            .handle_message(&msg)
            .unwrap_or_else(|| panic!("{msg} got silence"));
        assert_eq!(reply["id"], Value::Null, "{reply}");
        assert_eq!(reply["error"]["code"], -32600, "{reply}");
    }
}

/// `{}` was taken for a notification (it has no `id`) and got silence, and a
/// `ping` with no `"jsonrpc": "2.0"` got a result. Both are Invalid Requests;
/// a notification is a well-formed message that merely lacks an `id`. An `id`
/// that is neither a string nor a number cannot be echoed, so it is unread.
#[test]
fn an_object_that_is_not_a_well_formed_message_is_an_invalid_request() {
    let engine = engine();
    let server = negotiated(&engine, Some("2025-06-18"));
    for (msg, id) in [
        (json!({}), Value::Null),
        (json!({ "id": 1, "method": "ping" }), json!(1)),
        (
            json!({ "jsonrpc": "1.0", "id": 2, "method": "ping" }),
            json!(2),
        ),
        (json!({ "jsonrpc": "2.0", "id": 3, "method": 7 }), json!(3)),
        (json!({ "jsonrpc": "2.0", "method": 7 }), Value::Null),
        (
            json!({ "jsonrpc": "2.0", "id": {}, "method": "ping" }),
            Value::Null,
        ),
        (
            json!({ "jsonrpc": "2.0", "id": null, "method": "ping" }),
            Value::Null,
        ),
        // Round 2: a request's `id` is a string or an integer (MCP base
        // messages), and its `params`, when present, an object. Both are
        // still echoed: a number is an `id` an error can carry.
        (
            json!({ "jsonrpc": "2.0", "id": 1.25, "method": "ping" }),
            json!(1.25),
        ),
        (
            json!({ "jsonrpc": "2.0", "id": 5, "method": "ping", "params": [] }),
            json!(5),
        ),
        (
            json!({ "jsonrpc": "2.0", "id": 6, "method": "ping", "params": "x" }),
            json!(6),
        ),
        (
            json!({ "jsonrpc": "2.0", "method": "notifications/initialized", "params": [] }),
            Value::Null,
        ),
    ] {
        let reply = server
            .handle_message(&msg)
            .unwrap_or_else(|| panic!("{msg} got silence"));
        assert_eq!(reply["error"]["code"], -32600, "{msg}: {reply}");
        assert_eq!(reply["id"], id, "{msg}: {reply}");
    }
    let note =
        server.handle_message(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
    assert!(
        note.is_none(),
        "a well-formed notification stays silent: {note:?}"
    );
}

/// The same rule inside a batch a revision allows: the malformed member gets
/// its Invalid Request and the well-formed notification beside it stays silent.
#[test]
fn a_malformed_member_of_a_legacy_batch_is_refused_and_a_notification_stays_silent() {
    let engine = engine();
    let server = negotiated(&engine, Some("2025-03-26"));
    let reply = server
        .handle_message(&json!([
            {},
            { "jsonrpc": "2.0", "method": "notifications/initialized" },
            { "id": 4, "method": "ping" }
        ]))
        .expect("answered");
    let replies = reply.as_array().expect("an array");
    assert_eq!(replies.len(), 2, "{reply}");
    assert_eq!(replies[0]["id"], Value::Null);
    assert_eq!(replies[0]["error"]["code"], -32600);
    assert_eq!(replies[1]["id"], 4);
    assert_eq!(replies[1]["error"]["code"], -32600);
}

/// 2025-11-25's JSONRPCErrorResponse makes `id` optional and a string or a
/// number, so `"id": null` fails its schema: an error whose `id` could not be
/// read leaves the member out. Earlier revisions keep JSON-RPC 2.0's `null`.
#[test]
fn an_unreadable_id_is_omitted_under_2025_11_25_and_null_before_it() {
    for (version, omitted) in [
        (Some("2025-11-25"), true),
        (None, true),
        (Some("2025-06-18"), false),
        (Some("2025-03-26"), false),
    ] {
        let engine = engine();
        let server = negotiated(&engine, version);
        for msg in [json!(5), json!({}), json!([]), json!([1, 2])] {
            let reply = server
                .handle_message(&msg)
                .unwrap_or_else(|| panic!("{msg} got silence"));
            let replies = reply
                .as_array()
                .cloned()
                .unwrap_or_else(|| vec![reply.clone()]);
            for r in replies {
                assert_eq!(r["error"]["code"], -32600, "{version:?} {msg}: {r}");
                assert_eq!(r.get("id").is_none(), omitted, "{version:?} {msg}: {r}");
                if !omitted {
                    assert_eq!(r["id"], Value::Null, "{version:?} {msg}: {r}");
                }
            }
        }
        let err = server.unaddressed_error(-32700, "Parse error: x");
        assert_eq!(err.get("id").is_none(), omitted, "{version:?}: {err}");
        assert_eq!(err["error"]["code"], -32700);
    }
}

/// The spec's own example of a protocol error is the unknown tool, `-32602`;
/// tasqx answered it as an `isError` result. A call with no `name`, or with
/// `arguments` that are present and not an object, fails the CallToolRequest
/// schema and is the same kind of error, for roster and legacy names alike.
/// Input the tool itself rejects (a roster tool's unknown `action`) stays a
/// tool execution error, which is what 2025-11-25 asks for so the model can
/// correct itself.
#[test]
fn an_unknown_tool_or_a_malformed_call_is_a_protocol_error_and_a_bad_action_is_not() {
    let engine = engine();
    let server = McpServer::new(&engine, Scope::Write);
    for (params, needle) in [
        (
            json!({ "name": "tasqx_no_such_tool", "arguments": {} }),
            "tasqx_no_such_tool",
        ),
        (json!({ "arguments": {} }), "name"),
        (
            json!({ "name": "tasqx_next", "arguments": [] }),
            "arguments",
        ),
        (
            json!({ "name": "tasqx_summary", "arguments": "x" }),
            "arguments",
        ),
        // Round 2: an explicit `null` is neither an object nor an omission.
        (
            json!({ "name": "tasqx_next", "arguments": null }),
            "arguments",
        ),
        (
            json!({ "name": "tasqx_summary", "arguments": null }),
            "arguments",
        ),
    ] {
        let reply = server
            .handle_message(
                &json!({ "jsonrpc": "2.0", "id": 9, "method": "tools/call", "params": params }),
            )
            .expect("a request");
        assert_eq!(reply["id"], 9);
        assert_eq!(reply["error"]["code"], -32602, "{params}: {reply}");
        assert!(reply.get("result").is_none(), "{reply}");
        let msg = reply["error"]["message"].as_str().unwrap();
        assert!(msg.contains(needle), "{msg}");
    }

    let bad_action = call(
        &server,
        10,
        "tasqx_work",
        json!({ "ref": "1", "action": "explode" }),
    );
    assert!(is_error(&bad_action), "{bad_action}");
}

// ---- initialize instructions -------------------------------------------------

/// The `instructions` string as a live server answers it over the wire, so
/// every claim below is about the handshake a host actually reads and not
/// about a helper nobody is wired to.
fn instructions_of(scope: Scope) -> String {
    let engine = engine();
    let server = McpServer::new(&engine, scope);
    let init = server
        .handle_message(&json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": { "protocolVersion": "2025-06-18", "capabilities": {} }
        }))
        .expect("initialize is a request");
    init["result"]["instructions"]
        .as_str()
        .expect("initialize carries instructions as a string")
        .to_string()
}

/// Every `tasqx_…` run in a piece of prose, however it is punctuated around.
///
/// The same scan the guides' drift guard uses (`readme.rs`), kept regex-free
/// for the same reason: a tool name is an identifier run, and stopping at the
/// first character that cannot be in one is the whole parser.
fn tool_names_in(text: &str) -> Vec<String> {
    let mut named: Vec<String> = Vec::new();
    let mut rest = text;
    while let Some(i) = rest.find("tasqx_") {
        let tail = &rest[i..];
        let end = tail
            .find(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .unwrap_or(tail.len());
        let run = &tail[..end];
        if run.len() > "tasqx_".len() {
            named.push(run.to_string());
        }
        rest = &tail[end..];
    }
    named.sort();
    named.dedup();
    named
}

/// The MCP server tells a host what it CAN call and, until now, nothing told it
/// WHEN. `instructions` is the one in-band place a cross-tool workflow can live
/// — hosts such as Claude Code inject it into the agent's system prompt — so a
/// write-scoped handshake has to carry the whole loop: search, then track, then
/// write back.
#[test]
fn initialize_instructions_carry_the_write_scope_workflow() {
    let text = instructions_of(Scope::Write);
    assert!(!text.is_empty(), "instructions must not be an empty string");
    for phrase in [
        "tasqx_search_memory",
        "tasqx_start_task",
        "tasqx_complete_task",
        "tasqx_memory",
        "@working",
    ] {
        assert!(
            text.contains(phrase),
            "the write-scope instructions must name {phrase:?}:\n{text}"
        );
    }
}

/// Under a read-only scope the write tools are not in `tools/list`, so naming
/// one in the instructions is worse than saying nothing: it sends the agent at
/// a tool it will be refused, and the refusal is the first it hears of the
/// scope. The read variant says the scope out loud instead.
#[test]
fn initialize_instructions_under_read_scope_name_no_write_tool() {
    let text = instructions_of(Scope::Read);
    assert!(
        text.contains("tasqx_search_memory"),
        "the read-only instructions must still point at the one tool that works:\n{text}"
    );
    assert!(
        text.contains("read-only"),
        "the read-only instructions must say the server is read-only:\n{text}"
    );
    let roster = tasqx_core::mcp::tool_roster();
    let writes: Vec<&str> = roster
        .iter()
        .filter(|(_, write)| *write)
        .map(|(n, _)| *n)
        .collect();
    assert!(
        writes.len() >= 10,
        "the write half of the roster shrank to {writes:?} — an empty scan \
         must not pass as a clean one"
    );
    for name in writes {
        assert!(
            !text.contains(name),
            "the read-only instructions tell an agent to call {name:?}, which is \
             not listed under this scope:\n{text}"
        );
    }
}

/// The instructions are prose with no generator behind them, and a tool name
/// misspelled in them is a tool call that fails as `unknown tool` — in the
/// agent's system prompt, where nothing in the build would ever look. Both
/// scopes are scanned: the read variant drops two paragraphs, so a rename
/// could survive in exactly the half the other test does not read.
#[test]
fn initialize_instructions_name_only_tools_that_exist() {
    let roster = tasqx_core::mcp::tool_roster();
    for scope in [Scope::Read, Scope::Write] {
        let text = instructions_of(scope);
        let named = tool_names_in(&text);
        assert!(
            !named.is_empty(),
            "the scan of the {} instructions found only {named:?} — an empty \
             scan must not pass as a clean one",
            scope.as_str()
        );
        for name in &named {
            assert!(
                roster.iter().any(|(n, _)| n == name),
                "the {} instructions tell an agent to call {name:?}, which is not \
                 in the MCP roster: {:?}",
                scope.as_str(),
                roster.iter().map(|(n, _)| *n).collect::<Vec<_>>()
            );
        }
    }
}

// ---- initialize standing rulings (#96, D157) ----------------------------------

/// [`instructions_of`] for a server the test built itself, so it can carry a
/// store and a working directory.
fn instructions_from(server: &McpServer) -> String {
    let init = server
        .handle_message(&json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": { "protocolVersion": "2025-06-18", "capabilities": {} }
        }))
        .expect("initialize is a request");
    init["result"]["instructions"]
        .as_str()
        .expect("initialize carries instructions as a string")
        .to_string()
}

/// The rulings section alone: what leads the D141 text and its blank line
/// (D252: rulings first).
fn rulings_of(server: &McpServer) -> String {
    let text = instructions_from(server);
    let base = format!("\n\n{}", tasqx_core::mcp::instructions(server.scope()));
    text.strip_suffix(&base)
        .unwrap_or_else(|| panic!("no rulings section before the D141 text:\n{text}"))
        .to_string()
}

/// A real, freshly created directory under the system temp dir.
fn temp_workdir(rel: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir()
        .join(format!("tasqx-mcp-96-{}", std::process::id()))
        .join(rel);
    std::fs::create_dir_all(&dir).expect("create the workdir");
    dir
}

/// `rel` is a git checkout (a `.git` directory at its root) under the temp
/// dir; the session's project comes from its name (#810), not its ancestors.
fn temp_repo(rel: &str) -> std::path::PathBuf {
    let dir = temp_workdir(rel);
    std::fs::create_dir_all(dir.join(".git")).expect("create .git");
    dir
}

/// A linked worktree at `wt_rel` of the checkout `main`, laid out by hand
/// (a `.git` file naming a gitdir whose `commondir` leads back).
fn temp_worktree(main: &std::path::Path, wt_rel: &str) -> std::path::PathBuf {
    let gitdir = main.join(".git").join("worktrees").join("wt");
    std::fs::create_dir_all(&gitdir).unwrap();
    std::fs::write(gitdir.join("commondir"), "../..\n").unwrap();
    let wt = temp_workdir(wt_rel);
    std::fs::write(wt.join(".git"), format!("gitdir: {}\n", gitdir.display())).unwrap();
    wt
}

fn add_doc(engine: &Engine, title: &str, body: &str, project: Option<&str>, standing: bool) {
    engine
        .memory_add(&json!({
            "title": title, "body": body, "project": project, "standing": standing
        }))
        .expect("memory.add");
}

/// #96/D157: with nothing standing and nothing topical to show, the handshake
/// is exactly D141's text — a store full of unscoped imported docs must not
/// start charging every prompt for them.
#[test]
fn initialize_instructions_on_an_empty_store_are_byte_identical_to_the_workflow_text() {
    let dir = temp_workdir("empty/sub");
    for filled in [false, true] {
        let engine = engine();
        if filled {
            add_doc(&engine, "an imported adr", "not standing", None, false);
        }
        for scope in [Scope::Read, Scope::Write] {
            for workdir in [None, Some(dir.clone())] {
                let server = McpServer::new(&engine, scope).with_workdir(workdir);
                assert_eq!(
                    instructions_from(&server),
                    tasqx_core::mcp::instructions(scope),
                    "filled={filled}, scope={}",
                    scope.as_str()
                );
            }
        }
    }
}

/// #96/D157: the server runs in the session's repo, so the directory names the
/// project before the store-wide default does — through its ancestors, since
/// a task worktree's own basename is `<id>-<slug>`.
#[test]
fn standing_rulings_follow_the_working_directory_before_the_default_project() {
    let engine = engine();
    engine.project_create(&json!({ "name": "alpha" })).unwrap();
    engine.project_create(&json!({ "name": "beta" })).unwrap();
    add_doc(&engine, "alpha rule", "alpha only", Some("alpha"), true);
    add_doc(&engine, "beta rule", "beta only", Some("beta"), true);
    add_doc(&engine, "global rule", "everywhere", None, true);

    let repo = temp_repo("beta-repo/beta");
    let sub = repo.join("sub");
    std::fs::create_dir_all(&sub).unwrap();
    let wt = temp_worktree(&repo, "worktrees/96-something");
    for (rel, dir) in [("beta/sub", sub), ("worktree of beta", wt)] {
        let server = McpServer::new(&engine, Scope::Write).with_workdir(Some(dir));
        let text = rulings_of(&server);
        assert!(
            text.starts_with("Standing rulings for project beta (working directory)."),
            "{rel}:\n{text}"
        );
        assert!(text.contains("- beta rule: beta only"), "{rel}:\n{text}");
        assert!(text.contains("- global rule: everywhere"), "{rel}:\n{text}");
        assert!(!text.contains("alpha rule"), "{rel}:\n{text}");
        assert!(
            text.find("beta rule") < text.find("global rule"),
            "project-scoped rulings come first:\n{text}"
        );
    }

    let server = McpServer::new(&engine, Scope::Write);
    let text = rulings_of(&server);
    assert!(
        text.starts_with("Standing rulings for project alpha (default project)."),
        "{text}"
    );
    assert!(
        text.contains("alpha rule") && !text.contains("beta rule"),
        "{text}"
    );
}

/// D314: a `file://` URI for `path`, as a client spells a root.
fn file_uri(path: &std::path::Path) -> String {
    let p = path
        .to_string_lossy()
        .replace('\\', "/")
        .replace(' ', "%20");
    if p.starts_with('/') {
        format!("file://{p}")
    } else {
        format!("file:///{p}")
    }
}

/// Initialize with `capabilities`, send `notifications/initialized`, and
/// return what the server then sends unprompted.
fn initialized_with(server: &McpServer, capabilities: Value) -> Vec<Value> {
    initialized_at(server, "2025-06-18", capabilities)
}

/// [`initialized_with`] at the protocol revision `version`.
fn initialized_at(server: &McpServer, version: &str, capabilities: Value) -> Vec<Value> {
    let init = server
        .handle_message(&json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": { "protocolVersion": version, "capabilities": capabilities }
        }))
        .expect("initialize is a request");
    assert!(init.get("result").is_some(), "{init}");
    assert!(
        server.take_outgoing().is_empty(),
        "nothing before initialized"
    );
    let note =
        server.handle_message(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
    assert!(note.is_none(), "{note:?}");
    server.take_outgoing()
}

/// The `session` prompt's text, the handshake string packed afresh (D306).
fn session_prompt_of(server: &McpServer) -> String {
    let reply = server
        .handle_message(&json!({
            "jsonrpc": "2.0", "id": 90, "method": "prompts/get",
            "params": { "name": "session" }
        }))
        .expect("a request");
    reply["result"]["messages"][0]["content"]["text"]
        .as_str()
        .unwrap_or_else(|| panic!("{reply}"))
        .to_string()
}

/// D314 (task #27): a host that launches the server outside any checkout
/// (`/`, `$HOME`) still gets its repo's project: the server asks a client
/// that advertised `roots` for `roots/list` once initialized, and the first
/// root names the project from then on. The reply itself is never answered,
/// and a changed list is asked for again.
#[test]
fn outside_a_checkout_the_first_client_root_names_the_project() {
    let engine = engine();
    engine.project_create(&json!({ "name": "alpha" })).unwrap();
    engine.project_create(&json!({ "name": "beta" })).unwrap();
    add_doc(&engine, "alpha rule", "alpha only", Some("alpha"), true);
    add_doc(&engine, "beta rule", "beta only", Some("beta"), true);
    let launch = temp_workdir("roots-launch/nowhere");
    let beta = temp_repo("roots-beta/beta");
    let other = temp_repo("roots-other/alpha");

    let server = McpServer::new(&engine, Scope::Write).with_workdir(Some(launch));
    let sent = initialized_with(&server, json!({ "roots": { "listChanged": true } }));
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(sent[0]["jsonrpc"], "2.0");
    assert_eq!(sent[0]["method"], "roots/list");
    let id = sent[0]["id"].clone();
    assert!(id.is_string() || id.is_i64(), "{id}");
    assert!(
        session_prompt_of(&server).starts_with("Standing rulings for project alpha (default"),
        "before the reply the launch directory decides"
    );

    let reply = server.handle_message(&json!({
        "jsonrpc": "2.0", "id": id,
        "result": { "roots": [
            { "uri": file_uri(&beta), "name": "beta" },
            { "uri": file_uri(&other) }
        ] }
    }));
    assert!(reply.is_none(), "a reply is never answered: {reply:?}");
    assert!(server.take_outgoing().is_empty());
    let prompt = session_prompt_of(&server);
    assert!(
        prompt.starts_with("Standing rulings for project beta"),
        "{prompt}"
    );
    let page = call(
        &server,
        5,
        "tasqx_list_tasks",
        json!({ "filter": "@working" }),
    );
    assert!(
        page.to_string().contains("beta rule"),
        "the @working addendum follows the root: {page}"
    );

    // A changed list is asked for again; an error reply keeps the last root.
    server.handle_message(&json!({
        "jsonrpc": "2.0", "method": "notifications/roots/list_changed"
    }));
    let again = server.take_outgoing();
    assert_eq!(again.len(), 1, "{again:?}");
    assert_eq!(again[0]["method"], "roots/list");
    assert_ne!(again[0]["id"], sent[0]["id"], "a fresh id per request");
    let reply = server.handle_message(&json!({
        "jsonrpc": "2.0", "id": again[0]["id"],
        "error": { "code": -32601, "message": "no roots" }
    }));
    assert!(reply.is_none(), "{reply:?}");
    assert!(session_prompt_of(&server).starts_with("Standing rulings for project beta"));

    // A successful list that is empty, or whose first root is not a local
    // directory, puts the launch directory back (review round 1, finding 3).
    for roots in [json!([]), json!([{ "uri": "https://example.com/beta" }])] {
        server.handle_message(&json!({
            "jsonrpc": "2.0", "method": "notifications/roots/list_changed"
        }));
        let asked = server.take_outgoing();
        server.handle_message(&json!({
            "jsonrpc": "2.0", "id": asked[0]["id"], "result": { "roots": [{ "uri": file_uri(&beta) }] }
        }));
        assert!(session_prompt_of(&server).starts_with("Standing rulings for project beta"));
        server.handle_message(&json!({
            "jsonrpc": "2.0", "method": "notifications/roots/list_changed"
        }));
        let asked = server.take_outgoing();
        server.handle_message(&json!({
            "jsonrpc": "2.0", "id": asked[0]["id"], "result": { "roots": roots }
        }));
        let prompt = session_prompt_of(&server);
        assert!(
            prompt.starts_with("Standing rulings for project alpha (default"),
            "{roots}: {prompt}"
        );
    }
}

/// Review round 1, finding 2: under 2025-11-25 a client that could not read
/// the server's request answers with an error that carries no `id`. It is a
/// reply, so it is not answered, and it settles no outstanding request: the
/// real reply that follows still counts, and the next request is served.
#[test]
fn an_id_less_error_reply_is_dropped_and_leaves_the_roots_request_open() {
    let engine = engine();
    engine.project_create(&json!({ "name": "alpha" })).unwrap();
    engine.project_create(&json!({ "name": "beta" })).unwrap();
    add_doc(&engine, "beta rule", "beta only", Some("beta"), true);
    let beta = temp_repo("roots-idless/beta");
    let server = McpServer::new(&engine, Scope::Write)
        .with_workdir(Some(temp_workdir("roots-idless-launch/nowhere")));
    let sent = initialized_at(&server, "2025-11-25", json!({ "roots": {} }));
    let reply = server.handle_message(&json!({
        "jsonrpc": "2.0", "error": { "code": -32700, "message": "Parse error" }
    }));
    assert!(
        reply.is_none(),
        "an id-less error reply was answered: {reply:?}"
    );
    let ping = server.handle_message(&json!({ "jsonrpc": "2.0", "id": 7, "method": "ping" }));
    assert_eq!(
        ping,
        Some(json!({ "jsonrpc": "2.0", "id": 7, "result": {} }))
    );
    server.handle_message(&json!({
        "jsonrpc": "2.0", "id": sent[0]["id"],
        "result": { "roots": [{ "uri": file_uri(&beta) }] }
    }));
    assert!(session_prompt_of(&server).starts_with("Standing rulings for project beta"));
}

/// Review round 1 finding 5, settled in round 2: a `roots/list` the client
/// leaves unanswered expires on the server's side after its deadline. The
/// session keeps serving meanwhile, nothing goes out on the wire for it
/// (cancellation is optional, and ignoring the reply is enough), and a reply
/// that arrives after the deadline changes nothing.
#[test]
fn a_roots_reply_after_its_deadline_is_ignored_and_nothing_is_sent_for_it() {
    let engine = engine();
    engine.project_create(&json!({ "name": "alpha" })).unwrap();
    engine.project_create(&json!({ "name": "beta" })).unwrap();
    add_doc(&engine, "alpha rule", "alpha only", Some("alpha"), true);
    add_doc(&engine, "beta rule", "beta only", Some("beta"), true);
    let beta = temp_repo("roots-late/beta");
    let server = McpServer::new(&engine, Scope::Write)
        .with_workdir(Some(temp_workdir("roots-late-launch/nowhere")))
        .with_roots_reply_deadline(std::time::Duration::ZERO);
    let sent = initialized_with(&server, json!({ "roots": {} }));
    assert_eq!(sent[0]["method"], "roots/list");

    let page = call(
        &server,
        2,
        "tasqx_list_tasks",
        json!({ "filter": "@working" }),
    );
    assert!(!is_error(&page), "{page}");
    assert!(
        server.take_outgoing().is_empty(),
        "something was sent for the expired request"
    );
    let late = server.handle_message(&json!({
        "jsonrpc": "2.0", "id": sent[0]["id"],
        "result": { "roots": [{ "uri": file_uri(&beta) }] }
    }));
    assert!(late.is_none(), "{late:?}");
    assert!(server.take_outgoing().is_empty());
    assert!(
        session_prompt_of(&server).starts_with("Standing rulings for project alpha (default"),
        "a reply past its deadline moved the session"
    );
}

/// Review round 2: only the latest `roots/list` counts. A reply to one a
/// changed list superseded is ignored, even when it comes after the newer
/// request went out, and the newer one's reply still applies.
#[test]
fn a_reply_to_a_superseded_roots_request_is_ignored() {
    let engine = engine();
    engine.project_create(&json!({ "name": "alpha" })).unwrap();
    engine.project_create(&json!({ "name": "beta" })).unwrap();
    engine.project_create(&json!({ "name": "gamma" })).unwrap();
    add_doc(&engine, "beta rule", "beta only", Some("beta"), true);
    add_doc(&engine, "gamma rule", "gamma only", Some("gamma"), true);
    let beta = temp_repo("roots-superseded/beta");
    let gamma = temp_repo("roots-superseded/gamma");
    let server = McpServer::new(&engine, Scope::Write)
        .with_workdir(Some(temp_workdir("roots-superseded-launch/nowhere")));
    let first = initialized_with(&server, json!({ "roots": { "listChanged": true } }));
    server.handle_message(&json!({
        "jsonrpc": "2.0", "method": "notifications/roots/list_changed"
    }));
    let second = server.take_outgoing();
    assert_eq!(second.len(), 1, "{second:?}");
    assert_ne!(first[0]["id"], second[0]["id"]);
    let stale = server.handle_message(&json!({
        "jsonrpc": "2.0", "id": first[0]["id"],
        "result": { "roots": [{ "uri": file_uri(&gamma) }] }
    }));
    assert!(stale.is_none(), "{stale:?}");
    assert!(
        !session_prompt_of(&server).starts_with("Standing rulings for project gamma"),
        "a superseded reply moved the session"
    );
    server.handle_message(&json!({
        "jsonrpc": "2.0", "id": second[0]["id"],
        "result": { "roots": [{ "uri": file_uri(&beta) }] }
    }));
    assert!(session_prompt_of(&server).starts_with("Standing rulings for project beta"));
}

/// A file store holding one imported doc whose file changed since, so a
/// sweep has a write to make; `stale` counts the docs a sweep would refresh.
fn changed_file_store(rel: &str) -> (std::path::PathBuf, std::path::PathBuf) {
    let dir = temp_workdir(rel);
    let db = dir.join("store.db");
    let _ = std::fs::remove_file(&db);
    let engine = Engine::open(&db.to_string_lossy()).expect("file store");
    import_origin_doc(&engine, &dir, "a.md", "before the edit");
    std::fs::write(dir.join("a.md"), "after the edit, freshly reimported").expect("edit");
    (dir, db)
}

fn stale(db: &std::path::Path) -> usize {
    Engine::open(&db.to_string_lossy())
        .expect("reopen")
        .memory_refresh(&json!({ "dry_run": true }))
        .expect("dry sweep")["refreshed"]
        .as_array()
        .map_or(0, Vec::len)
}

/// Review rounds 1 and 2, finding 6: with another connection holding the
/// store's write lock and a doc changed on disk, `roots/list` went out only
/// after the sweep had waited out the 3 s lock wait. `notifications/initialized`
/// now runs no sweep, and the first tool call gives it a short lock wait: it
/// skips the sweep while the writer holds on, answers within the budget, and
/// the next call after the writer is gone runs it.
///
/// No wall-clock limit (#158). SQLite's busy handler counts the sleeps it asks
/// for, not the time they take, so a 250 ms wait is a dozen sleeps that a
/// loaded macOS runner stretched past a second. The handshake is held to
/// taking no write lock at all, and the call has to beat a second waiter on
/// the same lock, which sleeps the same way on the same machine but gives up
/// only after half the store's full wait.
#[test]
fn a_held_writer_delays_neither_roots_nor_a_tool_call_beyond_the_budget() {
    let (_dir, db) = changed_file_store("held-writer");
    let mut engine = Engine::open(&db.to_string_lossy()).expect("file store");
    let full_wait: u32 = engine
        .conn()
        .pragma_query_value(None, "busy_timeout", |r| r.get(0))
        .expect("the store's lock wait");
    let lock_requests = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counter = std::sync::Arc::clone(&lock_requests);
    engine
        .conn_mut()
        .trace_v2(
            rusqlite::trace::TraceEventCodes::SQLITE_TRACE_STMT,
            Some(move |e: rusqlite::trace::TraceEvent<'_>| {
                if let rusqlite::trace::TraceEvent::Stmt(_, sql) = e {
                    if sql.to_ascii_uppercase().starts_with("BEGIN IMMEDIATE") {
                        counter.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    }
                }
            }),
        )
        .expect("trace");
    let lock_requests = || lock_requests.load(std::sync::atomic::Ordering::Relaxed);
    let writer = rusqlite::Connection::open(&db).expect("second connection");
    writer
        .execute_batch("BEGIN IMMEDIATE")
        .expect("hold the write lock");

    let server = McpServer::new(&engine, Scope::Write)
        .with_workdir(Some(temp_workdir("held-writer-launch/nowhere")));
    let patient = rusqlite::Connection::open(&db).expect("third connection");
    patient
        .busy_timeout(std::time::Duration::from_millis(u64::from(full_wait) / 2))
        .expect("the reference wait");
    let (waiting, started) = std::sync::mpsc::channel();
    let patient = std::thread::spawn(move || {
        waiting.send(()).expect("the test is listening");
        // Gives up busy, or gets the lock once the writer lets go; dropping
        // the connection rolls that back.
        let _ = patient.execute_batch("BEGIN IMMEDIATE");
    });
    started.recv().expect("the reference waiter started");

    let sent = initialized_with(&server, json!({ "roots": {} }));
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(sent[0]["method"], "roots/list");
    assert_eq!(lock_requests(), 0, "the handshake asked for the write lock");
    // A plain list, not a search: a first search also loads and runs the
    // embedding model, which is no part of the sweep's budget.
    let found = call(&server, 2, "tasqx_list_tasks", json!({}));
    let in_time = !patient.is_finished();
    assert!(!is_error(&found), "{found}");
    assert!(
        in_time,
        "roots and a tool call under a held writer outlasted a {} ms lock wait",
        full_wait / 2
    );
    assert_eq!(lock_requests(), 1, "the call waits for the lock once");
    writer.execute_batch("ROLLBACK").expect("release");
    patient.join().expect("the reference waiter");
    assert_eq!(stale(&db), 1, "the sweep wrote under a held lock");

    let prompt = session_prompt_of(&server);
    assert!(prompt.contains("1 doc(s) refreshed from disk"), "{prompt}");
    assert_eq!(stale(&db), 0, "the next call did not run the skipped sweep");
}

/// Review round 2, finding 1: the sweep runs on the session's own engine, so
/// an engine opened read-only stays read-only whatever scope the session
/// was given.
#[test]
fn a_read_only_engine_is_never_written_by_the_sweep() {
    let (_dir, db) = changed_file_store("read-only-engine");
    let engine = Engine::open_read_only(&db.to_string_lossy()).expect("read-only open");
    let server = McpServer::new(&engine, Scope::Write);
    initialized_with(&server, json!({}));
    call(
        &server,
        2,
        "tasqx_search_memory",
        json!({ "query": "edit" }),
    );
    session_prompt_of(&server);
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert_eq!(stale(&db), 1, "a read-only engine was written");
}

/// Review round 2, finding 2: nothing the session started writes after the
/// session is dropped, even when the lock it would have waited for is
/// released right after.
#[test]
fn nothing_writes_after_the_session_is_dropped() {
    let (_dir, db) = changed_file_store("dropped-session");
    let engine = Engine::open(&db.to_string_lossy()).expect("file store");
    let writer = rusqlite::Connection::open(&db).expect("second connection");
    writer
        .execute_batch("BEGIN IMMEDIATE")
        .expect("hold the write lock");
    let server = McpServer::new(&engine, Scope::Write);
    initialized_with(&server, json!({}));
    drop(server);
    writer.execute_batch("ROLLBACK").expect("release");
    std::thread::sleep(std::time::Duration::from_millis(1000));
    assert_eq!(
        stale(&db),
        1,
        "a write landed after the session was dropped"
    );
}

/// D314: no `roots/list` goes to a client that did not advertise `roots`,
/// nor from a launch directory inside a checkout, which already names the
/// project (D218). A reply to no request this server sent changes nothing
/// and is not answered, alone or inside a legacy batch.
#[test]
fn roots_are_asked_for_only_when_advertised_and_the_launch_directory_is_no_checkout() {
    let engine = engine();
    let nowhere = temp_workdir("roots-none/nowhere");
    let repo = temp_repo("roots-in-repo/repo");
    for (dir, caps) in [(nowhere.clone(), json!({})), (repo, json!({ "roots": {} }))] {
        let server = McpServer::new(&engine, Scope::Write).with_workdir(Some(dir.clone()));
        let sent = initialized_with(&server, caps.clone());
        assert!(sent.is_empty(), "{dir:?} {caps}: {sent:?}");
        server.handle_message(&json!({
            "jsonrpc": "2.0", "method": "notifications/roots/list_changed"
        }));
        assert!(server.take_outgoing().is_empty(), "{dir:?} {caps}");
    }

    let server = negotiated(&engine, Some("2025-03-26"));
    let stray = json!({ "jsonrpc": "2.0", "id": "tasqx-roots-1", "result": { "roots": [] } });
    assert!(server.handle_message(&stray).is_none());
    let reply = server
        .handle_message(&json!([stray, { "jsonrpc": "2.0", "id": 2, "method": "ping" }]))
        .expect("the ping is answered");
    assert_eq!(reply, json!([{ "jsonrpc": "2.0", "id": 2, "result": {} }]));
}

/// #810: a project named after a directory ABOVE the repo (`home`, `work`,
/// as on a GitHub runner's `/home/runner/work/<repo>/<repo>`) must not claim
/// the session; the repo's own name, then the default project, decide.
#[test]
fn a_project_named_after_an_ancestor_directory_does_not_take_over_the_session() {
    let engine = engine();
    engine.project_create(&json!({ "name": "alpha" })).unwrap();
    engine.project_create(&json!({ "name": "home" })).unwrap();
    engine.project_create(&json!({ "name": "other" })).unwrap();
    engine.project_create(&json!({ "name": "src" })).unwrap();
    add_doc(&engine, "src rule", "subdir", Some("src"), true);
    add_doc(&engine, "alpha rule", "default", Some("alpha"), true);
    add_doc(&engine, "home rule", "ancestor", Some("home"), true);
    add_doc(&engine, "other rule", "repo", Some("other"), true);
    engine.project_use(&json!({ "name": "alpha" })).unwrap();

    // `.../home/runner/repo/src`: `home` is an ancestor, `repo` the checkout.
    // `src` is a project too, but the workdir's own name is not consulted
    // inside a repo.
    let sub = temp_repo("home/runner/repo").join("src");
    std::fs::create_dir_all(&sub).unwrap();
    // A non-repo directory under `home` has only its own name to offer.
    let plain = temp_workdir("home/plain/deep");
    // A checkout whose own name IS a project still wins.
    let own = temp_repo("home/runner/other");
    for (what, dir, want) in [
        ("ancestor of a repo", sub, "alpha"),
        ("ancestor of a plain dir", plain, "alpha"),
        ("the repo's own name", own, "other"),
    ] {
        let server = McpServer::new(&engine, Scope::Write).with_workdir(Some(dir));
        let text = rulings_of(&server);
        assert!(
            text.contains(&format!("project {want} (")),
            "{what}:\n{text}"
        );
        assert!(
            !text.contains("home rule") && !text.contains("src rule"),
            "{what}:\n{text}"
        );
    }
}

/// D235: a standing ruling citing code that is gone from the session's
/// working tree says so in the handshake, naming what is missing; one whose
/// citations all hold carries no marker.
#[test]
fn a_standing_ruling_citing_missing_code_is_marked_stale_refs() {
    let engine = engine();
    let repo = temp_repo("stale-refs/stalerepo");
    std::fs::create_dir_all(repo.join("src")).unwrap();
    std::fs::write(repo.join("src/live.rs"), "fn kept() {}").unwrap();
    engine
        .project_create(&json!({ "name": "stalerepo" }))
        .unwrap();
    add_doc(
        &engine,
        "gone rule",
        "see `src/gone.rs`",
        Some("stalerepo"),
        true,
    );
    add_doc(
        &engine,
        "live rule",
        "see `src/live.rs::kept`",
        Some("stalerepo"),
        true,
    );
    // Global, naming no repo: never checked against the session's checkout.
    add_doc(&engine, "global rule", "see `src/gone.rs`", None, true);
    let server = McpServer::new(&engine, Scope::Write).with_workdir(Some(repo.clone()));
    let text = rulings_of(&server);
    let line = |t: &str| {
        text.lines()
            .find(|l| l.contains(t))
            .unwrap_or_default()
            .to_string()
    };
    assert!(
        line("gone rule").contains("[stale_refs: src/gone.rs]"),
        "{text}"
    );
    assert!(!line("live rule").contains("stale_refs"), "{text}");
    assert!(!line("global rule").contains("stale_refs"), "{text}");

    // `tasqx_get_memory` is checked in the server's own workdir, which the
    // server supplies; a server launched with none checks nothing.
    let id = engine.memory_list(&json!({ "standing": true })).unwrap()["docs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["title"] == "gone rule")
        .unwrap()["id"]
        .clone();
    let get = |server: &McpServer| {
        let out = server
            .handle_message(&json!({
                "jsonrpc": "2.0", "id": 2, "method": "tools/call",
                "params": { "name": "tasqx_get_memory", "arguments": { "id": id } }
            }))
            .expect("a request");
        tool_text(&out)["stale_refs"].clone()
    };
    assert_eq!(get(&server), json!(["src/gone.rs"]));
    assert!(get(&McpServer::new(&engine, Scope::Write)).is_null());
    // The workdir is pinned: a caller cannot point the check elsewhere.
    let out = server
        .handle_message(&json!({
            "jsonrpc": "2.0", "id": 3, "method": "tools/call",
            "params": { "name": "tasqx_get_memory",
                        "arguments": { "id": id, "workdir": "/" } }
        }))
        .expect("a request");
    assert!(is_error(&out), "{out}");
}

/// D235: when the standing gists overflow the budget, the title-only
/// fallback counts each ruling's stale refs instead of naming them, so many
/// gone paths cannot push the list of titles past the budget.
#[test]
fn the_title_only_fallback_counts_stale_refs_and_stays_in_budget() {
    let engine = engine();
    let repo = temp_repo("stale-refs-budget/budgetrepo");
    std::fs::create_dir_all(repo.join("src")).unwrap();
    engine
        .project_create(&json!({ "name": "budgetrepo" }))
        .unwrap();
    let gone: String = (0..20)
        .map(|i| format!("`src/a_rather_long_module_name_{i}.rs` "))
        .collect();
    for i in 0..12 {
        let body = format!("{} {gone}", "a long gist word ".repeat(15));
        add_doc(
            &engine,
            &format!("rule {i}"),
            &body,
            Some("budgetrepo"),
            true,
        );
    }
    let text = McpServer::rulings_section(&engine, Some(&repo), None)
        .unwrap()
        .expect("a section");
    // D246: the oldest rule falls past the gists, so it counts its refs.
    assert!(text.contains("the rest only their title"), "{text}");
    assert!(text.contains("- rule 0 [stale_refs: 20]"), "{text}");
    assert!(
        text.len() <= tasqx_core::mcp::STANDING_RULINGS_BUDGET,
        "{} bytes:\n{text}",
        text.len()
    );
}

/// D235: a launch directory that is not UTF-8 cannot be sent as `workdir`
/// without loss, so none is sent and `stale_refs` stays null.
#[cfg(unix)]
#[test]
fn a_non_utf8_workdir_sends_no_workdir() {
    use std::os::unix::ffi::OsStrExt;
    let engine = engine();
    let dir = temp_workdir("non-utf8").join(std::ffi::OsStr::from_bytes(b"repo\xff"));
    if std::fs::create_dir_all(dir.join(".git")).is_err() {
        return; // a filesystem that refuses the name has nothing to test
    }
    let id = engine
        .memory_add(&json!({ "title": "t", "body": "`src/gone.rs`" }))
        .unwrap()["id"]
        .clone();
    let server = McpServer::new(&engine, Scope::Write).with_workdir(Some(dir));
    let out = server
        .handle_message(&json!({
            "jsonrpc": "2.0", "id": 2, "method": "tools/call",
            "params": { "name": "tasqx_get_memory", "arguments": { "id": id } }
        }))
        .expect("a request");
    assert!(!is_error(&out), "{out}");
    assert!(tool_text(&out)["stale_refs"].is_null(), "{out}");
}

#[test]
fn with_no_project_inferred_only_unscoped_standing_docs_are_shown() {
    let engine = engine();
    engine.project_create(&json!({ "name": "alpha" })).unwrap();
    engine.project_archive(&json!({ "name": "alpha" })).unwrap();
    assert_eq!(engine.default_project().unwrap(), None);
    add_doc(&engine, "alpha rule", "scoped", Some("alpha"), true);
    add_doc(&engine, "global rule", "unscoped", None, true);

    let text = rulings_of(&McpServer::new(&engine, Scope::Write));
    assert!(text.contains("no project inferred"), "{text}");
    assert!(text.contains("- global rule: unscoped"), "{text}");
    assert!(!text.contains("alpha rule"), "{text}");
}

/// #96/D157: topical fill is the project's own docs only — `memory import`
/// stores ADRs unscoped, so the newest unscoped docs are an arbitrary slice —
/// and the whole section stays inside the per-prompt budget.
#[test]
fn topical_fill_uses_only_the_projects_own_docs_and_stays_within_the_budget() {
    let engine = engine();
    engine.project_create(&json!({ "name": "alpha" })).unwrap();
    add_doc(&engine, "the one rule", "short", Some("alpha"), true);
    let long = "word ".repeat(80);
    for i in 0..40 {
        add_doc(
            &engine,
            &format!("topical {i}"),
            &long,
            Some("alpha"),
            false,
        );
        add_doc(&engine, &format!("stray {i}"), "unscoped", None, false);
    }

    let text = rulings_of(&McpServer::new(&engine, Scope::Write));
    assert!(
        text.len() <= tasqx_core::mcp::STANDING_RULINGS_BUDGET,
        "{} bytes:\n{text}",
        text.len()
    );
    assert!(text.contains("- the one rule: short"), "{text}");
    assert!(!text.contains("stray"), "{text}");
    assert!(text.contains("- topical 39: word"), "newest first:\n{text}");
    let shown = text.matches("\n- topical ").count();
    assert!(shown > 0 && shown < 40, "{shown} shown:\n{text}");
    assert!(
        text.ends_with(&format!(
            "\n{} more docs for project alpha; tasqx_search_memory reaches them.",
            40 - shown
        )),
        "{text}"
    );
}

/// PR #48 review: topical fill reads as context, not as a ruling to follow
/// — it sits under its own heading, after every standing entry.
#[test]
fn topical_entries_sit_under_their_own_heading_after_standing_entries() {
    let engine = engine();
    engine.project_create(&json!({ "name": "alpha" })).unwrap();
    add_doc(&engine, "alpha rule", "scoped", Some("alpha"), true);
    add_doc(
        &engine,
        "alpha note",
        "unscoped context",
        Some("alpha"),
        false,
    );

    let text = rulings_of(&McpServer::new(&engine, Scope::Write));
    let heading = text
        .find("Recent notes for project alpha (context, not rulings):")
        .unwrap_or_else(|| panic!("no topical heading:\n{text}"));
    let standing_at = text.find("alpha rule").expect("standing title present");
    let topical_at = text.find("alpha note").expect("topical title present");
    assert!(standing_at < heading, "{text}");
    assert!(topical_at > heading, "{text}");
}

/// PR #48 review: with nothing standing, the section must not announce
/// rulings it does not have — only the "Recent notes" heading appears.
#[test]
fn with_only_topical_docs_the_section_carries_no_standing_rulings_heading() {
    let engine = engine();
    engine.project_create(&json!({ "name": "alpha" })).unwrap();
    add_doc(
        &engine,
        "alpha note",
        "unscoped context",
        Some("alpha"),
        false,
    );

    let text = rulings_of(&McpServer::new(&engine, Scope::Write));
    assert!(!text.contains("Standing rulings"), "{text}");
    assert!(
        text.starts_with("Recent notes for project alpha (default project; context, not rulings):"),
        "{text}"
    );
    assert!(text.contains("alpha note"), "{text}");
}

/// #686: with no standing docs the notes heading is the section's first, so it
/// names how the project was inferred, as the standing header does; with
/// standing docs above it the header already says so and the heading stays.
#[test]
fn the_notes_heading_names_the_source_when_it_opens_the_section() {
    let engine = engine();
    engine.project_create(&json!({ "name": "alpha" })).unwrap();
    engine.project_create(&json!({ "name": "beta" })).unwrap();
    add_doc(&engine, "alpha note", "alpha context", Some("alpha"), false);
    add_doc(&engine, "beta note", "beta context", Some("beta"), false);

    let by_dir = McpServer::new(&engine, Scope::Write).with_workdir(Some(temp_repo("beta")));
    let text = rulings_of(&by_dir);
    assert!(
        text.starts_with(
            "Recent notes for project beta (working directory; context, not rulings):"
        ),
        "{text}"
    );

    let text = rulings_of(&McpServer::new(&engine, Scope::Write));
    assert!(
        text.starts_with("Recent notes for project alpha (default project; context, not rulings):"),
        "{text}"
    );

    add_doc(&engine, "alpha rule", "alpha only", Some("alpha"), true);
    let text = rulings_of(&McpServer::new(&engine, Scope::Write));
    assert!(
        text.contains("\n\nRecent notes for project alpha (context, not rulings):"),
        "{text}"
    );
}

/// PR #48 review: `session_rulings` bounds what one session reads with
/// `LIMIT 256`, so the footer's count must come from a separate `COUNT(*)`
/// (`topical_total`) rather than the length of what was actually fetched,
/// once a project holds more than that.
#[test]
fn the_footer_counts_every_topical_doc_not_only_the_ones_read() {
    let engine = engine();
    engine.project_create(&json!({ "name": "alpha" })).unwrap();
    for i in 0..300 {
        add_doc(
            &engine,
            &format!("topical {i}"),
            "short body",
            Some("alpha"),
            false,
        );
    }

    let text = rulings_of(&McpServer::new(&engine, Scope::Write));
    let shown = text.matches("\n- topical ").count();
    assert!(shown > 0 && shown < 300, "{shown} shown:\n{text}");
    assert!(
        text.ends_with(&format!(
            "\n{} more docs for project alpha; tasqx_search_memory reaches them.",
            300 - shown
        )),
        "{text}"
    );
}

/// #96/D157, amended by D246: standing docs are never dropped. When their
/// gists overflow the budget, the top-ranked ones keep their gist until the
/// budget is full, every other title is still listed, and the section says
/// how many got a gist and to consolidate.
#[test]
fn an_oversized_standing_set_gives_the_top_rulings_their_gist_and_lists_the_rest() {
    let engine = engine();
    engine.project_create(&json!({ "name": "alpha" })).unwrap();
    let long = "gisttext ".repeat(40);
    // The oldest gist is short enough to fit where the long ones stopped:
    // the gists are still the first ones, not whichever fit.
    add_doc(&engine, "ruling 0", "brief", Some("alpha"), true);
    for i in 1..20 {
        add_doc(&engine, &format!("ruling {i}"), &long, Some("alpha"), true);
    }
    add_doc(&engine, "topical doc", "fill", Some("alpha"), false);

    // D246 is the task-aware path's contract; the handshake is D252's.
    let text = section_for(&engine, None);
    assert!(text.contains("\n- ruling 0\n"), "{text}");
    let with_gist = text.matches(": gisttext").count();
    assert!(
        with_gist > 0 && with_gist < 19,
        "{with_gist} gists:\n{text}"
    );
    // D157's order is newest first, so the gists are the newest rulings'
    // and nothing past the first title-only entry carries one.
    for i in 1..20 {
        let gist = text.contains(&format!("\n- ruling {i}: gisttext"));
        let bare = text.contains(&format!("\n- ruling {i}\n"));
        assert!(gist != bare, "ruling {i}:\n{text}");
        assert_eq!(gist, i >= 20 - with_gist, "ruling {i}:\n{text}");
    }
    assert!(!text.contains("topical doc"), "{text}");
    assert!(
        text.ends_with(&format!(
            "\n20 standing rulings exceed the {}-byte session budget, so the first \
             {with_gist} carry their gist and the rest only their title; list them with \
             `tasqx memory list --standing` and merge or clear some.",
            tasqx_core::mcp::STANDING_RULINGS_BUDGET
        )),
        "{text}"
    );
    assert!(
        text.len() <= tasqx_core::mcp::STANDING_RULINGS_BUDGET,
        "{} bytes:\n{text}",
        text.len()
    );
}

/// The overflowing store the D246 task tests share: twenty newer rulings on
/// nothing in particular, and the oldest one, about signing keys, last in
/// D157's order. Task 1 is about signing keys, task 2 about nothing in it.
fn signing_store() -> Engine {
    let engine = engine();
    engine.project_create(&json!({ "name": "alpha" })).unwrap();
    add_doc(
        &engine,
        "signing ruling",
        "Release signing keys rotate every quarter.",
        Some("alpha"),
        true,
    );
    let long = "gisttext ".repeat(40);
    for i in 0..20 {
        add_doc(&engine, &format!("ruling {i}"), &long, Some("alpha"), true);
    }
    for title in ["rotate the release signing keys", "tidy the changelog"] {
        engine
            .task_add(&json!({ "title": title, "project": "alpha" }))
            .unwrap();
    }
    engine
}

fn section_for(engine: &Engine, task: Option<Value>) -> String {
    McpServer::rulings_section(engine, None, task.as_ref())
        .unwrap()
        .expect("a section")
}

/// D246: with a task known, a ruling relevant to it outranks newer irrelevant
/// ones and keeps its gist; without one, D157's order leaves it a title.
#[test]
fn with_a_task_a_relevant_ruling_outranks_newer_irrelevant_ones() {
    let engine = signing_store();
    let gist = "\n- signing ruling: Release signing keys rotate every quarter.";

    let plain = section_for(&engine, None);
    assert!(plain.contains("\n- signing ruling\n"), "{plain}");

    let text = section_for(&engine, Some(json!(1)));
    assert!(text.contains(gist), "{text}");
    assert!(
        text.len() <= tasqx_core::mcp::STANDING_RULINGS_BUDGET,
        "{text}"
    );
    // A task the ruling has nothing to do with leaves D157's order alone.
    assert_eq!(section_for(&engine, Some(json!(2))), plain);
}

/// D246: a ruling pinned on a task (a `pins` link from the task to the doc)
/// arrives in full, first, in every section for that task, and only for it,
/// even when the pins alone outgrow the budget.
#[test]
fn a_ruling_pinned_on_a_task_arrives_in_full_ahead_of_ranking() {
    let engine = signing_store();
    let docs = engine
        .memory_list(&json!({ "standing": true, "limit": 50 }))
        .unwrap();
    let pinned: Vec<String> = (0..14).map(|i| format!("ruling {i}")).collect();
    for d in docs["docs"].as_array().unwrap() {
        if pinned.iter().any(|t| d["title"] == t.as_str()) {
            let to = format!("memory:{}", d["id"].as_str().unwrap());
            engine
                .link_add(&json!({ "from": 2, "to": to, "relation": "pins" }))
                .unwrap();
        }
    }

    let text = section_for(&engine, Some(json!(2)));
    assert!(
        text.len() > tasqx_core::mcp::STANDING_RULINGS_BUDGET,
        "{text}"
    );
    let entries: Vec<&str> = text.lines().filter(|l| l.starts_with("- ")).collect();
    for (i, line) in entries[..14].iter().enumerate() {
        assert!(line.contains(": gisttext"), "entry {i}:\n{text}");
        let title = line[2..].split(':').next().unwrap();
        assert!(pinned.iter().any(|t| t == title), "entry {i}:\n{text}");
    }
    assert_eq!(entries.len(), 21, "each ruling once:\n{text}");
    // Per task: the other task and the plain handshake do not carry the pin.
    for other in [
        section_for(&engine, Some(json!(1))),
        section_for(&engine, None),
    ] {
        assert!(other.contains("\n- ruling 0\n"), "{other}");
    }
}

/// D246: a pinned doc that is not standing is shown once, among the pins,
/// never again as topical fill, and is not counted as a doc left out.
#[test]
fn a_pinned_project_note_is_not_repeated_as_topical_fill() {
    let engine = engine();
    engine.project_create(&json!({ "name": "alpha" })).unwrap();
    add_doc(&engine, "a ruling", "Rule body.", Some("alpha"), true);
    add_doc(&engine, "pinned note", "Note body.", Some("alpha"), false);
    add_doc(&engine, "other note", "Other body.", Some("alpha"), false);
    engine
        .task_add(&json!({ "title": "unrelated work", "project": "alpha" }))
        .unwrap();
    let docs = engine.memory_list(&json!({ "limit": 50 })).unwrap();
    let id = docs["docs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["title"] == "pinned note")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    engine
        .link_add(&json!({ "from": 1, "to": format!("memory:{id}"), "relation": "pins" }))
        .unwrap();

    let text = section_for(&engine, Some(json!(1)));
    assert_eq!(text.matches("pinned note").count(), 1, "{text}");
    assert!(text.contains("\n- other note: Other body."), "{text}");
    assert!(!text.contains("more docs"), "{text}");
}

#[test]
fn the_gist_is_the_first_paragraph_without_frontmatter() {
    let engine = engine();
    add_doc(
        &engine,
        "fm rule",
        "---\nstatus: accepted\n---\n\nFirst   paragraph\nwraps here.\n\nSecond paragraph.",
        None,
        true,
    );
    // A body that is frontmatter alone has no gist: the entry is its title.
    add_doc(
        &engine,
        "bare rule",
        "---\nstatus: accepted\n---\n",
        None,
        true,
    );
    let text = rulings_of(&McpServer::new(&engine, Scope::Write));
    // Newest first: the bare rule was written last.
    assert!(
        text.ends_with("\n- fm rule: First paragraph wraps here."),
        "{text}"
    );
    assert!(text.contains("\n- bare rule\n"), "{text}");
    assert!(!text.contains("---") && !text.contains("Second"), "{text}");
}

/// Read-only sessions get the rulings too: they are what an earlier session
/// decided, and a read-only agent must follow them as much as any other. The
/// section's own prose (here with its footer) names no tool this scope lacks.
#[test]
fn initialize_instructions_under_read_scope_carry_standing_rulings() {
    let engine = engine();
    engine.project_create(&json!({ "name": "alpha" })).unwrap();
    add_doc(&engine, "global rule", "everywhere", None, true);
    for i in 0..40 {
        add_doc(
            &engine,
            &format!("topical {i}"),
            &"word ".repeat(80),
            Some("alpha"),
            false,
        );
    }
    let text = rulings_of(&McpServer::new(&engine, Scope::Read));
    assert!(text.contains("- global rule: everywhere"), "{text}");
    assert!(text.contains("more docs for project alpha"), "{text}");
    let roster = tasqx_core::mcp::tool_roster();
    for name in tool_names_in(&text) {
        assert!(
            roster.iter().any(|(n, w)| *n == name && !*w),
            "the read-scope rulings name {name:?}, not a read tool:\n{text}"
        );
    }
}

// ---- initialize's memory-refresh sweep (D180, #791) -------------------------

/// One file on disk, imported with the origin metadata `memory.import` needs
/// to track it (D180) — the same triple `memory.refresh`'s own tests build by
/// hand, trimmed to the one doc each sweep test here needs.
fn import_origin_doc(engine: &Engine, dir: &std::path::Path, name: &str, text: &str) -> String {
    let path = dir.join(name);
    std::fs::write(&path, text).expect("write the doc file");
    let meta = std::fs::metadata(&path).expect("metadata");
    let imported = engine
        .memory_import(&json!({
            "docs": [{
                "title": name,
                "body": text,
                "source": format!("docs/{name}"),
                "origin_path": path.to_string_lossy(),
                "origin_mtime": tasqx_core::memory_doc::unix_seconds(&meta).expect("an mtime"),
                "origin_size": meta.len(),
            }]
        }))
        .expect("import the doc");
    imported["docs"][0]["id"]
        .as_str()
        .expect("an id")
        .to_string()
}

/// D314 (task #27): `initialize` writes nothing, so a handshake never waits
/// on another writer's lock. The sweep (#791) runs at the first tool or
/// prompt call after it, and its line moves to the `session` prompt (D306),
/// where it is the only place it is shown.
#[test]
fn initialize_writes_nothing_and_the_sweep_runs_at_the_first_call() {
    let engine = engine();
    let dir = temp_workdir("refresh-a");
    import_origin_doc(&engine, &dir, "a.md", "before the edit");
    std::fs::write(dir.join("a.md"), "after the edit, freshly reimported").expect("edit the file");
    let stale = |engine: &Engine| {
        engine
            .memory_refresh(&json!({ "dry_run": true }))
            .expect("dry sweep")["refreshed"]
            .as_array()
            .map_or(0, Vec::len)
    };

    let server = McpServer::new(&engine, Scope::Write);
    let text = instructions_from(&server);
    assert_eq!(
        text,
        tasqx_core::mcp::instructions(Scope::Write),
        "initialize must carry no freshness line"
    );
    assert_eq!(stale(&engine), 1, "initialize refreshed the doc");

    let note =
        server.handle_message(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
    assert!(note.is_none(), "{note:?}");
    assert_eq!(
        stale(&engine),
        1,
        "initialized ran the sweep ahead of the first call"
    );
    let found = call(
        &server,
        2,
        "tasqx_search_memory",
        json!({ "query": "reimported" }),
    );
    assert_eq!(tool_text(&found)["count"], 1, "{found}");

    // D306: the `session` prompt carries the line and runs no second sweep,
    // so a later edit on disk stays unread until the next session.
    std::fs::write(dir.join("a.md"), "a second edit, never swept").expect("edit again");
    let prompt = server
        .handle_message(&json!({
            "jsonrpc": "2.0", "id": 3, "method": "prompts/get",
            "params": { "name": "session" }
        }))
        .unwrap();
    let prompt = prompt["result"]["messages"][0]["content"]["text"]
        .as_str()
        .expect("prompt text");
    assert!(
        prompt.ends_with(&format!(
            "memory: 1 doc(s) refreshed from disk.\n\n{}",
            tasqx_core::mcp::instructions(Scope::Write)
        )),
        "{prompt}"
    );
    assert_eq!(stale(&engine), 1, "the prompt ran a second sweep");
}

/// D314: a client that calls a tool before it sends
/// `notifications/initialized` still reads swept memory, and the
/// notification arriving late does not sweep again.
#[test]
fn a_tool_call_before_initialized_runs_the_sweep_first_and_only_once() {
    let engine = engine();
    let dir = temp_workdir("refresh-early");
    import_origin_doc(&engine, &dir, "a.md", "before the edit");
    std::fs::write(dir.join("a.md"), "after the edit, freshly reimported").expect("edit the file");
    let server = McpServer::new(&engine, Scope::Write);
    instructions_from(&server);
    let found = call(
        &server,
        2,
        "tasqx_search_memory",
        json!({ "query": "reimported" }),
    );
    assert_eq!(tool_text(&found)["count"], 1, "{found}");

    std::fs::write(dir.join("a.md"), "a second edit, never swept").expect("edit again");
    server.handle_message(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
    let swept = call(
        &server,
        3,
        "tasqx_search_memory",
        json!({ "query": "swept" }),
    );
    assert_eq!(tool_text(&swept)["count"], 0, "a second sweep ran: {swept}");
}

/// #791: a store nothing has imported with an origin is a sweep with nothing
/// to check, so the handshake stays exactly D141's text — the same guarantee
/// the empty-store test above already holds for a store with no docs at all,
/// restated for the sweep this task adds.
#[test]
fn initialize_with_no_origin_docs_leaves_instructions_byte_identical() {
    let engine = engine();
    add_doc(&engine, "hand-written", "no file behind it", None, false);
    let server = McpServer::new(&engine, Scope::Write);
    assert_eq!(
        instructions_from(&server),
        tasqx_core::mcp::instructions(Scope::Write),
        "a store with no origin docs must add no memory line"
    );
}

/// Imports a doc whose origin file is `origin_path`, with no file behind it.
fn import_missing_doc(engine: &Engine, name: &str, origin_path: &std::path::Path) {
    engine
        .memory_import(&json!({
            "docs": [{
                "title": name,
                "body": "gone",
                "source": format!("docs/{name}"),
                "origin_path": origin_path.to_string_lossy(),
                "origin_mtime": 1,
                "origin_size": 4,
            }]
        }))
        .expect("import the doc");
}

/// #4219 (D255): a file deleted from a folder that exists here is still
/// reported in the handshake; one from an absent folder is another machine's.
#[test]
fn the_freshness_line_counts_only_missing_files_whose_folder_exists() {
    let engine = engine();
    let dir = temp_workdir("refresh-missing");
    import_missing_doc(&engine, "local.md", &dir.join("deleted.md"));
    import_missing_doc(&engine, "foreign.md", &dir.join("no-such-dir").join("x.md"));
    let server = McpServer::new(&engine, Scope::Write);
    assert_eq!(
        server.memory_refresh_line().as_deref(),
        Some("memory: 1 source file(s) missing (tasqx memory import --refresh lists them).")
    );
    // memory.refresh itself still lists both.
    let all = engine.memory_refresh(&json!({})).expect("refresh");
    assert_eq!(all["missing"].as_array().map(Vec::len), Some(2));
}

/// #4219 (D255): only foreign-path misses leave no line; with a refreshed
/// doc the line carries the refreshed part alone.
#[test]
fn foreign_only_missing_files_add_no_missing_part() {
    let engine = engine();
    let dir = temp_workdir("refresh-foreign");
    import_missing_doc(&engine, "a.md", &dir.join("no-such-dir").join("a.md"));
    import_missing_doc(&engine, "b.md", std::path::Path::new("relative.md"));
    let server = McpServer::new(&engine, Scope::Write);
    assert_eq!(server.memory_refresh_line(), None);

    import_origin_doc(&engine, &dir, "c.md", "before");
    std::fs::write(dir.join("c.md"), "after, longer").expect("edit");
    assert_eq!(
        server.memory_refresh_line().as_deref(),
        Some("memory: 1 doc(s) refreshed from disk.")
    );
}

/// #791: a read-only scope may not write the re-read docs the sweep would
/// store, so it must not run at all — the old text is still all
/// `tasqx_search_memory` finds, and `instructions` carries no memory line.
#[test]
fn initialize_under_read_scope_does_not_run_the_sweep() {
    let engine = engine();
    let dir = temp_workdir("refresh-c");
    import_origin_doc(&engine, &dir, "a.md", "before the edit");
    std::fs::write(dir.join("a.md"), "after the edit, freshly reimported").expect("edit the file");

    let server = McpServer::new(&engine, Scope::Read);
    assert_eq!(
        instructions_from(&server),
        tasqx_core::mcp::instructions(Scope::Read),
        "a read-only initialize must carry no memory line"
    );

    let old = call(
        &server,
        2,
        "tasqx_search_memory",
        json!({ "query": "before" }),
    );
    assert_eq!(tool_text(&old)["count"], 1, "the old text: {old}");
    let new = call(
        &server,
        3,
        "tasqx_search_memory",
        json!({ "query": "reimported" }),
    );
    assert_eq!(
        tool_text(&new)["count"],
        0,
        "a read-only session must not have re-read the file: {new}"
    );
}

// ---- annotation.add over MCP -------------------------------------------------

#[test]
fn annotate_tool_round_trips_multiline_markdown() {
    let engine = engine();
    let server = McpServer::new(&engine, Scope::Write);

    let added = call(&server, 1, "tasqx_add_task", json!({ "title": "carrier" }));
    let short_id = tool_text(&added)["short_id"].as_i64().expect("short_id");

    // The body is exactly the feature-context shape the tool exists for:
    // multi-line markdown with headers, checkboxes, and a fenced code block.
    let body = "## Context\n\n- [ ] server-side recompute\n\n```rust\nfn f() {}\n```";
    let annotated = call(
        &server,
        2,
        "tasqx_annotate_task",
        json!({ "ref": short_id, "body": body }),
    );
    assert!(!is_error(&annotated), "annotate failed: {annotated}");
    let ann = &tool_text(&annotated)["annotation"];
    assert_eq!(ann["body"], body, "body must survive byte-for-byte");
    assert!(
        ann["created"].is_string(),
        "annotation carries its timestamp"
    );

    // The annotation is readable back through tasqx_get_task, unmangled. Read
    // from the machine block, which D151 made opt-in.
    let got = call(
        &server,
        3,
        "tasqx_get_task",
        json!({ "ref": short_id, "include_json": true }),
    );
    assert_eq!(tool_json(&got)["annotations"][0]["body"], body);
}

#[test]
fn annotate_tool_without_body_is_bad_request_not_panic() {
    let engine = engine();
    let server = McpServer::new(&engine, Scope::Write);
    let added = call(&server, 1, "tasqx_add_task", json!({ "title": "carrier" }));
    let short_id = tool_text(&added)["short_id"].as_i64().expect("short_id");

    let resp = call(
        &server,
        2,
        "tasqx_annotate_task",
        json!({ "ref": short_id }),
    );
    assert!(is_error(&resp), "missing body must be an isError result");
    let msg = resp["result"]["content"][0]["text"].as_str().unwrap();
    assert!(
        msg.contains("body"),
        "error should name the missing field: {msg}"
    );
}

// ---- dependency.add over MCP ---------------------------------------------------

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

#[test]
fn new_relationship_tools_are_write_scoped() {
    let engine = engine();
    let server = McpServer::new(&engine, Scope::Read);
    for (id, name, args) in [
        (1, "tasqx_annotate_task", json!({ "ref": 1, "body": "x" })),
        (
            2,
            "tasqx_add_dependency",
            json!({ "ref": 1, "depends_on": 2 }),
        ),
    ] {
        let resp = call(&server, id, name, args);
        assert!(is_error(&resp), "{name} must be refused under read scope");
        let msg = resp["result"]["content"][0]["text"].as_str().unwrap();
        assert!(
            msg.contains("read-only") || msg.contains("write scope"),
            "{name} refusal should say why: {msg}"
        );
    }
}

// ---- clientInfo -> lifecycle correlation (#12) ---------------------------------

/// The newest event payload of the given op, straight from the store — events
/// are the durable correlation record, so this is the surface under test.
fn event_payload(engine: &Engine, op: &str) -> Value {
    let raw: String = engine
        .conn()
        .query_row(
            "SELECT payload FROM events WHERE op = ?1 ORDER BY id DESC LIMIT 1",
            [op],
            |r| r.get(0),
        )
        .unwrap();
    serde_json::from_str(&raw).unwrap()
}

#[test]
fn client_info_from_initialize_is_stamped_onto_start_and_done_events() {
    let engine = engine();
    let server = McpServer::new(&engine, Scope::Write);
    server
        .handle_message(&json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": {
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": { "name": "claude-code", "version": "2.1.0" }
            }
        }))
        .expect("initialize is a request");

    let added = call(&server, 2, "tasqx_add_task", json!({ "title": "carrier" }));
    let sid = tool_text(&added)["short_id"].as_i64().expect("short_id");

    let started = call(&server, 3, "tasqx_start_timer", json!({ "ref": sid }));
    assert!(!is_error(&started), "start failed: {started}");
    assert_eq!(
        event_payload(&engine, "start")["client"],
        "claude-code 2.1.0",
        "the start event must name the tool captured at initialize"
    );

    let done = call(&server, 4, "tasqx_complete_task", json!({ "ref": sid }));
    assert!(!is_error(&done), "done failed: {done}");
    assert_eq!(
        event_payload(&engine, "done")["client"],
        "claude-code 2.1.0",
        "the done event must name the tool captured at initialize"
    );
}

/// The expected_rev rule carried over: a caller that supplies its own
/// `client` is respected, and a session that never sent clientInfo injects
/// nothing rather than an empty string the engine would refuse.
#[test]
fn a_caller_supplied_client_wins_and_no_client_info_injects_nothing() {
    let engine = engine();
    let server = McpServer::new(&engine, Scope::Write);
    // No initialize at all: nothing to inject.
    let added = call(&server, 1, "tasqx_add_task", json!({ "title": "carrier" }));
    let sid = tool_text(&added)["short_id"].as_i64().expect("short_id");
    let started = call(&server, 2, "tasqx_start_timer", json!({ "ref": sid }));
    assert!(!is_error(&started), "start failed: {started}");
    assert!(
        event_payload(&engine, "start").get("client").is_none(),
        "no clientInfo, no client key"
    );

    let done = call(
        &server,
        3,
        "tasqx_complete_task",
        json!({ "ref": sid, "client": "my-wrapper 0.1" }),
    );
    assert!(!is_error(&done), "done failed: {done}");
    assert_eq!(
        event_payload(&engine, "done")["client"],
        "my-wrapper 0.1",
        "an explicit client must not be overwritten"
    );
}

// ---- self-reported tokens on complete (#13) ------------------------------------

#[test]
fn complete_task_with_token_args_records_a_self_report() {
    let engine = engine();
    let server = McpServer::new(&engine, Scope::Write);
    server
        .handle_message(&json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": {
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": { "name": "cursor", "version": "1.3" }
            }
        }))
        .expect("initialize is a request");

    let added = call(&server, 2, "tasqx_add_task", json!({ "title": "carrier" }));
    let sid = tool_text(&added)["short_id"].as_i64().expect("short_id");

    // No `tool` supplied: the injected client is the attribution fallback.
    let done = call(
        &server,
        3,
        "tasqx_complete_task",
        json!({
            "ref": sid,
            "model": "gpt-5.4",
            "input_tokens": 500,
            "output_tokens": 60,
            "cache_read_tokens": 2000
        }),
    );
    assert!(!is_error(&done), "complete failed: {done}");
    assert_eq!(tool_text(&done)["status"], "done");

    let got = tool_json(&call(
        &server,
        4,
        "tasqx_get_task",
        json!({ "ref": sid, "include_json": true }),
    ));
    let m = &got["tokens"][0];
    assert_eq!(m["tool"], "cursor 1.3");
    assert_eq!(m["source"], "self-report");
    assert_eq!(m["confidence"], "medium");
    assert_eq!(m["model"], "gpt-5.4");
    assert_eq!(m["input_tokens"], 500);
    assert_eq!(m["output_tokens"], 60);
    assert_eq!(m["cache_read_tokens"], 2000);
    assert_eq!(m["cache_creation_tokens"], 0);

    // The done event echoes the measurement and no token.add event exists —
    // one mutation, one event.
    assert_eq!(event_payload(&engine, "done")["tokens"], *m);
    let token_add_events: i64 = engine
        .conn()
        .query_row(
            "SELECT COUNT(*) FROM events WHERE op = 'token.add'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(token_add_events, 0);
}

/// D50: a completion with no self-report answers with a `tokens_hint` nudging
/// the machine caller toward the primary channel. Response key only — never an
/// event key, and it asserts nothing about ownership or spend.
#[test]
fn complete_task_without_token_args_carries_the_self_report_hint() {
    let engine = engine();
    let server = McpServer::new(&engine, Scope::Write);

    let added = call(&server, 1, "tasqx_add_task", json!({ "title": "quiet" }));
    let sid = tool_text(&added)["short_id"].as_i64().expect("short_id");

    let done = call(&server, 2, "tasqx_complete_task", json!({ "ref": sid }));
    assert!(!is_error(&done), "complete failed: {done}");
    assert_eq!(
        tool_text(&done)["tokens_hint"],
        "no token counts were self-reported; log-parse attribution is a \
         best-effort fallback — pass input_tokens/output_tokens/\
         cache_read_tokens/cache_creation_tokens on completion for a \
         reliable measurement",
        "the unmeasured completion must nudge toward self-report"
    );
    // The hint is a response key, never an event: the done event payload
    // stays exactly the shape the one-event-per-mutation invariant pins.
    assert!(
        event_payload(&engine, "done").get("tokens_hint").is_none(),
        "tokens_hint leaked into the done event payload"
    );
}

/// The counterpart: a completion that DID self-report gets no hint — it would
/// recommend what already happened.
#[test]
fn complete_task_with_token_args_carries_no_hint() {
    let engine = engine();
    let server = McpServer::new(&engine, Scope::Write);

    let added = call(&server, 1, "tasqx_add_task", json!({ "title": "measured" }));
    let sid = tool_text(&added)["short_id"].as_i64().expect("short_id");

    let done = call(
        &server,
        2,
        "tasqx_complete_task",
        json!({ "ref": sid, "tool": "claude-code", "input_tokens": 12, "output_tokens": 3 }),
    );
    assert!(!is_error(&done), "complete failed: {done}");
    assert!(
        tool_text(&done).get("tokens_hint").is_none(),
        "a self-reported completion must not carry the hint"
    );
}

/// D205 (#1115): an agent reads the completion in order, and the unproven
/// warning must not sit behind the longer token nudge. The text block is the
/// serialized result, so the order asserted is the order sent; the wording
/// names failed and open apart.
#[test]
fn complete_task_leads_with_the_checks_hint_naming_failed_and_open() {
    let engine = engine();
    let server = McpServer::new(&engine, Scope::Write);

    let added = call(&server, 1, "tasqx_add_task", json!({ "title": "unproven" }));
    let sid = tool_text(&added)["short_id"].as_i64().expect("short_id");
    let mut ids = Vec::new();
    for (id, body) in [(2, "tried and failed"), (3, "never looked at")] {
        let checked = call(
            &server,
            id,
            "tasqx_add_check",
            json!({ "ref": sid, "body": body }),
        );
        ids.push(
            tool_text(&checked)["check"]["id"]
                .as_str()
                .expect("check id")
                .to_string(),
        );
    }
    let set = call(
        &server,
        4,
        "tasqx_set_check",
        json!({ "ref": sid, "check_id": ids[0], "state": "failed" }),
    );
    assert!(!is_error(&set), "set_check failed: {set}");

    let done = call(&server, 5, "tasqx_complete_task", json!({ "ref": sid }));
    assert!(!is_error(&done), "complete failed: {done}");
    let text = done["result"]["content"][0]["text"]
        .as_str()
        .expect("text block");
    let checks_at = text.find("\"checks_hint\"").expect("checks_hint is sent");
    let tokens_at = text.find("\"tokens_hint\"").expect("tokens_hint is sent");
    assert!(
        checks_at < tokens_at,
        "checks_hint must come before tokens_hint: {text}"
    );
    let hint = tool_text(&done)["checks_hint"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    assert!(
        hint.starts_with("completed with 1 acceptance check failed and 1 still open;"),
        "the hint names failed and open apart: {hint}"
    );
}

/// D153: the closing card a person reads after a completion comes out of
/// `tasqx_complete_task` itself, so the `tasqx_get_task` re-read that used to
/// follow every completion disappears. The JSON block behind it is the frozen
/// `task.done` result, unchanged by the view.
#[test]
fn complete_task_with_view_card_leads_with_the_closing_card_and_keeps_its_json() {
    let engine = engine();
    let server = McpServer::new(&engine, Scope::Write);

    let finish = |id: i64, title: &str, view: Option<&str>| {
        let added = call(&server, id, "tasqx_add_task", json!({ "title": title }));
        let sid = tool_text(&added)["short_id"].as_i64().expect("short_id");
        let annotated = call(
            &server,
            id + 1,
            "tasqx_annotate_task",
            json!({ "ref": sid, "body": "Shipped the widget.\n\nDetails." }),
        );
        assert!(!is_error(&annotated), "annotate failed: {annotated}");
        let checked = call(
            &server,
            id + 2,
            "tasqx_add_check",
            json!({ "ref": sid, "body": "the widget ships" }),
        );
        assert!(!is_error(&checked), "add_check failed: {checked}");
        let check_id = tool_text(&checked)["check"]["id"]
            .as_str()
            .expect("check id")
            .to_string();
        let mut args = json!({ "ref": sid, "checks_passed": [check_id] });
        if let Some(v) = view {
            args["view"] = json!(v);
        }
        let done = call(&server, id + 3, "tasqx_complete_task", args);
        assert!(!is_error(&done), "complete failed: {done}");
        (sid, done)
    };

    let (sid, done) = finish(1, "carded", Some("card"));
    let blocks = done["result"]["content"]
        .as_array()
        .expect("content is an array");
    assert_eq!(blocks.len(), 2, "card + JSON, nothing else: {done}");

    let card = blocks[0]["text"].as_str().expect("the card block");
    assert!(
        card.starts_with("```text\n\u{250c}") && card.ends_with("```\n"),
        "block 0 must be the fenced box card: {card:?}"
    );
    assert!(
        card.contains("Delivered") && card.contains("Shipped the widget."),
        "the card must be the task AS COMPLETED: {card}"
    );
    assert!(
        card.contains("[x]"),
        "the card must show the check it was completed with: {card}"
    );

    let result = tool_json(&done);
    assert_eq!(result["status"], "done");
    assert_eq!(result["short_id"], sid);

    // The same completion without `view`: one block, and the very same JSON
    // keys — the view changes the wrapping, never the frozen result (D56).
    let (_, plain) = finish(10, "plain", None);
    assert_eq!(
        plain["result"]["content"]
            .as_array()
            .expect("content is an array")
            .len(),
        1,
        "no view means the single JSON block it has always been: {plain}"
    );
    let keys = |v: &Value| {
        let mut k: Vec<String> = v
            .as_object()
            .expect("an object result")
            .keys()
            .cloned()
            .collect();
        k.sort();
        k
    };
    assert_eq!(
        keys(&result),
        keys(&tool_json(&plain)),
        "view: \"card\" must not add, drop or rename a `task.done` field"
    );
}

/// An unreadable `view` is refused BEFORE dispatch, so the refusal costs the
/// caller nothing: the task is still there to complete with a spelling the
/// transport knows.
#[test]
fn a_closing_card_over_the_budget_gives_way_to_a_notice_and_the_json_still_arrives() {
    let engine = engine();
    let server = McpServer::new(&engine, Scope::Write);
    let added = call(
        &server,
        1,
        "tasqx_add_task",
        json!({ "title": "Sixty long checks" }),
    );
    let sid = tool_text(&added)["short_id"].clone();
    // Each check wraps to ~9 card lines; sixty of them is a card well past
    // the budget, and there is no annotation page whose cutting could help.
    for i in 0..60 {
        let body = format!("check {i}: {}", "criterion ".repeat(50));
        let checked = call(
            &server,
            100 + i,
            "tasqx_add_check",
            json!({ "ref": sid, "body": body }),
        );
        assert!(!is_error(&checked), "add_check failed: {checked}");
    }
    let done = call(
        &server,
        2,
        "tasqx_complete_task",
        json!({ "ref": sid, "view": "card" }),
    );
    assert!(!is_error(&done), "complete failed: {done}");
    let blocks = done["result"]["content"]
        .as_array()
        .expect("content is an array");
    assert_eq!(blocks.len(), 2, "notice + JSON: {done}");
    let notice = blocks[0]["text"].as_str().expect("the notice block");
    assert!(
        notice.starts_with("Closing card omitted") && notice.contains("tasqx_get_task"),
        "an over-budget card is replaced by a notice naming the read that draws it: {notice}"
    );
    let total: usize = blocks
        .iter()
        .map(|b| b["text"].as_str().map(str::len).unwrap_or(0))
        .sum();
    assert!(total <= 24_576, "{total} bytes is over the budget");
    let result = tool_json(&done);
    assert_eq!(
        result["status"], "done",
        "the completion itself is untouched"
    );
}

#[test]
fn complete_task_with_an_unreadable_view_is_refused_before_it_completes() {
    let engine = engine();
    let server = McpServer::new(&engine, Scope::Write);
    let added = call(&server, 1, "tasqx_add_task", json!({ "title": "survivor" }));
    let sid = tool_text(&added)["short_id"].as_i64().expect("short_id");

    let refused = call(
        &server,
        2,
        "tasqx_complete_task",
        json!({ "ref": sid, "view": "table" }),
    );
    assert!(
        is_error(&refused),
        "an unknown view must be an isError result"
    );
    let msg = refused["result"]["content"][0]["text"]
        .as_str()
        .expect("error text");
    assert!(msg.contains("view"), "the error must name `view`: {msg}");

    let got = tool_json(&call(
        &server,
        3,
        "tasqx_get_task",
        json!({ "ref": sid, "include_json": true }),
    ));
    assert_eq!(
        got["status"], "pending",
        "a refused view must not have completed the task: {got}"
    );
}

// ---- memory over MCP (D41) ---------------------------------------------------

#[test]
fn memory_add_is_write_scoped_but_search_works_read_only() {
    let engine = engine();

    // Seed one doc through a write session.
    let writer = McpServer::new(&engine, Scope::Write);
    let added = call(
        &writer,
        1,
        "tasqx_add_memory",
        json!({ "title": "Deploy runbook", "body": "deploys go through the blue-green pipeline" }),
    );
    assert!(!is_error(&added), "add_memory failed: {added}");
    assert!(tool_text(&added)["id"].is_string());

    // A read-only session can consult knowledge but not write it.
    let reader = McpServer::new(&engine, Scope::Read);
    let found = call(
        &reader,
        2,
        "tasqx_search_memory",
        json!({ "query": "blue-green" }),
    );
    assert!(!is_error(&found), "search under read scope failed: {found}");
    assert_eq!(tool_text(&found)["count"], 1);

    let refused = call(
        &reader,
        3,
        "tasqx_add_memory",
        json!({ "title": "nope", "body": "nope" }),
    );
    assert!(is_error(&refused), "add_memory must be refused read-only");
}

#[test]
fn search_memory_schema_advertises_the_scope_enum() {
    let engine = engine();
    let server = McpServer::new(&engine, Scope::Read);
    let listed = server
        .handle_message(&json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }))
        .expect("tools/list is a request");
    let tools = listed["result"]["tools"].as_array().unwrap();
    let search = tools
        .iter()
        .find(|t| t["name"] == "tasqx_search_memory")
        .expect("search_memory is a read tool");
    // The schema enum renders from MEMORY_SCOPES — the agent must read the
    // same closed set the engine validates against.
    let scopes = search["inputSchema"]["properties"]["scope"]["enum"]
        .as_array()
        .expect("scope enum");
    let names: Vec<&str> = scopes.iter().map(|v| v.as_str().unwrap()).collect();
    assert_eq!(names, tasqx_core::engine::MEMORY_SCOPES);
}

// ---- operator-selected scope -------------------------------------------------

#[test]
fn scope_is_a_capability_choice_not_a_credential() {
    assert_eq!(Scope::Read.as_str(), "read");
    assert_eq!(Scope::Write.as_str(), "write");
    assert!(!Scope::Read.allows_write());
    assert!(Scope::Write.allows_write());
}

// ---- the annotation history is bounded on the way out ------------------------

/// A task whose history is long enough to have been the problem.
fn task_with_annotations(engine: &Engine, n: usize) {
    engine
        .task_add(&json!({ "title": "a task worth reading" }))
        .expect("add");
    for i in 0..n {
        engine
            .annotation_add(&json!({
                "ref": 1,
                "body": format!("### Step {i}\n\nWhat was decided, why, and what it cost — a body \
                    of roughly the size the annotations in this project actually reach when a \
                    task is worked over several days.\n"),
            }))
            .expect("annotate");
    }
}

/// `tasqx_get_task` must not hand back a payload no client can accept.
///
/// The reported failure: a real feature task with five days of annotations
/// returned ~58 KB and blew through an MCP client's tool-output limit, so the
/// task with the richest history was the one the tool could not return. The
/// core answers `task.get` whole on purpose — the JSON API has read that way
/// since v1 was frozen — so the bound belongs HERE, at the transport that has
/// the limit, alongside the two defaults `tools_call` already supplies
/// (`expected_rev` and `client`).
///
/// The budget is a row count, not a byte cap: bodies are unbounded text and no
/// page size can promise bytes. What this asserts is that a realistically sized
/// history of the length that caused the report now fits.
#[test]
fn get_task_bounds_a_long_history_when_the_caller_names_no_page_size() {
    let engine = engine();
    task_with_annotations(&engine, 200);
    let server = McpServer::new(&engine, Scope::Read);

    // `include_json: true`: the page this asserts on is read from the machine
    // block, and D151 made that block opt-in. The page size is still unnamed,
    // which is what this test is about.
    let out = call(
        &server,
        1,
        "tasqx_get_task",
        json!({ "ref": 1, "include_json": true }),
    );
    assert!(!is_error(&out));
    let json = tool_json(&out);
    assert_eq!(json["annotations_total"], json!(200));
    let returned = json["annotations"].as_array().expect("annotations").len();
    assert!(
        returned < 200,
        "an unbounded default is the defect: {returned} annotations came back"
    );
    assert!(
        json["annotations_next_offset"].as_u64().is_some(),
        "an elided history must name the offset that continues it, or the rest is unreachable"
    );

    let bytes: usize = out["result"]["content"]
        .as_array()
        .expect("content blocks")
        .iter()
        .map(|b| b["text"].as_str().unwrap_or("").len())
        .sum();
    assert!(
        bytes < 32_768,
        "the whole response is {bytes} bytes; the report's 58 KB is what this bound exists to \
         prevent"
    );
}

/// A caller that names its own page size keeps it, and can still ask for
/// everything — the same "explicit wins" rule `expected_rev` and `client` follow.
#[test]
fn an_explicit_annotations_limit_overrides_the_transport_default() {
    let engine = engine();
    task_with_annotations(&engine, 40);
    let server = McpServer::new(&engine, Scope::Read);

    let three = tool_json(&call(
        &server,
        1,
        "tasqx_get_task",
        json!({ "ref": 1, "annotations_limit": 3, "include_json": true }),
    ));
    assert_eq!(three["annotations"].as_array().unwrap().len(), 3);

    let all = tool_json(&call(
        &server,
        2,
        "tasqx_get_task",
        json!({ "ref": 1, "annotations_limit": 40, "include_json": true }),
    ));
    assert_eq!(all["annotations"].as_array().unwrap().len(), 40);
    assert!(all["annotations_next_offset"].is_null());
}

/// A short history is returned whole and says nothing about paging — the bound
/// must not turn every task into a paginated one.
#[test]
fn a_short_history_is_returned_whole_and_advertises_no_next_page() {
    let engine = engine();
    task_with_annotations(&engine, 2);
    let server = McpServer::new(&engine, Scope::Read);

    let json = tool_json(&call(
        &server,
        1,
        "tasqx_get_task",
        json!({ "ref": 1, "include_json": true }),
    ));
    assert_eq!(json["annotations"].as_array().unwrap().len(), 2);
    assert_eq!(json["annotations_total"], json!(2));
    assert!(json["annotations_next_offset"].is_null());
}

/// The shape the field report actually hit: FEW annotations, each enormous.
///
/// A row count cannot bound this and the first version of the fix did not. The
/// task that blew the client's limit carried eleven bodies, not two hundred, so
/// a page size of twenty returned every one of them and changed nothing —
/// measured on the live store at 29 KB of JSON, doubled by the D49 two-block
/// response. The bound has to be measured in the unit the limit is expressed
/// in.
#[test]
fn get_task_shrinks_its_page_until_the_response_fits_the_budget() {
    let engine = engine();
    engine
        .task_add(&json!({ "title": "eleven very long notes" }))
        .expect("add");
    // ~6 KB each: eleven of them is the reported payload, and no row count
    // short of one gets under a budget on its own.
    let body = "detail ".repeat(900);
    for i in 0..11 {
        engine
            .annotation_add(&json!({ "ref": 1, "body": format!("## Note {i}\n\n{body}\n") }))
            .expect("annotate");
    }
    let server = McpServer::new(&engine, Scope::Read);

    let out = call(&server, 1, "tasqx_get_task", json!({ "ref": 1 }));
    assert!(!is_error(&out));
    let bytes: usize = out["result"]["content"]
        .as_array()
        .expect("content blocks")
        .iter()
        .map(|b| b["text"].as_str().unwrap_or("").len())
        .sum();
    assert!(
        bytes < 24_576,
        "the response is {bytes} bytes: a page of twenty returns all eleven of these, so a row \
         count alone never bounded the case that was reported"
    );

    // Shrinking to fit spends the duplicate JSON block first, so the machine
    // block is gone by the time the page is cut — the counts are read from the
    // view, which is where the reader would find them too.
    let view = out["result"]["content"][0]["text"]
        .as_str()
        .expect("the view");
    assert!(
        view.contains("of 11"),
        "a response shrunk to fit must still say how much history it left out:\n{view}"
    );
    assert!(
        view.contains("annotations_offset"),
        "and how to reach it:\n{view}"
    );
    let returned = view.matches("## Note ").count();
    assert!(
        (1..11).contains(&returned),
        "expected a shrunk page, got {returned} of 11"
    );
}

/// The budget holds for an explicit page size too (D148, superseding D66's
/// exemption).
///
/// The field report: `tasqx_get_task {ref: 609, include_json: false,
/// annotations_limit: 5}` answered **244,633 bytes** against a 24,576-byte
/// budget, and the same call with NO limit answered 245,038 — naming a limit
/// removed the bound, and the client refused the tool result either way. An
/// exemption a caller can only discover by blowing their client's output limit
/// is not an escape hatch; `max_body_bytes` is, and it says what it costs.
#[test]
fn an_explicit_limit_over_budget_is_answered_view_only() {
    let engine = engine();
    engine.task_add(&json!({ "title": "big" })).expect("add");
    let body = "detail ".repeat(900);
    for i in 0..11 {
        engine
            .annotation_add(&json!({ "ref": 1, "body": format!("## Note {i}\n\n{body}\n") }))
            .expect("annotate");
    }
    let server = McpServer::new(&engine, Scope::Read);

    let out = call(
        &server,
        1,
        "tasqx_get_task",
        json!({ "ref": 1, "annotations_limit": 11 }),
    );
    assert!(!is_error(&out));
    let sent = serde_json::to_string(&out).expect("json").len();
    assert!(
        sent < 24_576,
        "an explicit limit used to exempt the whole response; this one is {sent} bytes"
    );

    let blocks = out["result"]["content"].as_array().expect("content");
    assert_eq!(
        blocks.len(),
        1,
        "the rendered view alone is the answer (D151), and the bound is what is on trial here"
    );
    let view = blocks[0]["text"].as_str().expect("the view");
    assert!(
        view.contains("of 11"),
        "a cut page still says how much of the history it holds:\n{view}"
    );
    assert!(
        view.contains("annotations_offset"),
        "and how to reach the rest:\n{view}"
    );
    let shown = view.matches("## Note ").count();
    assert!(
        (1..11).contains(&shown),
        "expected the page cut to what fits, got {shown} of 11"
    );
}

// ---- memory removal reaches the agent that wrote the memory ------------------

/// An agent that writes a wrong memory must be able to take it back.
///
/// The field report: a memory asserting three skills had been archived turned
/// out to be wrong for one of them twenty minutes later, and with no remove tool
/// the only available repair was to write a SECOND memory contradicting the
/// first. Both then sit in the store, `memory.search` returns both bm25-ranked
/// with no recency weighting and no supersession relation, and the next reader
/// gets a true document and a false one with no signal which is which. Writing
/// is not a correctness feature on its own; writing plus retracting is.
#[test]
fn remove_memory_retracts_a_doc_the_agent_wrote() {
    let engine = engine();
    let server = McpServer::new(&engine, Scope::Write);

    let added = tool_text(&call(
        &server,
        1,
        "tasqx_add_memory",
        json!({ "title": "wrong claim", "body": "three skills were archived" }),
    ));
    let id = added["id"].as_str().expect("the new doc's id").to_string();

    let found = tool_text(&call(
        &server,
        2,
        "tasqx_search_memory",
        json!({ "query": "three skills were archived" }),
    ));
    assert_eq!(found["count"], json!(1), "the doc must be findable first");

    let removed = call(&server, 3, "tasqx_remove_memory", json!({ "id": id }));
    assert!(!is_error(&removed));
    assert_eq!(tool_text(&removed)["removed"], json!(true));

    let gone = tool_text(&call(
        &server,
        4,
        "tasqx_search_memory",
        json!({ "query": "three skills were archived" }),
    ));
    assert_eq!(
        gone["count"],
        json!(0),
        "a retracted memory that search still returns is the failure this closes"
    );
}

/// Removing an id that is not there is `not_found`, not a silent success: an
/// agent told "removed" about a doc still in the store would stop trying.
#[test]
fn removing_an_unknown_memory_id_is_not_found() {
    let engine = engine();
    let server = McpServer::new(&engine, Scope::Write);
    let out = call(
        &server,
        1,
        "tasqx_remove_memory",
        json!({ "id": "019f6a1f-0000-0000-0000-000000000000" }),
    );
    assert!(is_error(&out));
}

/// The removal is a write, and a read-only server refuses it before the engine
/// is touched — the same fence `tasqx_add_memory` sits behind.
#[test]
fn remove_memory_is_write_scoped() {
    let engine = engine();
    let added = engine
        .memory_add(&json!({ "title": "kept", "body": "not going anywhere" }))
        .expect("doc");
    let server = McpServer::new(&engine, Scope::Read);

    let out = call(
        &server,
        1,
        "tasqx_remove_memory",
        json!({ "id": added["id"] }),
    );
    assert!(is_error(&out));
    let still_there = engine
        .memory_search(&json!({ "query": "not going anywhere" }))
        .expect("search");
    assert_eq!(still_there["count"], json!(1));
}

/// The one claim on this tool that a caller cannot discover by trying: the
/// removal is permanent.
///
/// `tasqx undo` (D54) covers task edits and deliberately not memory docs — the
/// event log records that a doc was removed and does not carry its body, so
/// there is nothing to put back. A human at the CLI re-states a note they wrote;
/// an agent handed a delete with no mention of that reads it as reversible,
/// because every other write it can reach through this server is.
#[test]
fn the_removal_tool_says_the_removal_cannot_be_undone() {
    let roster = tasqx_core::mcp::tool_roster();
    assert!(
        roster
            .iter()
            .any(|(n, write)| *n == "tasqx_remove" && *write),
        "the removal tool must ship as a write tool"
    );
    let listed = McpServer::new(&engine(), Scope::Write)
        .with_legacy_tools(true)
        .handle_message(&json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }))
        .expect("tools/list is a request");
    let tool = listed["result"]["tools"]
        .as_array()
        .expect("tools array")
        .iter()
        .find(|t| t["name"] == "tasqx_remove_memory")
        .expect("the removal tool is listed");
    let description = tool["description"].as_str().expect("a description");
    assert!(
        description.contains("permanent"),
        "the description must say the removal is permanent, got: {description}"
    );
    assert!(
        description.contains("undo"),
        "the description must name `undo` as the thing that does NOT cover it, got: {description}"
    );
    assert_eq!(
        tool["annotations"]["destructiveHint"],
        json!(true),
        "the host's confirmation gate is the safeguard here (DESIGN §7), so the hint that \
         triggers it may not be false"
    );
}

/// The reported failure, through the tool an agent actually calls.
///
/// Completing #207 with `model`, `tool` and `session_id` — all documented
/// optional — was refused, and the retry that succeeded dropped `model` and
/// `tool`, so the store recorded that completion with neither. An agent
/// generally cannot observe its own token spend: no harness hands the model a
/// running count. The old coupling therefore demanded a number the caller
/// cannot see in exchange for recording the two facts it can.
#[test]
fn complete_task_records_tool_and_model_without_token_counts() {
    let engine = engine();
    let server = McpServer::new(&engine, Scope::Write);
    engine
        .task_add(&json!({ "title": "attributed work" }))
        .expect("add");

    let out = call(
        &server,
        1,
        "tasqx_complete_task",
        json!({ "ref": 1, "tool": "claude-code", "model": "claude-opus-5",
                "session_id": "sess-1" }),
    );
    assert!(
        !is_error(&out),
        "a completion naming its tool and model must not be refused: {:?}",
        tool_text(&out)
    );
    let hint = tool_text(&out)["tokens_hint"]
        .as_str()
        .expect("a hint")
        .to_string();
    assert!(
        hint.contains("recorded") && hint.contains("tool") && hint.contains("model"),
        "the response must name what it recorded: {hint}"
    );

    let events = engine
        .event_list(&json!({ "limit": 50 }))
        .expect("event.list");
    let done = events["events"]
        .as_array()
        .expect("events")
        .iter()
        .find(|e| e["op"] == "done")
        .expect("a done event");
    assert_eq!(done["payload"]["tool"], json!("claude-code"));
    assert_eq!(done["payload"]["model"], json!("claude-opus-5"));
    assert_eq!(done["payload"]["session_id"], json!("sess-1"));
}

/// The budget spends the JSON block before it spends annotations.
///
/// D49 ships two blocks: the rendered view and the same result as pretty JSON.
/// On a task whose bulk is annotation prose that is the *same text twice*, so
/// half of every oversized response is a duplicate — and under the byte budget
/// the duplicate is paid for in annotations the reader never sees. The view is
/// what leads and what a model reads (D49's own reason for the order), so when
/// something has to go, the redundant block goes first and the history gets the
/// room.
///
/// Driven with `include_json: true`, because the spend ORDER is what this pins
/// and since D151 there is nothing to spend unless the caller asked for it.
#[test]
fn an_oversized_response_drops_the_duplicate_json_before_it_drops_history() {
    let engine = engine();
    engine
        .task_add(&json!({ "title": "eleven long notes" }))
        .expect("add");
    let body = "detail ".repeat(900);
    for i in 0..11 {
        engine
            .annotation_add(&json!({ "ref": 1, "body": format!("## Note {i}\n\n{body}\n") }))
            .expect("annotate");
    }
    let server = McpServer::new(&engine, Scope::Read);
    let out = call(
        &server,
        1,
        "tasqx_get_task",
        json!({ "ref": 1, "include_json": true }),
    );
    assert!(!is_error(&out));

    let blocks = out["result"]["content"].as_array().expect("content");
    assert_eq!(
        blocks.len(),
        1,
        "the duplicate JSON block must be the first thing sacrificed, not the last"
    );
    let view = blocks[0]["text"].as_str().expect("the view");
    assert!(
        view.len() < 24_576,
        "the surviving block still has to fit: {} bytes",
        view.len()
    );
    // Silent omission of a whole block is the failure shape this repo keeps
    // paying for: the reader has to be told what is not there and how to get it.
    assert!(
        view.contains("include_json") && view.contains("annotations_limit"),
        "an omitted JSON block must name the argument that asked for it and the one that \
         pages the history:\n{view}"
    );
    let shown = view.matches("## Note ").count();
    assert!(
        shown >= 3,
        "dropping the duplicate should buy annotations, got {shown} of 11"
    );
}

/// A caller that named its own page size keeps BOTH blocks whenever the answer
/// fits — the budget is a bound, not a policy of dropping the machine block.
///
/// This is what D148 leaves of D66's exemption: the frozen machine-readable
/// shape stays reachable for every task whose answer fits, and the answers that
/// do not fit are the ones a client was refusing anyway. Reachable by asking —
/// `include_json: true` since D151.
#[test]
fn an_explicit_limit_whose_answer_fits_keeps_both_blocks() {
    let engine = engine();
    engine
        .task_add(&json!({ "title": "eleven short notes" }))
        .expect("add");
    for i in 0..11 {
        engine
            .annotation_add(&json!({ "ref": 1, "body": format!("## Note {i}\n\nshort.\n") }))
            .expect("annotate");
    }
    let server = McpServer::new(&engine, Scope::Read);
    let out = call(
        &server,
        1,
        "tasqx_get_task",
        json!({ "ref": 1, "annotations_limit": 11, "include_json": true }),
    );
    let blocks = out["result"]["content"].as_array().expect("content");
    assert_eq!(
        blocks.len(),
        2,
        "a page that fits is answered exactly as asked, both blocks"
    );
    assert_eq!(tool_json(&out)["annotations"].as_array().unwrap().len(), 11);
}

/// The reported defect, end to end: ONE 240,000-byte annotation, read with an
/// explicit page size and with none, both under the budget (D148).
///
/// The page size was never the lever here. The bisection's floor is one whole
/// annotation, and this task's one annotation is ten times the budget on its
/// own, so every page from 20 down to 1 answered the same quarter of a
/// megabyte. `max_body_bytes` is the lever that was missing, and the transport
/// applies it by default.
#[test]
fn one_enormous_annotation_fits_the_budget_at_every_page_size() {
    let engine = engine();
    engine
        .task_add(&json!({ "title": "one enormous note" }))
        .expect("add");
    engine
        .annotation_add(&json!({ "ref": 1, "body": "z".repeat(240_000) }))
        .expect("annotate");
    let server = McpServer::new(&engine, Scope::Read);

    for (id, args) in [
        (
            1,
            json!({ "ref": 1, "include_json": false, "annotations_limit": 5 }),
        ),
        (2, json!({ "ref": 1 })),
    ] {
        let out = call(&server, id, "tasqx_get_task", args.clone());
        assert!(!is_error(&out), "{args}: {out}");
        let sent = serde_json::to_string(&out).expect("json").len();
        assert!(
            sent < 24_576,
            "{args} answered {sent} bytes; the field report measured 244,633 and 245,038"
        );
        let view = out["result"]["content"][0]["text"]
            .as_str()
            .expect("the view");
        assert!(
            view.contains("truncated: 240000 bytes"),
            "the cut has to be MARKED, with the original size on it:\n{view}"
        );
        assert!(
            view.contains("`max_body_bytes: 240000`"),
            "and name the exact call that reads the note whole:\n{view}"
        );
    }
}

/// The cut is visible in the machine block too, on the rows it happened to,
/// and only on those rows.
#[test]
fn the_json_block_marks_which_bodies_were_cut() {
    let engine = engine();
    engine.task_add(&json!({ "title": "mixed" })).expect("add");
    engine
        .annotation_add(&json!({ "ref": 1, "body": "small enough" }))
        .expect("annotate");
    engine
        .annotation_add(&json!({ "ref": 1, "body": "y".repeat(30_000) }))
        .expect("annotate");
    let server = McpServer::new(&engine, Scope::Read);

    let out = call(
        &server,
        1,
        "tasqx_get_task",
        json!({ "ref": 1, "max_body_bytes": 1_000, "include_json": true }),
    );
    let blocks = out["result"]["content"].as_array().expect("content");
    assert_eq!(blocks.len(), 2, "capped, this answer fits both blocks");
    let rows = tool_json(&out)["annotations"]
        .as_array()
        .expect("annotations")
        .clone();
    assert!(
        rows[0].get("body_truncated").is_none() && rows[0].get("body_bytes").is_none(),
        "the small note is untouched: {}",
        rows[0]
    );
    assert_eq!(rows[1]["body_truncated"], json!(true));
    assert_eq!(rows[1]["body_bytes"], json!(30_000));
    assert_eq!(rows[1]["body"].as_str().expect("body").len(), 1_000);
}

/// Raising the cap is the deliberate escape, and it is answered as asked.
///
/// The floor stays what D63 set it at — one whole annotation — so a caller who
/// raises `max_body_bytes` past the budget on purpose, with
/// `annotations_limit: 1` so it is one note and not a history, gets every byte
/// of that note. What changed is that this now takes an argument that says what
/// it is doing, rather than being what any page size at all did by accident.
#[test]
fn a_raised_cap_returns_the_whole_body_on_purpose() {
    let engine = engine();
    engine
        .task_add(&json!({ "title": "one enormous note" }))
        .expect("add");
    engine
        .annotation_add(&json!({ "ref": 1, "body": "z".repeat(240_000) }))
        .expect("annotate");
    let server = McpServer::new(&engine, Scope::Read);

    let out = call(
        &server,
        1,
        "tasqx_get_task",
        json!({
            "ref": 1, "include_json": false,
            "annotations_limit": 1, "max_body_bytes": 300_000
        }),
    );
    let blocks = out["result"]["content"].as_array().expect("content");
    assert_eq!(blocks.len(), 1, "`include_json: false` was asked for");
    let view = blocks[0]["text"].as_str().expect("the view");
    assert!(
        view.contains(&"z".repeat(240_000)),
        "the whole body, uncut: {} bytes of view",
        view.len()
    );
    assert!(
        !view.contains("truncated:"),
        "and nothing claiming it was cut"
    );
}

/// The cap reaches the engine through `tasqx_brief_task` as well — the brief's
/// task half is `task.get`'s own result (D136), so an uncapped one is the same
/// oversized answer with a neighbourhood stapled to it.
#[test]
fn the_brief_takes_the_body_cap_too() {
    let engine = engine();
    engine
        .task_add(&json!({ "title": "briefed" }))
        .expect("add");
    engine
        .annotation_add(&json!({ "ref": 1, "body": "y".repeat(30_000) }))
        .expect("annotate");
    let server = McpServer::new(&engine, Scope::Read);

    let out = call(
        &server,
        1,
        "tasqx_brief_task",
        json!({ "ref": 1, "max_body_bytes": 500 }),
    );
    assert!(!is_error(&out), "the brief must accept the cap: {out}");
    let sent = serde_json::to_string(&out).expect("json").len();
    assert!(sent < 24_576, "the brief is bounded too: {sent} bytes");

    // And the default cap applies with nothing named at all.
    let defaulted = call(&server, 2, "tasqx_brief_task", json!({ "ref": 1 }));
    assert!(!is_error(&defaulted));
    let view = defaulted["result"]["content"][0]["text"]
        .as_str()
        .expect("the view");
    assert!(
        view.contains("truncated: 30000 bytes"),
        "the transport's own default cap has to reach the brief:\n{}",
        &view[..view.len().min(600)]
    );
}

/// An ordinary task asked for both blocks gets both, no note, nothing to
/// notice: the budget is a bound on oversized answers, not a policy.
#[test]
fn a_response_within_budget_carries_both_blocks_when_asked_for() {
    let engine = engine();
    engine.task_add(&json!({ "title": "small" })).expect("add");
    engine
        .annotation_add(&json!({ "ref": 1, "body": "a short note" }))
        .expect("annotate");
    let server = McpServer::new(&engine, Scope::Read);
    let out = call(
        &server,
        1,
        "tasqx_get_task",
        json!({ "ref": 1, "include_json": true }),
    );
    let blocks = out["result"]["content"].as_array().expect("content");
    assert_eq!(blocks.len(), 2);
    assert!(!blocks[0]["text"].as_str().unwrap().contains("omitted"));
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

/// All four are writes, and a read-only server refuses them before the engine
/// is touched.
#[test]
fn the_corrective_tools_are_write_scoped() {
    let engine = engine();
    engine.task_add(&json!({ "title": "t" })).expect("add");
    let server = McpServer::new(&engine, Scope::Read);
    for (tool, args) in [
        ("tasqx_untag_task", json!({ "ref": 1, "tags": ["x"] })),
        (
            "tasqx_remove_dependency",
            json!({ "ref": 1, "depends_on": 1 }),
        ),
        ("tasqx_reopen_task", json!({ "ref": 1 })),
        ("tasqx_cancel_task", json!({ "ref": 1 })),
    ] {
        assert!(
            is_error(&call(&server, 1, tool, args)),
            "`{tool}` must not be reachable from a read-only server"
        );
    }
}

// ---- D68: the behaviour hints ------------------------------------------------

/// Every tool the running server advertises, name -> annotations.
fn listed_annotations() -> Vec<(String, Value)> {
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

/// D70: an unbounded `tasqx_list_tasks` is bounded by the transport, and the
/// answer says what it withheld.
///
/// Measured on a real store of 223 tasks, `tasqx_list_tasks {}` — the first
/// call an agent makes, and the one this tool's own schema invites with "no
/// filter means no filtering" — returned 180,412 bytes in one block, past most
/// clients' tool-output limit, with no elision and nothing saying anything had
/// been large.
#[test]
fn an_unbounded_task_list_is_bounded_by_the_transport() {
    let engine = engine();
    // Bodies large enough that the whole store cannot fit the budget, in a
    // field every row carries.
    let long = "x".repeat(400);
    for i in 0..400 {
        engine
            .task_add(&json!({ "title": format!("{long} #{i}") }))
            .expect("add");
    }
    let server = McpServer::new(&engine, Scope::Write);
    let result = call(&server, 1, "tasqx_list_tasks", json!({}));
    let bytes = serde_json::to_string(&result).expect("serialize").len();
    assert!(
        bytes <= 32_768,
        "an unbounded list must not blow a client's limit: {bytes} bytes"
    );

    let body = tool_json(&result);
    assert_eq!(body["total"], json!(400), "the answer names what matched");
    let count = body["count"].as_u64().expect("count");
    assert!(count < 400, "the page is smaller than the store: {count}");
    assert_eq!(
        body["next_offset"],
        json!(count),
        "and it names the offset that reaches the rest"
    );
}

/// A caller that names its own `limit` is answered within the byte budget
/// all the same (D292, narrowing D110): the limit is a ceiling, and
/// `next_offset` names the first row it did not send, so a big page is still
/// reachable, in pages.
#[test]
fn a_named_limit_on_task_list_is_a_ceiling_inside_the_budget() {
    let engine = engine();
    let long = "y".repeat(400);
    for i in 0..300 {
        engine
            .task_add(&json!({ "title": format!("{long} #{i}") }))
            .expect("add");
    }
    let server = McpServer::new(&engine, Scope::Write);
    let body = tool_json(&call(
        &server,
        1,
        "tasqx_list_tasks",
        json!({ "limit": 300 }),
    ));
    let count = body["count"].as_u64().expect("count");
    assert!(count < 300, "an over-budget page is cut, got {count}");
    assert_eq!(
        body["next_offset"],
        json!(count),
        "and says where the rest starts"
    );
    assert_eq!(body["total"], json!(300));
}

/// A small store never notices the transport page exists.
#[test]
fn a_small_store_is_answered_whole_with_the_walk_already_closed() {
    let engine = engine();
    for i in 0..3 {
        engine
            .task_add(&json!({ "title": format!("t{i}") }))
            .expect("add");
    }
    let server = McpServer::new(&engine, Scope::Write);
    let body = tool_json(&call(&server, 1, "tasqx_list_tasks", json!({})));
    assert_eq!(body["count"], json!(3));
    assert_eq!(body["total"], json!(3));
    assert_eq!(body["next_offset"], Value::Null);
}

/// The re-cut page is the page the engine would have returned.
///
/// `fit_list_to_budget` shortens the array it already holds instead of asking
/// the engine again, on the claim that `limit` is a prefix of a fully
/// determined order. That claim is the whole basis for not re-dispatching —
/// and it is only true because `compare_by` ends on an unconditional
/// `short_id`, so this test is what stops the tiebreak being removed as
/// "cosmetic" later.
#[test]
fn the_transport_recut_page_equals_a_real_limited_call() {
    let engine = engine();
    let long = "z".repeat(400);
    for i in 0..400 {
        engine
            .task_add(&json!({ "title": format!("{long} #{i}") }))
            .expect("add");
    }
    let server = McpServer::new(&engine, Scope::Write);
    let recut = tool_json(&call(&server, 1, "tasqx_list_tasks", json!({})));
    let k = recut["count"].as_u64().expect("count");

    let asked = tool_json(&call(&server, 2, "tasqx_list_tasks", json!({ "limit": k })));
    assert_eq!(
        recut, asked,
        "the shortened answer must be the answer, not an approximation of it"
    );
}

// ---- D152: the row the caller did not project -------------------------------

/// The nine fields a default `tasqx_list_tasks` row carries (D152).
///
/// A deliberate second copy of `mcp::LIST_DEFAULT_FIELDS`, which is private to
/// the crate: narrowing the default row changes what every agent reads, so it
/// should cost a line here rather than pass unnoticed.
const DEFAULT_ROW_FIELDS: [&str; 9] = [
    "short_id", "title", "status", "priority", "urgency", "blocked", "due", "project", "tags",
];

/// The key set of one row, sorted.
fn row_keys(row: &Value) -> Vec<String> {
    let mut keys: Vec<String> = row
        .as_object()
        .expect("a row is an object")
        .keys()
        .cloned()
        .collect();
    keys.sort();
    keys
}

/// D152: a caller that names no `fields` gets the nine an agent picking work
/// reads, with the unset ones left out entirely.
///
/// Measured over 36 hours of transcripts, `fields` was never passed once, and
/// a `@working` page was 41 rows of 637 bytes carrying 22 keys each — most of
/// them null. `scheduled`, `wait`, `remind`, `recurrence`, `completed` and
/// `budget_tokens` were spelled on every row to say nothing about any of them.
#[test]
fn a_default_task_list_row_is_the_nine_fields_an_agent_reads() {
    let engine = engine();
    // D23: an explicit project must name a live project row.
    engine
        .project_create(&json!({ "name": "p" }))
        .expect("init p");
    engine
        .task_add(&json!({
            "title": "t",
            "project": "p",
            "priority": "H",
            "tags": ["api"],
        }))
        .expect("add");
    let server = McpServer::new(&engine, Scope::Write);
    let body = tool_json(&call(&server, 1, "tasqx_list_tasks", json!({})));
    let row = &body["tasks"][0];

    let mut expected: Vec<String> = DEFAULT_ROW_FIELDS
        .iter()
        .filter(|f| **f != "due")
        .map(|f| (*f).to_string())
        .collect();
    expected.sort();
    assert_eq!(
        row_keys(row),
        expected,
        "a default row is the nine minus the ones that are null: {row}"
    );
    let bytes = serde_json::to_string(row).expect("serialize").len();
    assert!(
        bytes < 150,
        "the default row is what every unprojected call pays for: {bytes} bytes for {row}"
    );
}

/// The same rule at its extreme: a task with nothing but a title spells
/// nothing but what it has.
#[test]
fn a_default_row_omits_every_null_key() {
    let engine = engine();
    engine.task_add(&json!({ "title": "bare" })).expect("add");
    let server = McpServer::new(&engine, Scope::Write);
    let body = tool_json(&call(&server, 1, "tasqx_list_tasks", json!({})));
    let row = &body["tasks"][0];
    for absent in ["priority", "due", "project"] {
        assert!(
            row.get(absent).is_none(),
            "an unset `{absent}` must not be spelled at all: {row}"
        );
    }
    assert_eq!(row["title"], json!("bare"), "what it does have is there");
    assert_eq!(row["tags"], json!([]), "an empty list is not a null");
}

/// An explicit `fields` reaches any column, default or not — and reaches it
/// exactly, with nothing added back.
#[test]
fn an_explicit_fields_list_reaches_a_non_default_column() {
    let engine = engine();
    engine.task_add(&json!({ "title": "t" })).expect("add");
    let server = McpServer::new(&engine, Scope::Write);
    let body = tool_json(&call(
        &server,
        1,
        "tasqx_list_tasks",
        json!({ "fields": ["short_id", "modified", "_rev"] }),
    ));
    assert_eq!(
        row_keys(&body["tasks"][0]),
        vec![
            "_rev".to_string(),
            "modified".to_string(),
            "short_id".to_string()
        ],
        "the projection the caller asked for is the projection it gets"
    );
}

/// `fields: []` is how a caller asks THIS transport for the whole row.
///
/// The engine reads an empty projection as no restriction at all (#76.1), and
/// D152 forwards an explicit `fields` of any kind untouched — so what an MCP
/// client sees here is `task_list`'s own answer, nulls included. Without that,
/// narrowing the default row would have made the full row unreachable over
/// MCP, because omitting `fields` no longer means "everything".
#[test]
fn empty_fields_over_mcp_is_the_engines_own_full_row() {
    let engine = engine();
    engine
        .project_create(&json!({ "name": "p" }))
        .expect("init p");
    for i in 0..3 {
        engine
            .task_add(&json!({ "title": format!("t{i}"), "project": "p" }))
            .expect("add");
    }
    let server = McpServer::new(&engine, Scope::Write);
    let over_mcp = tool_json(&call(
        &server,
        1,
        "tasqx_list_tasks",
        json!({ "fields": [], "limit": 3 }),
    ));
    let direct = engine
        .task_list(&json!({ "fields": [], "limit": 3 }))
        .expect("task_list");
    assert_eq!(
        over_mcp, direct,
        "an explicit projection is forwarded, not rewritten"
    );
    assert!(
        over_mcp["tasks"][0].get("due").is_some_and(Value::is_null),
        "and its nulls survive: {}",
        over_mcp["tasks"][0]
    );
}

/// A `null` `fields` counts as absent, not as a projection — the D32 reading
/// this transport already applies to `view`, `client` and `max_body_bytes`,
/// for the client that serializes unset optionals as null.
#[test]
fn a_null_fields_gets_the_default_row() {
    let engine = engine();
    engine.task_add(&json!({ "title": "t" })).expect("add");
    let server = McpServer::new(&engine, Scope::Write);
    let body = tool_json(&call(
        &server,
        1,
        "tasqx_list_tasks",
        json!({ "fields": Value::Null }),
    ));
    assert!(
        body["tasks"][0].get("created").is_none(),
        "a null projection must not be answered with the whole row: {}",
        body["tasks"][0]
    );
    assert_eq!(body["tasks"][0]["title"], json!("t"));
}

/// A whole `arguments: null` once skipped the whole `task.list` seam: the
/// engine answered it (null is no params to it), but with the full row and no
/// page, past every default this transport supplies (PR #38 review). It was
/// then read as `{}`. Since D309 the CallToolRequest schema decides instead: an
/// explicit `null` is neither an object nor an omission, so it is `-32602` and
/// never reaches the engine. Omitting `arguments` is the "no arguments" call,
/// and it gets the same default row and transport page as `{}`.
#[test]
fn null_arguments_are_refused_and_omitted_ones_get_the_default_row_and_page() {
    let engine = engine();
    engine.task_add(&json!({ "title": "t" })).expect("add");
    let server = McpServer::new(&engine, Scope::Write);
    let null = call(&server, 1, "tasqx_list_tasks", Value::Null);
    assert_eq!(null["error"]["code"], -32602, "{null}");

    let omitted = server
        .handle_message(&json!({
            "jsonrpc": "2.0", "id": 2, "method": "tools/call",
            "params": { "name": "tasqx_list_tasks" }
        }))
        .expect("a request");
    let body = tool_json(&omitted);
    assert!(
        body["tasks"][0].get("created").is_none(),
        "omitted arguments must not be answered with the whole row: {}",
        body["tasks"][0]
    );
    assert_eq!(body["tasks"][0]["short_id"], json!(1));
    let with_empty = tool_json(&call(&server, 3, "tasqx_list_tasks", json!({})));
    assert_eq!(body, with_empty, "omitted and {{}} must be the same call");
}

// ---- D72: the bytes the caller already holds --------------------------------

/// `include_json: false` returns the rendered view alone — spelled out, and as
/// the default D151 made it.
///
/// D49 ships the result twice — once formatted, once as escaped JSON. Measured
/// on a live task with ONE annotation, the JSON block was 54% of a 6,375-byte
/// response and 66% of a 1,351-byte one read with `annotations_limit: 0`, so
/// since D151 it is sent only when asked for. Not "at any size" any more: the
/// view-only answer goes through the same budget as the two-block one, which
/// `a_view_only_answer_is_still_bounded` pins.
#[test]
fn include_json_false_returns_the_view_alone() {
    let engine = engine();
    engine
        .task_add(&json!({ "title": "parse the statements" }))
        .expect("add");
    engine
        .annotation_add(&json!({ "ref": 1, "body": "a".repeat(600) }))
        .expect("annotate");
    let server = McpServer::new(&engine, Scope::Write);

    let both = call(
        &server,
        1,
        "tasqx_get_task",
        json!({ "ref": 1, "include_json": true }),
    );
    let blocks = both["result"]["content"].as_array().expect("blocks");
    assert_eq!(blocks.len(), 2, "a caller that asks for both gets both");

    let view_only = call(
        &server,
        2,
        "tasqx_get_task",
        json!({ "ref": 1, "include_json": false }),
    );
    let one = view_only["result"]["content"].as_array().expect("blocks");
    assert_eq!(one.len(), 1, "the view, and nothing restating it");
    assert!(
        !is_error(&view_only),
        "`include_json` must never reach the params gate: {view_only}"
    );

    let big = serde_json::to_string(&both).expect("json").len();
    let small = serde_json::to_string(&view_only).expect("json").len();
    assert!(
        small * 2 <= big,
        "dropping the duplicate has to actually drop it: {small} vs {big}"
    );

    // And it is the bare view: the over-budget notice explains an omission the
    // caller did not choose, so appending it here would be a false sentence
    // charged at ~300 bytes — most of what declining the block was to save.
    let text = one[0]["text"].as_str().expect("text");
    assert!(
        !text.contains("response budget"),
        "a chosen omission is not an over-budget omission: {}",
        &text[text.len().saturating_sub(300)..]
    );
}

// ---- D151: the view alone is what a caller who says nothing gets ------------

/// A `tasqx_get_task` call that names no `include_json` gets ONE block, and it
/// is the rendered view — the JSON is there for the asking and not before.
///
/// Measured over 36 hours of transcripts, `tasqx_get_task` and
/// `tasqx_brief_task` returned 150 KB of the 373 KB tasqx sent back, every
/// call made by a model, which reads the view. D72's opt-out was passed in
/// none of the 42 calls, so D151 moved the default to where the observed
/// caller already was.
#[test]
fn the_default_answer_is_the_view_alone() {
    let engine = engine();
    engine
        .task_add(&json!({ "title": "read me" }))
        .expect("add");
    engine
        .annotation_add(&json!({ "ref": 1, "body": "one short note" }))
        .expect("annotate");
    let server = McpServer::new(&engine, Scope::Read);

    let out = call(&server, 1, "tasqx_get_task", json!({ "ref": 1 }));
    assert!(!is_error(&out));
    let blocks = out["result"]["content"].as_array().expect("blocks");
    assert_eq!(
        blocks.len(),
        1,
        "the default answer is one block: {blocks:?}"
    );
    let view = blocks[0]["text"].as_str().expect("the view");
    assert!(view.starts_with("## #"), "and it is the view:\n{view}");
    // Nothing was dropped that the caller asked for, so nothing is explained.
    assert!(
        !view.contains("Machine-readable JSON omitted"),
        "a chosen answer is not an omission:\n{view}"
    );

    let asked = call(
        &server,
        2,
        "tasqx_get_task",
        json!({ "ref": 1, "include_json": true }),
    );
    let blocks = asked["result"]["content"].as_array().expect("blocks");
    assert_eq!(blocks.len(), 2, "asked for, the machine block is sent");
    assert_eq!(
        tool_json(&asked)["short_id"],
        json!(1),
        "and it is the same result, parseable"
    );
}

/// The same rule one tool over: a brief answers the view alone, and its JSON
/// half — the larger of the two, since it restates the neighbourhood and every
/// memory snippet — is opt-in.
#[test]
fn the_default_brief_is_the_view_alone() {
    let engine = engine();
    engine
        .task_add(&json!({ "title": "brief me" }))
        .expect("add");
    engine
        .annotation_add(&json!({ "ref": 1, "body": "one short note" }))
        .expect("annotate");
    let server = McpServer::new(&engine, Scope::Read);

    let out = call(&server, 1, "tasqx_brief_task", json!({ "ref": 1 }));
    assert!(!is_error(&out));
    let blocks = out["result"]["content"].as_array().expect("blocks");
    assert_eq!(
        blocks.len(),
        1,
        "the default brief is one block: {blocks:?}"
    );
    let view = blocks[0]["text"].as_str().expect("the view");
    assert!(view.starts_with("## #"), "and it is the view:\n{view}");
    assert!(
        !view.contains("Machine-readable JSON omitted"),
        "nothing asked for was dropped:\n{view}"
    );

    let asked = call(
        &server,
        2,
        "tasqx_brief_task",
        json!({ "ref": 1, "include_json": true }),
    );
    assert_eq!(
        asked["result"]["content"].as_array().expect("blocks").len(),
        2,
        "asked for, the machine block is sent"
    );
    assert_eq!(tool_json(&asked)["task"]["short_id"], json!(1));
}

/// The view-only answer is BOUNDED, which is the half of D72 that D151 had to
/// take back.
///
/// `include_json: false` used to return before the budget ran — "the view, at
/// any size" — bounded only by D148's per-body cap. As an opt-in that was
/// survivable; as the default it would hand a client a twenty-annotation page
/// of 16 KB bodies, which is 320 KB and the exact failure D148 exists to
/// remove. So the bisection runs over the view alone, and the view's own
/// heading is what says which page it holds.
#[test]
fn a_view_only_answer_is_still_bounded() {
    let engine = engine();
    engine
        .task_add(&json!({ "title": "eleven very long notes" }))
        .expect("add");
    // ~6 KB each, each one well under the body cap: nothing here is truncated,
    // so the only lever is the page.
    let body = "detail ".repeat(900);
    for i in 0..11 {
        engine
            .annotation_add(&json!({ "ref": 1, "body": format!("## Note {i}\n\n{body}\n") }))
            .expect("annotate");
    }
    let server = McpServer::new(&engine, Scope::Read);

    let out = call(&server, 1, "tasqx_get_task", json!({ "ref": 1 }));
    assert!(!is_error(&out));
    let blocks = out["result"]["content"].as_array().expect("blocks");
    assert_eq!(blocks.len(), 1, "one block, as the default promises");
    let sent = serde_json::to_string(&out).expect("json").len();
    assert!(
        sent < 24_576,
        "the view-only answer is {sent} bytes: the default may not be the unbounded path"
    );
    let view = blocks[0]["text"].as_str().expect("the view");
    assert!(
        view.contains("of 11") && view.contains("annotations_offset"),
        "the view's own heading is the whole notice: what it holds, and how to read the \
         rest:\n{view}"
    );
    assert!(
        !view.contains("Machine-readable JSON omitted"),
        "and it explains no omission, because the caller chose this answer:\n{view}"
    );

    // Saying it out loud is the same answer as saying nothing.
    let spelled = call(
        &server,
        2,
        "tasqx_get_task",
        json!({ "ref": 1, "include_json": false }),
    );
    assert_eq!(
        out["result"]["content"], spelled["result"]["content"],
        "`include_json: false` is the default spelled out, not a second behaviour"
    );
}

/// The brief's view-only answer is bounded the same way, over its own lever:
/// the memory page (D136/D66), never the task half or the neighbourhood.
///
/// The fixture makes MEMORY the overflow on purpose — ten long-titled rulings
/// the derived query finds — because the brief's bisection has no other lever,
/// and before D151 a default call returned every byte of them without asking
/// the budget anything.
#[test]
fn a_view_only_brief_is_still_bounded() {
    let engine = engine();
    // Each ruling's own title is what the section spends its bytes on: the
    // snippet beside it is a dozen tokens, so a page of ten is the overflow.
    let padding = "retention ".repeat(300);
    for i in 0..12 {
        engine
            .memory_add(&json!({
                "title": format!("kafka retention ruling {i} — {padding}"),
                "body": "kafka retention is seven days, and the compaction runs nightly"
            }))
            .expect("doc");
    }
    engine
        .task_add(&json!({ "title": "kafka retention" }))
        .expect("add");
    let server = McpServer::new(&engine, Scope::Read);

    let out = call(&server, 1, "tasqx_brief_task", json!({ "ref": 1 }));
    assert!(!is_error(&out), "{out}");
    let blocks = out["result"]["content"].as_array().expect("blocks");
    assert_eq!(blocks.len(), 1, "one block, as the default promises");
    let view = blocks[0]["text"].as_str().expect("the view");
    assert!(
        view.len() <= 24_576,
        "the view-only brief is {} bytes: the memory page is the lever and it was not pulled",
        view.len()
    );
    let shown = view.matches("kafka retention ruling").count();
    assert!(
        (1..10).contains(&shown),
        "expected the memory page cut to what fits, got {shown} rulings"
    );
    assert!(
        !view.contains("Machine-readable JSON omitted"),
        "and no notice: nothing the caller asked for was dropped:\n{}",
        &view[..view.len().min(400)]
    );
}

/// D220: a brief whose TASK half is the overflow — twenty 2 KB notes and no
/// memory to spend — used to leave the bisection with no lever and send the
/// whole 40 KB anyway. The annotation page is the second lever: the answer
/// fits, and the view names the `annotations_offset` that reads the rest.
fn long_history(engine: &Engine) {
    engine
        .task_add(&json!({ "title": "a long history" }))
        .expect("add");
    for i in 0..20 {
        engine
            .annotation_add(
                &json!({ "ref": 1, "body": format!("note {i:02} {}", "x".repeat(2_040)) }),
            )
            .expect("annotate");
    }
}

#[test]
fn a_long_history_brief_is_cut_to_the_annotation_page_that_fits() {
    let engine = engine();
    long_history(&engine);
    let server = McpServer::new(&engine, Scope::Read);

    // Unnamed, and with a caller-named memory page: naming `memory_limit` is
    // not an exemption from the history's budget.
    for (id, args) in [
        (1, json!({ "ref": 1 })),
        (2, json!({ "ref": 1, "memory_limit": 5 })),
    ] {
        let out = call(&server, id, "tasqx_brief_task", args);
        assert!(!is_error(&out), "{out}");
        let view = out["result"]["content"][0]["text"]
            .as_str()
            .expect("the view");
        assert!(
            view.len() <= 24_576,
            "the brief is {} bytes: the annotation page is the lever",
            view.len()
        );
        let shown = view.matches("note ").count();
        assert!((1..20).contains(&shown), "cut to what fits, got {shown}");
        assert!(view.contains("note 19 "), "the page is the newest notes");
        assert!(
            view.contains(&format!("`annotations_offset: {shown}`")),
            "the view names the call that reads the rest:\n{}",
            &view[..view.len().min(600)]
        );
    }

    // And that call works: the brief takes the offset `tasqx_get_task` does.
    let older = call(
        &server,
        3,
        "tasqx_brief_task",
        json!({ "ref": 1, "annotations_offset": 15, "annotations_limit": 5 }),
    );
    assert!(!is_error(&older), "{older}");
    let view = older["result"]["content"][0]["text"]
        .as_str()
        .expect("view");
    assert!(view.contains("note 00 ") && view.contains("note 04 "));
    assert!(!view.contains("note 05 "), "only the page asked for");
}

/// The notice for a dropped JSON block names the BRIEF's levers, not
/// `task.get`'s alone, and is counted inside the budget.
#[test]
fn a_brief_that_drops_its_json_block_says_which_levers_it_has() {
    let engine = engine();
    long_history(&engine);
    let server = McpServer::new(&engine, Scope::Read);

    let out = call(
        &server,
        1,
        "tasqx_brief_task",
        json!({ "ref": 1, "include_json": true }),
    );
    let blocks = out["result"]["content"].as_array().expect("blocks");
    assert_eq!(blocks.len(), 1, "the JSON went first");
    let text = blocks[0]["text"].as_str().expect("text");
    assert!(text.len() <= 24_576, "{} bytes", text.len());
    assert!(
        text.contains("Machine-readable JSON omitted") && text.contains("`memory_limit`"),
        "the brief's own notice:\n{}",
        &text[text.len().saturating_sub(900)..]
    );
}

/// The argument is consumed by the transport, never forwarded.
///
/// `check_params` refuses any key the method does not accept, so a forwarded
/// `include_json` would be an instant `bad_request` — which is the failure
/// mode this test pins, alongside the one where a caller who names it also
/// names a page size.
#[test]
fn include_json_is_stripped_before_the_params_gate_on_every_path() {
    let engine = engine();
    engine.task_add(&json!({ "title": "t" })).expect("add");
    for i in 0..3 {
        engine
            .annotation_add(&json!({ "ref": 1, "body": format!("note {i}") }))
            .expect("annotate");
    }
    let server = McpServer::new(&engine, Scope::Write);
    for (id, args) in [
        (1, json!({ "ref": 1, "include_json": false })),
        (2, json!({ "ref": 1, "include_json": true })),
        (
            3,
            json!({ "ref": 1, "include_json": false, "annotations_limit": 2 }),
        ),
        (
            4,
            json!({ "ref": 1, "include_json": false, "annotations_offset": 1 }),
        ),
    ] {
        let result = call(&server, id, "tasqx_get_task", args.clone());
        assert!(
            !is_error(&result),
            "`{args}` was refused: {}",
            result["result"]["content"][0]["text"]
        );
        let want = if args["include_json"] == json!(true) {
            2
        } else {
            1
        };
        assert_eq!(
            result["result"]["content"]
                .as_array()
                .expect("blocks")
                .len(),
            want,
            "block count for {args}"
        );
    }
}

/// The omission notice may not say a thing the server no longer does.
///
/// It used to read: naming `annotations_limit` "returns both blocks
/// **unbounded** — that is an opt-out of the budget, not a page within it".
/// D148 removed that exemption, so the sentence became an instruction to make
/// a call that no longer exists, printed on the response that had just been
/// cut to fit. What the notice owes the reader now is what IS true: they asked
/// for both blocks, the two together were too big, the view carries the same
/// annotations and its own heading says how much of the history it holds, and
/// an oversized body is cut with a marker naming `max_body_bytes`. Since D151
/// the notice is only ever produced on that path — the view alone is the
/// default and explains nothing, because nothing asked for was dropped — so
/// this call names `include_json: true`.
#[test]
fn the_json_omission_notice_states_the_rule_the_server_now_follows() {
    let engine = engine();
    engine.task_add(&json!({ "title": "long" })).expect("add");
    for i in 0..12 {
        engine
            .annotation_add(&json!({ "ref": 1, "body": format!("{} #{i}", "z".repeat(3000)) }))
            .expect("annotate");
    }
    let server = McpServer::new(&engine, Scope::Write);
    let result = call(
        &server,
        1,
        "tasqx_get_task",
        json!({ "ref": 1, "include_json": true }),
    );
    let blocks = result["result"]["content"].as_array().expect("blocks");
    assert_eq!(blocks.len(), 1, "the premise: this response is over budget");
    let text = blocks[0]["text"].as_str().expect("text");
    let tail = &text[text.len().saturating_sub(600)..];
    assert!(
        !text.contains("unbounded"),
        "no answer is unbounded any more: {tail}"
    );
    assert!(
        text.contains("include_json"),
        "the notice still names the way to spend the budget on history: {tail}"
    );
    assert!(
        text.contains("max_body_bytes"),
        "and the argument that governs one oversized body: {tail}"
    );

    // And the claim it no longer makes is false: naming the whole history is
    // answered inside the same budget, not outside it.
    let named = call(
        &server,
        2,
        "tasqx_get_task",
        json!({ "ref": 1, "annotations_limit": 12 }),
    );
    let big = serde_json::to_string(&named).expect("json").len();
    assert!(
        big < 24_576,
        "an explicit limit is bounded like every other answer: {big} bytes"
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

// ---- CLI inline sugar in an MCP title is flagged, not parsed (#621) ---------

/// `tasqx_add_task title="fix crash +bug due:friday"` stored the title verbatim
/// — correctly, the MCP door parses no sugar — but said nothing, so an agent
/// carrying a CLI habit got a task with no tag and no due date, silently. The
/// response now names the tokens; the stored title is unchanged.
#[test]
fn an_mcp_title_carrying_cli_sugar_is_stored_verbatim_with_a_warning() {
    let engine = engine();
    let server = McpServer::new(&engine, Scope::Write);
    let resp = call(
        &server,
        1,
        "tasqx_add_task",
        json!({ "title": "fix crash +bug due:friday" }),
    );
    assert!(!is_error(&resp), "{resp}");
    let out = tool_json(&resp);
    assert_eq!(out["title"], "fix crash +bug due:friday", "stored verbatim");
    assert_eq!(out["tags"], json!([]));
    assert_eq!(out["due"], Value::Null);
    assert_eq!(out["warnings"].as_array().map(Vec::len), Some(1), "{out}");
    let w = out["warnings"][0].as_str().unwrap();
    assert!(w.contains("+bug") && w.contains("due:friday"), "{w}");

    let resp = call(
        &server,
        2,
        "tasqx_modify_task",
        json!({ "ref": 1, "set": { "title": "fix it !H est:2h project:tasqx" } }),
    );
    let out = tool_json(&resp);
    let w = out["warnings"][0].as_str().expect("modify warns too");
    assert!(
        w.contains("!H") && w.contains("est:2h") && w.contains("project:tasqx"),
        "{w}"
    );

    // Nothing sugar-shaped, no key at all — and prose that only LOOKS like a
    // key (a Rust path, a bare `+`) is not sugar to the CLI either.
    for title in ["plain words", "fix recur::advance_once", "Display + Error"] {
        let resp = call(&server, 3, "tasqx_add_task", json!({ "title": title }));
        let out = tool_json(&resp);
        assert!(out.get("warnings").is_none(), "{title}: {out}");
    }
}

// ---- the read-only refusal names the fix (audit #225.11) ---------------------

#[test]
fn the_read_only_refusal_names_the_flag_that_fixes_it() {
    let engine = engine();
    let server = McpServer::new(&engine, Scope::Read);
    let resp = call(&server, 1, "tasqx_add_task", json!({ "title": "nope" }));
    assert!(is_error(&resp));
    let text = resp["result"]["content"][0]["text"].as_str().unwrap();
    assert!(
        text.contains("tasqx mcp serve --scope write"),
        "the refusal should name the exact fix, since a retry or a workaround \
         cannot succeed on this surface: {text}"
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

// ---- annotation.add's echo is opt-out, not gone (audit #172; challenges D72) -

/// The default is unchanged: a caller that says nothing still gets the body
/// echoed back, verbatim-storage proof intact (D72/D75).
#[test]
fn annotate_still_echoes_the_body_by_default() {
    let engine = engine();
    engine.task_add(&json!({ "title": "t" })).expect("add");
    let server = McpServer::new(&engine, Scope::Write);
    let resp = call(
        &server,
        1,
        "tasqx_annotate_task",
        json!({ "ref": 1, "body": "hello world" }),
    );
    assert!(!is_error(&resp));
    let json = tool_text(&resp);
    assert_eq!(json["annotation"]["body"], "hello world");
    assert!(json["annotation"].get("body_bytes").is_none());
}

/// `include_body: false` drops the echoed body and reports its length
/// instead, so a long note does not cost its own bytes twice with no way to
/// decline. The stored annotation is untouched — a follow-up read gets the
/// body back whole.
#[test]
fn annotate_include_body_false_reports_a_length_instead_of_the_bytes() {
    let engine = engine();
    engine.task_add(&json!({ "title": "t" })).expect("add");
    let server = McpServer::new(&engine, Scope::Write);
    let long_body = "y".repeat(5000);
    let resp = call(
        &server,
        1,
        "tasqx_annotate_task",
        json!({ "ref": 1, "body": long_body.clone(), "include_body": false }),
    );
    assert!(!is_error(&resp));
    let json = tool_text(&resp);
    assert!(
        json["annotation"].get("body").is_none(),
        "body must not be echoed when declined: {json}"
    );
    assert_eq!(json["annotation"]["body_bytes"], long_body.len());

    // The response is genuinely smaller — this is the point.
    let with_body = call(
        &server,
        2,
        "tasqx_annotate_task",
        json!({ "ref": 1, "body": long_body.clone() }),
    );
    let small = serde_json::to_string(&resp).expect("json").len();
    let big = serde_json::to_string(&with_body).expect("json").len();
    assert!(
        small < big,
        "declining the echo must actually shrink the response: {small} vs {big}"
    );

    // Nothing was lost in the store: the body is still there, whole.
    let got = engine
        .task_get(&json!({ "ref": 1, "annotations_limit": 2 }))
        .expect("get");
    let bodies: Vec<&str> = got["annotations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["body"].as_str().unwrap())
        .collect();
    assert!(bodies.contains(&long_body.as_str()));
}

/// `include_body` must never reach the params gate: `annotation.add` does not
/// accept it as a method param, so a forwarded copy would be an instant
/// `bad_request` on every call that names it.
#[test]
fn include_body_is_stripped_before_the_params_gate() {
    let engine = engine();
    engine.task_add(&json!({ "title": "t" })).expect("add");
    let server = McpServer::new(&engine, Scope::Write);
    for args in [
        json!({ "ref": 1, "body": "a", "include_body": false }),
        json!({ "ref": 1, "body": "b", "include_body": true }),
    ] {
        let resp = call(&server, 1, "tasqx_annotate_task", args.clone());
        assert!(!is_error(&resp), "`{args}` was refused: {resp}");
    }
}

// ---- D154: the three memory reads, slimmed ----------------------------------

/// D154: a search hit carries no `rank` unless the caller asks for it.
///
/// `rank` is the raw FTS5 bm25 float, seventeen characters of
/// `-1.2345678901234567` per hit, and `hits` is already sorted best-first — so
/// the number answers a question nobody asked. The JSON API still freezes it
/// (D56, `MEMORY_HIT_ROW`); this is the transport declining to send it, the way
/// D152 narrows a `task.list` row.
#[test]
fn a_search_hit_carries_no_rank_unless_asked_for() {
    let engine = engine();
    engine
        .memory_add(&json!({ "title": "envelope rules", "body": "every envelope carries an id" }))
        .expect("doc");
    let server = McpServer::new(&engine, Scope::Read);

    let bare = tool_json(&call(
        &server,
        1,
        "tasqx_search_memory",
        json!({ "query": "envelope" }),
    ));
    let hit = &bare["hits"][0];
    assert_eq!(
        hit["title"],
        json!("envelope rules"),
        "a hit came back: {bare}"
    );
    assert!(
        hit.get("rank").is_none(),
        "the default hit spends nothing on bm25: {hit}"
    );

    let asked = tool_json(&call(
        &server,
        2,
        "tasqx_search_memory",
        json!({ "query": "envelope", "include_rank": true }),
    ));
    assert!(
        asked["hits"][0]["rank"].is_number(),
        "asked for, the score is the engine's own: {}",
        asked["hits"][0]
    );
}

/// The same rule on the brief's memory half, measured where it is actually
/// sent: inside the machine block `include_json: true` buys.
#[test]
fn a_brief_memory_hit_carries_no_rank_unless_asked_for() {
    let engine = engine();
    engine
        .memory_add(&json!({ "title": "envelope rules", "body": "every envelope carries an id" }))
        .expect("doc");
    engine
        .task_add(&json!({ "title": "envelope rules" }))
        .expect("task");
    let server = McpServer::new(&engine, Scope::Read);

    let bare = tool_json(&call(
        &server,
        1,
        "tasqx_brief_task",
        json!({ "ref": 1, "include_json": true }),
    ));
    let hit = &bare["memory"]["hits"][0];
    assert_eq!(
        hit["title"],
        json!("envelope rules"),
        "a hit came back: {bare}"
    );
    assert!(
        hit.get("rank").is_none(),
        "the brief's JSON block is the stripped one: {hit}"
    );

    let asked = tool_json(&call(
        &server,
        2,
        "tasqx_brief_task",
        json!({ "ref": 1, "include_json": true, "include_rank": true }),
    ));
    assert!(
        asked["memory"]["hits"][0]["rank"].is_number(),
        "asked for, the score is the engine's own: {}",
        asked["memory"]["hits"][0]
    );
}

/// Eight docs every one of which matches the task's own title, so the page size
/// is the only thing deciding how many come back.
fn task_with_eight_matching_docs(engine: &Engine) {
    for n in 0..8 {
        engine
            .memory_add(&json!({
                "title": format!("envelope rules {n}"),
                "body": "the envelope rules say every envelope carries an id",
            }))
            .expect("doc");
    }
    engine
        .task_add(&json!({ "title": "envelope rules" }))
        .expect("task");
}

/// D154: the brief's memory page defaults to five hits, and an explicit
/// `memory_limit` is still answered exactly as asked.
#[test]
fn the_default_brief_memory_page_is_five_hits() {
    let engine = engine();
    task_with_eight_matching_docs(&engine);
    let server = McpServer::new(&engine, Scope::Read);

    let memory = |id: i64, extra: Value| -> Value {
        let mut args = json!({ "ref": 1, "include_json": true });
        for (k, v) in extra.as_object().expect("an object") {
            args[k.clone()] = v.clone();
        }
        tool_json(&call(&server, id, "tasqx_brief_task", args))["memory"].clone()
    };

    let default = memory(1, json!({}));
    assert_eq!(default["count"], json!(5), "the default page: {default}");
    assert_eq!(default["hits"].as_array().expect("hits").len(), 5);

    let eight = memory(2, json!({ "memory_limit": 8 }));
    assert_eq!(
        eight["count"],
        json!(8),
        "an explicit page is honoured: {eight}"
    );

    let none = memory(3, json!({ "memory_limit": 0 }));
    assert_eq!(none["count"], json!(0), "including zero: {none}");
    assert_eq!(none["hits"].as_array().expect("hits").len(), 0);
}

fn twenty_five_docs(engine: &Engine) {
    for n in 0..25 {
        engine
            .memory_add(&json!({
                "title": format!("doc {n}"),
                "body": "a body long enough to have a preview cut out of it",
                "source": format!("docs/{n}.md"),
            }))
            .expect("doc");
    }
}

/// D154: `tasqx_list_memory` with no `limit` is twenty compact rows, not every
/// doc in the store with a 160-character preview on each.
#[test]
fn an_unpaged_list_memory_call_is_twenty_narrow_rows() {
    let engine = engine();
    twenty_five_docs(&engine);
    let server = McpServer::new(&engine, Scope::Read);

    let body = tool_json(&call(&server, 1, "tasqx_list_memory", json!({})));
    assert_eq!(body["count"], json!(20), "the transport's page: {body}");
    assert_eq!(body["total"], json!(25));
    assert_eq!(body["next_offset"], json!(20), "and the walk is still open");
    for row in body["docs"].as_array().expect("docs") {
        assert_eq!(
            row_keys(row),
            vec!["id", "modified", "source", "title"],
            "a browse row is what identifies a doc, not its body: {row}"
        );
    }
}

/// D250: both new filters, with `standing: true`, walk a page at a time across
/// `next_offset` and end with a null one, each doc exactly once.
#[test]
fn list_memory_unscoped_filters_page_across_next_offset_with_standing() {
    let engine = engine();
    for i in 0..5 {
        add_doc(&engine, &format!("global {i}"), "b", None, true);
        add_doc(&engine, &format!("alpha {i}"), "b", Some("alpha"), true);
        add_doc(&engine, &format!("beta {i}"), "b", Some("beta"), true);
    }
    add_doc(&engine, "global plain", "b", None, false);
    let server = McpServer::new(&engine, Scope::Read);
    for (args, prefixes, total) in [
        (
            json!({ "unscoped_only": true, "standing": true }),
            vec!["global"],
            5,
        ),
        (
            json!({ "project": "alpha", "include_unscoped": true, "standing": true }),
            vec!["global", "alpha"],
            10,
        ),
    ] {
        let mut seen: Vec<String> = Vec::new();
        let mut offset = 0;
        loop {
            let mut a = args.clone();
            a["limit"] = json!(3);
            a["offset"] = json!(offset);
            let body = tool_json(&call(&server, 1, "tasqx_list_memory", a));
            assert_eq!(body["total"], json!(total), "{body}");
            for d in body["docs"].as_array().expect("docs") {
                seen.push(d["title"].as_str().expect("title").to_string());
            }
            match body["next_offset"].as_u64() {
                Some(n) => offset = n,
                None => break,
            }
        }
        assert_eq!(seen.len(), total, "{seen:?}");
        let mut dedup = seen.clone();
        dedup.sort();
        dedup.dedup();
        assert_eq!(dedup.len(), total, "no doc twice: {seen:?}");
        assert!(
            seen.iter()
                .all(|t| prefixes.iter().any(|p| t.starts_with(p)) && t != "global plain"),
            "{seen:?}"
        );
    }
    let refused = call(
        &server,
        2,
        "tasqx_list_memory",
        json!({ "include_unscoped": true }),
    );
    assert!(is_error(&refused), "{refused}");
}

/// The narrowing is about the ROW and the page is about how many, so a caller
/// that names its own `limit` still gets the compact row.
#[test]
fn an_explicit_list_memory_limit_is_still_narrowed() {
    let engine = engine();
    twenty_five_docs(&engine);
    let server = McpServer::new(&engine, Scope::Read);

    let body = tool_json(&call(
        &server,
        1,
        "tasqx_list_memory",
        json!({ "limit": 3 }),
    ));
    assert_eq!(body["count"], json!(3), "asked for three: {body}");
    assert_eq!(
        row_keys(&body["docs"][0]),
        vec!["id", "modified", "source", "title"],
        "still the compact row: {body}"
    );
}

/// `include_preview: true` is the engine's own row back, preview and all.
#[test]
fn list_memory_include_preview_is_the_engines_own_row() {
    let engine = engine();
    twenty_five_docs(&engine);
    let server = McpServer::new(&engine, Scope::Read);

    let body = tool_json(&call(
        &server,
        1,
        "tasqx_list_memory",
        json!({ "limit": 1, "include_preview": true }),
    ));
    let row = &body["docs"][0];
    assert_eq!(
        row_keys(row),
        vec![
            "_rev",
            "body_preview",
            "body_truncated",
            "created",
            "id",
            "modified",
            "project",
            "source",
            "standing",
            "title"
        ],
        "the ten frozen keys, untouched: {row}"
    );
}

/// `limit: 0` is a real page of nothing, not an omitted limit in disguise, and
/// the narrowing must not trip over an empty page.
#[test]
fn list_memory_limit_zero_returns_no_rows() {
    let engine = engine();
    twenty_five_docs(&engine);
    let server = McpServer::new(&engine, Scope::Read);

    let body = tool_json(&call(
        &server,
        1,
        "tasqx_list_memory",
        json!({ "limit": 0 }),
    ));
    assert_eq!(body["count"], json!(0), "zero means zero: {body}");
    assert_eq!(body["docs"].as_array().expect("docs").len(), 0);
    assert_eq!(body["total"], json!(25), "and the store is still counted");
}

/// Neither transport-only argument may reach the params gate: `memory.search`,
/// `task.brief` and `memory.list` refuse an unknown key, so a forwarded copy is
/// a `bad_request` on every call that names one.
#[test]
fn the_memory_transport_arguments_are_stripped_before_the_params_gate() {
    let engine = engine();
    twenty_five_docs(&engine);
    engine.task_add(&json!({ "title": "doc 1" })).expect("task");
    let server = McpServer::new(&engine, Scope::Read);
    for (tool, args) in [
        (
            "tasqx_search_memory",
            json!({ "query": "doc", "include_rank": false }),
        ),
        (
            "tasqx_search_memory",
            json!({ "query": "doc", "include_rank": true }),
        ),
        (
            "tasqx_brief_task",
            json!({ "ref": 1, "include_rank": true }),
        ),
        ("tasqx_list_memory", json!({ "include_preview": false })),
        ("tasqx_list_memory", json!({ "include_preview": true })),
    ] {
        let resp = call(&server, 1, tool, args.clone());
        assert!(!is_error(&resp), "`{tool}` refused `{args}`: {resp}");
    }
}

/// The brief's `include_rank` is only observable in the machine-readable
/// block: the rendered view never prints a rank, and that block is what
/// `include_json: true` buys (D151). A caller who passes the one without the
/// other gets an answer identical to the default, so the argument's own
/// description has to name the flag that makes it visible (PR #42 review).
#[test]
fn brief_include_rank_description_names_include_json_as_where_it_shows() {
    let engine = engine();
    let server = McpServer::new(&engine, Scope::Write).with_legacy_tools(true);
    let listed = server
        .handle_message(&json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }))
        .expect("tools/list is a request");
    let tools = listed["result"]["tools"].as_array().expect("tools array");
    let brief = tools
        .iter()
        .find(|t| t["name"] == "tasqx_brief_task")
        .expect("tasqx_brief_task is listed");
    let desc = brief["inputSchema"]["properties"]["include_rank"]["description"]
        .as_str()
        .unwrap_or_default();
    assert!(
        desc.contains("include_json"),
        "`include_rank`'s description on the brief should name `include_json` as the block \
         the rank appears in: {desc}"
    );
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

/// D211: `tasqx_move_annotation` moves a note by position, keeps its id, and is
/// refused to a read-only session.
#[test]
fn tasqx_move_annotation_moves_a_note_by_position_and_needs_write_scope() {
    let engine = engine();
    engine.task_add(&json!({ "title": "wrong" })).expect("add");
    engine.task_add(&json!({ "title": "right" })).expect("add");
    let note = engine
        .annotation_add(&json!({ "ref": 1, "body": "misfiled" }))
        .expect("note")["annotation"]["id"]
        .clone();
    let server = McpServer::new(&engine, Scope::Write);
    let r = call(
        &server,
        1,
        "tasqx_move_annotation",
        json!({ "ref": 1, "annotation_id": "1", "to": 2 }),
    );
    assert!(!is_error(&r), "{r}");
    assert_eq!(tool_text(&r)["annotation"]["id"], note, "{r}");
    let got = engine.task_get(&json!({ "ref": 2 })).expect("get");
    assert_eq!(got["annotations"][0]["body"], "misfiled");

    let read = McpServer::new(&engine, Scope::Read);
    let denied = call(
        &read,
        2,
        "tasqx_move_annotation",
        json!({ "ref": 2, "annotation_id": "1", "to": 1 }),
    );
    assert!(is_error(&denied), "{denied}");
}

/// D167: a count that arrives after completion had no MCP door — `token.add`
/// was on `UNEXPOSED_METHODS` — so an agent holding one had nowhere to put it.
/// The tool records exactly what `tasqx_complete_task`'s self-report records:
/// `self-report` at `medium`, with `tool` from the handshake.
#[test]
fn tasqx_add_tokens_records_a_total_after_completion() {
    let engine = engine();
    let server = McpServer::new(&engine, Scope::Write);
    server.handle_message(&json!({
        "jsonrpc": "2.0", "id": 0, "method": "initialize",
        "params": { "protocolVersion": "2025-06-18", "capabilities": {},
                    "clientInfo": { "name": "claude-code", "version": "2.1" } }
    }));
    call(&server, 1, "tasqx_add_task", json!({ "title": "t" }));
    call(&server, 2, "tasqx_complete_task", json!({ "ref": 1 }));
    let r = call(
        &server,
        3,
        "tasqx_add_tokens",
        json!({ "ref": 1, "total_tokens": 37898 }),
    );
    assert!(!is_error(&r), "{r}");
    let m = &tool_text(&r)["measurement"];
    assert_eq!(m["total_tokens"], 37898, "{r}");
    assert_eq!(m["source"], "self-report", "{r}");
    assert_eq!(m["confidence"], "medium", "{r}");
    assert_eq!(m["tool"], "claude-code 2.1", "{r}");

    // Write-scoped: a read-only session cannot reach it.
    let read = McpServer::new(&engine, Scope::Read);
    let denied = call(
        &read,
        4,
        "tasqx_add_tokens",
        json!({ "ref": 1, "tool": "x" }),
    );
    assert!(
        is_error(&denied) || denied.get("error").is_some(),
        "{denied}"
    );
}

/// An agent cannot self-certify: `source` and `confidence` are not its to
/// set over MCP, so sending either is refused and writes nothing (D50, D167).
#[test]
fn tasqx_add_tokens_refuses_a_caller_set_source_or_confidence() {
    let engine = engine();
    let server = McpServer::new(&engine, Scope::Write);
    call(&server, 1, "tasqx_add_task", json!({ "title": "t" }));
    for (key, value) in [("confidence", "high"), ("source", "otel")] {
        let r = call(
            &server,
            2,
            "tasqx_add_tokens",
            json!({ "ref": 1, "tool": "x", "total_tokens": 5, key: value }),
        );
        assert!(is_error(&r), "{key} must be refused: {r}");
        let text = r["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains(key), "{text}");
    }
    let n: i64 = engine
        .conn()
        .query_row("SELECT COUNT(*) FROM token_usage", [], |r| r.get(0))
        .unwrap();
    assert_eq!(n, 0);
}

// ---- D186: task.start's memory block and the standing-rulings addendum ------

/// `tasqx_start_timer` gains the same memory half `task.brief` computes: a
/// doc matching the task's own title comes back under `memory.hits`, the way
/// it already does for the brief.
#[test]
fn start_timer_carries_the_briefs_memory_block() {
    let engine = engine();
    engine
        .memory_add(&json!({ "title": "envelope rules", "body": "every envelope carries an id" }))
        .expect("doc");
    engine
        .task_add(&json!({ "title": "envelope rules" }))
        .expect("task");
    let server = McpServer::new(&engine, Scope::Write);

    let started = tool_json(&call(&server, 1, "tasqx_start_timer", json!({ "ref": 1 })));
    assert_eq!(started["status"], json!("active"), "{started}");
    let hit = &started["memory"]["hits"][0];
    assert_eq!(
        hit["title"],
        json!("envelope rules"),
        "a hit came back: {started}"
    );
    assert!(
        hit.get("rank").is_none(),
        "start_timer advertises no `include_rank` of its own: {hit}"
    );
}

/// D227: the read side is measured. A read-scope connection's `tasqx_brief_task`
/// still answers (the event it records changes no task data), a start that
/// carried memory counts as briefed, and a start that opted out does not.
#[test]
fn briefing_and_a_memory_carrying_start_count_as_briefed_under_any_scope() {
    let engine = engine();
    for title in [
        "read briefed",
        "start briefed",
        "start opted out",
        "never read",
    ] {
        engine.task_add(&json!({ "title": title })).expect("task");
    }
    let read = McpServer::new(&engine, Scope::Read);
    let brief = call(&read, 1, "tasqx_brief_task", json!({ "ref": 1 }));
    assert!(
        !is_error(&brief),
        "a brief stays callable on read scope: {brief}"
    );

    let write = McpServer::new(&engine, Scope::Write);
    call(&write, 2, "tasqx_start_timer", json!({ "ref": 2 }));
    call(
        &write,
        3,
        "tasqx_start_timer",
        json!({ "ref": 3, "include_memory": false }),
    );
    for r in 1..=4 {
        call(&write, 10 + r, "tasqx_complete_task", json!({ "ref": r }));
    }

    let out = tool_json(&call(
        &read,
        20,
        "tasqx_outcomes",
        json!({ "metrics": ["unbriefed"] }),
    ));
    let u = &out["groups"][0]["unbriefed"];
    assert_eq!(u["refs"], json!([3, 4]), "{out}");
    assert_eq!(u["n"], 4);
}

/// `include_memory: false` drops the block, and the rest of the answer is
/// `task.start`'s own frozen result — checked here against the JSON API's
/// direct call on an identically seeded store.
#[test]
fn include_memory_false_drops_the_block_and_leaves_the_rest_unchanged() {
    let with_docs = |engine: &Engine| {
        engine
            .memory_add(&json!({ "title": "envelope rules", "body": "every envelope" }))
            .expect("doc");
        engine
            .task_add(&json!({ "title": "envelope rules" }))
            .expect("task");
    };

    let engine = engine();
    with_docs(&engine);
    let server = McpServer::new(&engine, Scope::Write);
    let via_mcp = tool_json(&call(
        &server,
        1,
        "tasqx_start_timer",
        json!({ "ref": 1, "include_memory": false }),
    ));
    assert!(
        via_mcp.get("memory").is_none(),
        "include_memory: false must drop the block: {via_mcp}"
    );

    let direct_engine = Engine::open_in_memory().expect("open in-memory store");
    with_docs(&direct_engine);
    let via_api = direct_engine
        .task_start(&json!({ "ref": 1 }))
        .expect("task.start");
    // `id` and `interval_started` are UUIDv7/clock-derived and differ between
    // the two separate stores this test seeds; every other key of the frozen
    // `R_TASK_START` shape must still agree byte for byte.
    let mut mcp_keys: Vec<&String> = via_mcp.as_object().unwrap().keys().collect();
    let mut api_keys: Vec<&String> = via_api.as_object().unwrap().keys().collect();
    mcp_keys.sort();
    api_keys.sort();
    assert_eq!(
        mcp_keys, api_keys,
        "include_memory: false must carry exactly task.start's own key set"
    );
    for key in [
        "status",
        "title",
        "short_id",
        "already_running",
        "auto_stopped",
    ] {
        assert_eq!(
            via_mcp[key], via_api[key],
            "`{key}` must agree: {via_mcp} vs {via_api}"
        );
    }
}

/// `tasqx_complete_task` on a write-scope connection carries the retrospective
/// in-band (D222): the six questions, the routing and the retraction step.
#[test]
fn complete_task_carries_the_retro_block_on_write_scope() {
    let engine = engine();
    engine
        .task_add(&json!({ "title": "ship it" }))
        .expect("task");
    let server = McpServer::new(&engine, Scope::Write);

    let done = tool_json(&call(
        &server,
        1,
        "tasqx_complete_task",
        json!({ "ref": 1 }),
    ));
    assert_eq!(done["status"], json!("done"), "{done}");
    let retro = done["retro"].as_str().expect("a retro block");
    for needle in [
        "correct or redirect",
        "standing:true",
        "Goal vs delivered",
        "Rework",
        "discovery",
        "redo",
        "procedure",
        "straight through, nothing to record",
        "skill candidate:",
        "hook candidate",
        "tasqx_remove it (permanent)",
        "tasqx_memory add",
    ] {
        assert!(retro.contains(needle), "retro lacks `{needle}`: {retro}");
    }
    assert!(
        retro.len() <= 1_536,
        "retro is paid per completion: {}",
        retro.len()
    );
}

/// `include_retro: false` answers `task.done`'s own frozen key set.
#[test]
fn include_retro_false_drops_the_block() {
    let engine = engine();
    engine
        .task_add(&json!({ "title": "ship it" }))
        .expect("task");
    let server = McpServer::new(&engine, Scope::Write);

    let done = tool_json(&call(
        &server,
        1,
        "tasqx_complete_task",
        json!({ "ref": 1, "include_retro": false }),
    ));
    assert_eq!(done["status"], json!("done"), "{done}");
    assert!(done.get("retro").is_none(), "{done}");

    let direct = Engine::open_in_memory().expect("open in-memory store");
    direct
        .task_add(&json!({ "title": "ship it" }))
        .expect("task");
    let api = direct.task_done(&json!({ "ref": 1 })).expect("task.done");
    let mut mcp_keys: Vec<&String> = done.as_object().unwrap().keys().collect();
    let mut api_keys: Vec<&String> = api.as_object().unwrap().keys().collect();
    mcp_keys.sort();
    api_keys.sort();
    assert_eq!(mcp_keys, api_keys);
}

/// A read-scope connection cannot complete a task at all, so no retro reaches it.
#[test]
fn read_scope_gets_no_retro_block() {
    let engine = engine();
    engine
        .task_add(&json!({ "title": "ship it" }))
        .expect("task");
    let server = McpServer::new(&engine, Scope::Read);

    let response = call(&server, 1, "tasqx_complete_task", json!({ "ref": 1 }));
    assert!(!response.to_string().contains("Retro"), "{response}");
}

/// The write-scope instructions tell an agent to store a correction when it
/// lands (D222); the read-scope text names no write tool.
#[test]
fn write_instructions_say_to_store_a_correction_the_moment_it_lands() {
    assert!(instructions_of(Scope::Write).contains("the moment it lands"));
    assert!(!instructions_of(Scope::Read).contains("the moment it lands"));
}

/// `tasqx_add_task` carries a tiny `rulings` addendum: the standing docs of
/// the project the new task actually landed in, titles only.
#[test]
fn add_task_carries_the_standing_rulings_for_the_project_it_landed_in() {
    let engine = engine();
    engine.project_create(&json!({ "name": "beta" })).unwrap();
    add_doc(&engine, "beta rule", "beta only", Some("beta"), true);
    let server = McpServer::new(&engine, Scope::Write);

    let added = tool_json(&call(
        &server,
        1,
        "tasqx_add_task",
        json!({ "title": "t", "project": "beta" }),
    ));
    assert_eq!(
        added["rulings"],
        json!(["beta rule"]),
        "the task's own project's standing doc: {added}"
    );

    // A project with nothing standing and nothing else carries no block.
    engine.project_create(&json!({ "name": "gamma" })).unwrap();
    let bare = tool_json(&call(
        &server,
        2,
        "tasqx_add_task",
        json!({ "title": "t2", "project": "gamma" }),
    ));
    assert!(
        bare.get("rulings").is_none(),
        "an empty block must be omitted, not sent empty: {bare}"
    );
}

/// `tasqx_list_tasks` carries the same addendum on an `@working` page,
/// scoped to the session's own project (workdir inference, D157) — and not
/// on a filter that does not ask to pick work.
#[test]
fn list_tasks_at_working_carries_the_rulings_block_a_plain_filter_does_not() {
    let engine = engine();
    engine.project_create(&json!({ "name": "beta" })).unwrap();
    add_doc(&engine, "beta rule", "beta only", Some("beta"), true);
    engine
        .task_add(&json!({ "title": "t", "project": "beta" }))
        .expect("task");
    let server =
        McpServer::new(&engine, Scope::Write).with_workdir(Some(temp_repo("beta-186/beta")));

    let working = tool_json(&call(
        &server,
        1,
        "tasqx_list_tasks",
        json!({ "filter": "@working" }),
    ));
    assert_eq!(
        working["rulings"],
        json!(["beta rule"]),
        "an @working page names the session's own project's rulings: {working}"
    );

    let plain = tool_json(&call(
        &server,
        2,
        "tasqx_list_tasks",
        json!({ "filter": "project:beta" }),
    ));
    assert!(
        plain.get("rulings").is_none(),
        "a filter that is not picking work carries no addendum: {plain}"
    );
}

/// #20: an `@working` page over the budget is cut, and the cut keeps the
/// D186 addendum. The re-cut once rebuilt the page from a hand-picked five
/// keys, so `rulings` reached only the clients whose page happened to fit,
/// and this addendum is the one channel to clients that ignore
/// `initialize.instructions`. Every key the cut does not recompute rides
/// through (D305).
#[test]
fn an_over_budget_working_page_keeps_its_rulings() {
    let engine = engine();
    engine.project_create(&json!({ "name": "beta" })).unwrap();
    add_doc(&engine, "beta rule", "beta only", Some("beta"), true);
    let long = "w".repeat(400);
    for i in 0..200 {
        engine
            .task_add(&json!({ "title": format!("{long} #{i}"), "project": "beta" }))
            .expect("task");
    }
    let server =
        McpServer::new(&engine, Scope::Write).with_workdir(Some(temp_repo("beta-20/beta")));

    let result = call(
        &server,
        1,
        "tasqx_list_tasks",
        json!({ "filter": "@working", "limit": 200 }),
    );
    let text = result["result"]["content"][0]["text"]
        .as_str()
        .expect("text");
    assert!(
        text.len() <= 24_576,
        "{} bytes is over the budget",
        text.len()
    );
    let page = tool_json(&result);
    assert!(
        page["count"].as_u64().expect("count") < 200,
        "an explicit limit of 200 was cut by bytes, not by a row ceiling: {}",
        page["count"]
    );
    assert_eq!(
        page["rulings"],
        json!(["beta rule"]),
        "a cut @working page still names the project's rulings"
    );
}

// ---- tasqx_next and add_task's checks and dependencies (D213, #1120) ---------

/// The text of block zero of a tools/call result (the rendered view).
fn view_of(result: &Value) -> String {
    result["result"]["content"][0]["text"]
        .as_str()
        .expect("text block")
        .to_string()
}

fn add(server: &McpServer, title: &str, extra: Value) -> i64 {
    let mut args = json!({ "title": title });
    for (k, v) in extra.as_object().expect("object").iter() {
        args[k] = v.clone();
    }
    let r = call(server, 1, "tasqx_add_task", args);
    assert!(!is_error(&r), "add failed: {r}");
    tool_text(&r)["short_id"].as_i64().unwrap()
}

#[test]
fn next_answers_the_most_urgent_unblocked_task_as_a_view_with_json_optional() {
    let engine = engine();
    let server = McpServer::new(&engine, Scope::Read);
    let w = McpServer::new(&engine, Scope::Write);
    let low = add(&w, "low one", json!({ "priority": "L" }));
    let high = add(&w, "high one", json!({ "priority": "H" }));
    let blocked = add(
        &w,
        "blocked urgent",
        json!({ "priority": "H", "due": "yesterday" }),
    );
    let r = call(
        &w,
        2,
        "tasqx_add_dependency",
        json!({ "ref": blocked, "depends_on": low }),
    );
    assert!(!is_error(&r));
    call(
        &w,
        3,
        "tasqx_annotate_task",
        json!({ "ref": high, "body": "Ship the thing.\n\nSecond paragraph stays out." }),
    );

    let r = call(&server, 4, "tasqx_next", json!({}));
    assert!(!is_error(&r), "{r}");
    let view = view_of(&r);
    assert!(view.contains("high one"), "{view}");
    assert!(view.contains("Ship the thing."), "{view}");
    assert!(!view.contains("Second paragraph"), "{view}");
    assert!(!view.contains("blocked urgent"), "{view}");
    assert_eq!(
        r["result"]["content"].as_array().unwrap().len(),
        1,
        "view alone by default (D151)"
    );

    let r = call(&server, 5, "tasqx_next", json!({ "include_json": true }));
    let body = tool_json(&r);
    assert_eq!(body["task"]["short_id"], high);
    assert!(
        body.get("active").is_none(),
        "no resume block unasked: {body}"
    );
}

#[test]
fn next_on_an_empty_scope_says_so_and_project_scopes_the_pick() {
    let engine = engine();
    let w = McpServer::new(&engine, Scope::Write);
    engine
        .project_create(&json!({ "name": "alpha" }))
        .expect("project");
    engine
        .project_create(&json!({ "name": "beta" }))
        .expect("project");
    add(
        &w,
        "alpha work",
        json!({ "project": "alpha", "priority": "L" }),
    );
    add(
        &w,
        "beta work",
        json!({ "project": "beta", "priority": "H" }),
    );

    let r = call(
        &w,
        2,
        "tasqx_next",
        json!({ "project": "alpha", "include_json": true }),
    );
    assert_eq!(tool_json(&r)["task"]["title"], "alpha work");
    let r = call(&w, 3, "tasqx_next", json!({ "filter": "project:beta" }));
    assert!(view_of(&r).contains("beta work"));
    let r = call(&w, 4, "tasqx_next", json!({ "filter": "+nosuchtag" }));
    assert!(!is_error(&r));
    assert!(
        view_of(&r).to_lowercase().contains("nothing"),
        "{}",
        view_of(&r)
    );
}

#[test]
fn next_with_resume_names_the_active_task_its_holder_and_the_latest_notes() {
    let engine = engine();
    let w = McpServer::new(&engine, Scope::Write);
    let a = add(&w, "in flight", json!({}));
    let b = add(&w, "noted earlier", json!({}));
    let c = add(&w, "noted last", json!({}));
    let done = add(&w, "finished", json!({}));
    call(
        &w,
        2,
        "tasqx_annotate_task",
        json!({ "ref": b, "body": "older note" }),
    );
    call(
        &w,
        3,
        "tasqx_annotate_task",
        json!({ "ref": done, "body": "done note" }),
    );
    call(&w, 4, "tasqx_complete_task", json!({ "ref": done }));
    let long = "x".repeat(600);
    call(
        &w,
        5,
        "tasqx_annotate_task",
        json!({ "ref": c, "body": long }),
    );
    call(&w, 6, "tasqx_start_timer", json!({ "ref": a }));

    let r = call(
        &w,
        7,
        "tasqx_next",
        json!({ "resume": true, "include_json": true }),
    );
    assert!(!is_error(&r), "{r}");
    let body = tool_json(&r);
    assert_eq!(body["active"][0]["short_id"], a);
    assert!(
        body["active"][0]["held_by"].is_string(),
        "the MCP connection stamps an actor (D140): {body}"
    );
    let recent = body["recent"].as_array().expect("recent");
    let ids: Vec<i64> = recent
        .iter()
        .map(|t| t["short_id"].as_i64().unwrap())
        .collect();
    assert_eq!(
        ids,
        vec![c, b],
        "newest note first, done tasks left out: {body}"
    );
    let note = recent[0]["note"]["body"].as_str().unwrap();
    assert!(
        note.chars().count() <= 201,
        "cut near 200 chars: {}",
        note.len()
    );
    assert!(recent[0]["note"]["created"].is_string());
    let view = view_of(&r);
    assert!(
        view.contains("in flight") && view.contains("noted last"),
        "{view}"
    );
}

#[test]
fn next_with_resume_is_scoped_by_project_and_caps_recent_at_five() {
    let engine = engine();
    let w = McpServer::new(&engine, Scope::Write);
    engine
        .project_create(&json!({ "name": "p" }))
        .expect("project");
    for i in 0..7 {
        let t = add(&w, &format!("p task {i}"), json!({ "project": "p" }));
        call(
            &w,
            2,
            "tasqx_annotate_task",
            json!({ "ref": t, "body": "n" }),
        );
    }
    engine
        .project_create(&json!({ "name": "q" }))
        .expect("project");
    let other = add(&w, "elsewhere", json!({ "project": "q" }));
    call(
        &w,
        3,
        "tasqx_annotate_task",
        json!({ "ref": other, "body": "n" }),
    );
    let r = call(
        &w,
        4,
        "tasqx_next",
        json!({ "project": "p", "resume": true, "include_json": true }),
    );
    let body = tool_json(&r);
    let recent = body["recent"].as_array().unwrap();
    assert_eq!(recent.len(), 5);
    assert!(recent
        .iter()
        .all(|t| t["title"].as_str().unwrap().starts_with("p task")));
}

#[test]
fn add_task_takes_checks_and_dependencies_in_one_call() {
    let engine = engine();
    let w = McpServer::new(&engine, Scope::Write);
    let first = add(&w, "first", json!({}));
    let second = add(&w, "second", json!({}));
    let r = call(
        &w,
        2,
        "tasqx_add_task",
        json!({
            "title": "gated", "checks": ["tests pass", "docs written"],
            "depends_on": [first, second]
        }),
    );
    assert!(!is_error(&r), "{r}");
    let out = tool_text(&r);
    let sid = out["short_id"].as_i64().unwrap();
    assert_eq!(out["depends_on"], json!([first, second]));
    assert_eq!(out["checks"].as_array().unwrap().len(), 2);
    assert_eq!(out["blocked"], true);

    let got = tool_json(&call(
        &w,
        3,
        "tasqx_get_task",
        json!({ "ref": sid, "include_json": true }),
    ));
    let bodies: Vec<&str> = got["checks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["body"].as_str().unwrap())
        .collect();
    assert_eq!(bodies, vec!["tests pass", "docs written"]);
    assert_eq!(got["blocked"], true);
}

#[test]
fn add_task_with_a_missing_dependency_creates_nothing() {
    let engine = engine();
    let w = McpServer::new(&engine, Scope::Write);
    let r = call(
        &w,
        1,
        "tasqx_add_task",
        json!({ "title": "orphan", "checks": ["c"], "depends_on": [999] }),
    );
    assert!(is_error(&r), "{r}");
    let list = tool_json(&call(&w, 2, "tasqx_list_tasks", json!({ "filter": "" })));
    assert_eq!(list["total"], 0, "nothing was created: {list}");
    let r = call(&w, 3, "tasqx_add_task", json!({ "title": "next" }));
    assert_eq!(tool_text(&r)["short_id"], 1, "no short_id was burned");
}

#[test]
fn add_task_refuses_a_blank_check() {
    let engine = engine();
    let w = McpServer::new(&engine, Scope::Write);
    let r = call(
        &w,
        1,
        "tasqx_add_task",
        json!({ "title": "t", "checks": [""] }),
    );
    assert!(is_error(&r), "{r}");
    let list = tool_json(&call(&w, 2, "tasqx_list_tasks", json!({ "filter": "" })));
    assert_eq!(list["total"], 0);
}

/// D241: `note.list` returns whole bodies, so this transport pages it by
/// default the way it pages `memory.list`, and `total` says what was cut.
#[test]
fn list_notes_is_paged_by_default() {
    let engine = engine();
    for i in 0..25 {
        engine
            .note_add(&json!({ "body": format!("note {i}") }))
            .expect("seed a note");
    }
    let server = McpServer::new(&engine, Scope::Write);
    let page = tool_text(&call(&server, 1, "tasqx_list_notes", json!({})));
    assert_eq!(page["count"], json!(20), "{page}");
    assert_eq!(page["total"], json!(25), "{page}");
    assert_eq!(page["next_offset"], json!(20), "{page}");
}

// ---- D241 addendum: note bodies are bounded per response ---------------------

/// A default `tasqx_list_notes` page of twenty enormous notes fits the
/// response budget because each body is cut and marked, and `tasqx_get_note`
/// is the read that returns one whole: at D148's default cap, then every byte
/// once `max_body_bytes` is raised to the `body_bytes` the cut reported.
#[test]
fn a_page_of_huge_notes_fits_the_budget_and_one_is_read_whole_by_get_note() {
    let engine = engine();
    for i in 0..25 {
        tasqx_core::dispatch(
            &engine,
            "note.add",
            &json!({ "body": format!("note {i} {}", "Read later — https://example.com/a.\n".repeat(3_000)) }),
        )
        .expect("note.add");
    }
    let server = McpServer::new(&engine, Scope::Read);

    let out = call(&server, 1, "tasqx_list_notes", json!({}));
    assert!(!is_error(&out), "{out}");
    let sent = serde_json::to_string(&out).expect("json").len();
    assert!(sent < 24_576, "a default page answered {sent} bytes");
    let page = tool_text(&out);
    assert_eq!(
        page["count"],
        json!(20),
        "the page is not shortened: {page}"
    );
    let full = page["notes"][0]["body_bytes"].as_u64().expect("body_bytes");
    for note in page["notes"].as_array().expect("notes") {
        assert_eq!(note["body_truncated"], json!(true), "{note}");
    }

    let one = tool_text(&call(&server, 2, "tasqx_get_note", json!({ "id": 25 })));
    assert_eq!(one["body_truncated"], json!(true), "D148's default cap");
    assert_eq!(one["body"].as_str().expect("body").len(), 16_384);
    let whole = tool_text(&call(
        &server,
        3,
        "tasqx_get_note",
        json!({ "id": 25, "max_body_bytes": full }),
    ));
    assert!(
        whole.get("body_truncated").is_none(),
        "{}",
        whole["body_bytes"]
    );
    assert_eq!(whole["body"].as_str().expect("body").len() as u64, full);
}

// ---- #22 (D305): a memory doc's body is bounded per response -----------------

/// A body the size of an imported DESIGN.md, in two shapes: plain prose, and
/// prose whose quotes and backslashes double on the wire, so the byte cap
/// alone does not hold the budget and the fit behind it has to.
fn huge_doc_bodies() -> [String; 2] {
    [
        "## A heading — café, naïve\nOrdinary prose that runs on for a while.\n".repeat(16_000),
        "\"\\\"q\"\\\n".repeat(150_000),
    ]
}

/// #22: `tasqx_get_memory` answered a 1.1 MB doc whole. It now cuts the body
/// at D148's default cap, inside the 24 KB budget, marks the cut with the
/// real `body_bytes`, and names the `body_offset` that reads on; walking
/// those offsets returns every byte, multibyte characters included (D305).
#[test]
fn a_one_megabyte_doc_answers_inside_the_budget_and_its_offsets_walk_every_byte() {
    let engine = engine();
    for (n, body) in huge_doc_bodies().into_iter().enumerate() {
        assert!(body.len() > 1_000_000, "{}", body.len());
        let id = engine
            .memory_add(&json!({ "title": format!("big {n}"), "body": body }))
            .expect("memory.add")["id"]
            .clone();
        let server = McpServer::new(&engine, Scope::Read);

        let first = call(
            &server,
            1,
            "tasqx_browse",
            json!({ "action": "get_memory", "id": id }),
        );
        assert!(!is_error(&first), "{first}");
        let sent = first["result"]["content"][0]["text"]
            .as_str()
            .expect("text")
            .len();
        assert!(
            sent <= 24_576,
            "shape {n}: a default read answered {sent} bytes"
        );
        let doc = tool_text(&first);
        assert_eq!(doc["body_truncated"], json!(true), "shape {n}");
        assert_eq!(doc["body_bytes"], json!(body.len()), "shape {n}");
        assert_eq!(
            doc["title"],
            json!(format!("big {n}")),
            "the doc's fields stay"
        );

        let mut got = doc["body"].as_str().expect("body").to_string();
        let mut next = doc["next_body_offset"].clone();
        let mut id_n = 2;
        while let Some(at) = next.as_u64() {
            assert_eq!(
                at,
                got.len() as u64,
                "shape {n}: the offset is where the cut stopped"
            );
            let part = call(
                &server,
                id_n,
                "tasqx_browse",
                json!({ "action": "get_memory", "id": id, "body_offset": at }),
            );
            let sent = part["result"]["content"][0]["text"]
                .as_str()
                .expect("text")
                .len();
            assert!(
                sent <= 24_576,
                "shape {n}: a walked read answered {sent} bytes"
            );
            let part = tool_text(&part);
            got.push_str(part["body"].as_str().expect("body"));
            next = part["next_body_offset"].clone();
            id_n += 1;
            assert!(id_n < 500, "shape {n}: the walk does not end");
        }
        assert!(got == body, "shape {n}: the walk lost or added bytes");
    }
}

/// D148's escape, one read over: a caller who raises `max_body_bytes` to the
/// `body_bytes` a cut reported reads the doc whole, oversized on purpose.
#[test]
fn a_raised_cap_reads_a_huge_doc_whole() {
    let engine = engine();
    let body = huge_doc_bodies()[0].clone();
    let id = engine
        .memory_add(&json!({ "title": "big", "body": body }))
        .expect("memory.add")["id"]
        .clone();
    let server = McpServer::new(&engine, Scope::Read);
    let whole = tool_text(&call(
        &server,
        1,
        "tasqx_get_memory",
        json!({ "id": id, "max_body_bytes": body.len() }),
    ));
    assert!(
        whole.get("body_truncated").is_none(),
        "{}",
        whole["body_bytes"]
    );
    assert!(whole["body"] == json!(body));
    assert!(whole.get("next_body_offset").is_none());
}

/// D305, review round 1: a prefix check misses a doc's final slice and an
/// edited first slice, and either written back drops the rest of the doc.
/// So a body shorter than the stored one, for a doc a default read cuts, is
/// refused unless the caller says `replace_body: true`; a short doc that a
/// default read answers whole still takes a shorter edit as before.
#[test]
fn a_shorter_body_for_a_doc_a_default_read_cuts_needs_replace_body() {
    let engine = engine();
    let body = "keep every word of this doc. ".repeat(600);
    assert!(body.len() > 16_384);
    let id = engine
        .memory_add(&json!({ "title": "keep", "body": body }))
        .expect("memory.add")["id"]
        .clone();
    let server = McpServer::new(&engine, Scope::Write);
    let first = tool_text(&call(&server, 1, "tasqx_get_memory", json!({ "id": id })));
    let next = first["next_body_offset"].clone();
    let last = tool_text(&call(
        &server,
        2,
        "tasqx_get_memory",
        json!({ "id": id, "body_offset": next }),
    ));
    let mut edited = first["body"].as_str().expect("body").to_string();
    edited.replace_range(0..1, "K");
    for (n, sent) in [last["body"].clone(), json!(edited)]
        .into_iter()
        .enumerate()
    {
        let out = call(
            &server,
            10 + n as i64,
            "tasqx_update_memory",
            json!({ "id": id, "body": sent }),
        );
        assert!(is_error(&out), "case {n}: {out}");
        assert_eq!(
            out["result"]["structuredContent"]["error"]["code"],
            json!("conflict"),
            "case {n}"
        );
        let held = tasqx_core::dispatch(&engine, "memory.get", &json!({ "id": id })).expect("get");
        assert!(held["body"] == json!(body), "case {n}: the doc is intact");
    }

    let out = call(
        &server,
        20,
        "tasqx_memory",
        json!({ "action": "update", "id": id, "body": "short now", "replace_body": true }),
    );
    assert!(!is_error(&out), "{out}");
    let held = tasqx_core::dispatch(&engine, "memory.get", &json!({ "id": id })).expect("get");
    assert_eq!(held["body"], json!("short now"));

    let small = engine
        .memory_add(&json!({ "title": "small", "body": "a b c d" }))
        .expect("memory.add")["id"]
        .clone();
    let out = call(
        &server,
        21,
        "tasqx_update_memory",
        json!({ "id": small, "body": "a b" }),
    );
    assert!(
        is_error(&out),
        "round 3: any shorter body needs replace_body: {out}"
    );
    let out = call(
        &server,
        22,
        "tasqx_update_memory",
        json!({ "id": small, "body": "a b", "replace_body": true }),
    );
    assert!(!is_error(&out), "{out}");
}

/// D305, round 3: on MCP any body shorter than the stored doc's is refused
/// without `replace_body: true`, however the doc was read. A short doc read
/// with an explicit `max_body_bytes: 5`, then with a `body_offset`, and
/// written back is refused, through `name` (one test per entry name).
fn a_sliced_short_doc_written_back_is_refused_through(name: &str, extra: Value) {
    let engine = engine();
    let body = "first second third fourth fifth sixth";
    let id = engine
        .memory_add(&json!({ "title": "short", "body": body }))
        .expect("memory.add")["id"]
        .clone();
    let server = McpServer::new(&engine, Scope::Write);
    for (n, read) in [json!({ "max_body_bytes": 5 }), json!({ "body_offset": 6 })]
        .into_iter()
        .enumerate()
    {
        let mut args = read.clone();
        args["id"] = id.clone();
        let slice = tool_text(&call(&server, 1, "tasqx_get_memory", args));
        let mut write = extra.clone();
        write["id"] = id.clone();
        write["body"] = slice["body"].clone();
        let out = call(&server, 2, name, write);
        assert!(is_error(&out), "{name} read {n}: {out}");
        let err = &out["result"]["structuredContent"]["error"];
        assert_eq!(err["code"], json!("conflict"), "{name} read {n}");
        let msg = err["message"].as_str().expect("message");
        assert!(
            msg.contains("replace_body") && msg.contains("slice"),
            "{msg}"
        );
        let held = tasqx_core::dispatch(&engine, "memory.get", &json!({ "id": id })).expect("get");
        assert_eq!(
            held["body"],
            json!(body),
            "{name} read {n}: the doc is intact"
        );
    }
    let mut write = extra;
    write["id"] = id.clone();
    write["body"] = json!("first");
    write["replace_body"] = json!(true);
    let out = call(&server, 3, name, write);
    assert!(!is_error(&out), "{out}");
}

#[test]
fn a_sliced_short_doc_written_back_is_refused_through_tasqx_update_memory() {
    a_sliced_short_doc_written_back_is_refused_through("tasqx_update_memory", json!({}));
}

#[test]
fn a_sliced_short_doc_written_back_is_refused_through_tasqx_memory_update() {
    a_sliced_short_doc_written_back_is_refused_through(
        "tasqx_memory",
        json!({ "action": "update" }),
    );
}

/// D305, round 3: a default read the session's own `stale_refs` pushed over
/// the budget is cut, and that cut written back is refused like any other
/// shorter body.
#[test]
fn a_default_cut_caused_by_stale_refs_written_back_is_refused() {
    let engine = engine();
    let repo = temp_repo("stale-cut/stalecut");
    std::fs::create_dir_all(repo.join("src")).unwrap();
    engine
        .project_create(&json!({ "name": "stalecut" }))
        .unwrap();
    let body: String = (0..20)
        .map(|i| format!("see `src/{}{i}.rs` and ", "n".repeat(600)))
        .collect();
    assert!(body.len() < 16_384, "{}", body.len());
    let id = engine
        .memory_add(&json!({ "title": "stale", "body": body, "project": "stalecut" }))
        .expect("memory.add")["id"]
        .clone();
    let server = McpServer::new(&engine, Scope::Write).with_workdir(Some(repo));
    let read = tool_text(&call(&server, 1, "tasqx_get_memory", json!({ "id": id })));
    assert_eq!(
        read["body_truncated"],
        json!(true),
        "stale_refs made the read cut"
    );
    let out = call(
        &server,
        2,
        "tasqx_update_memory",
        json!({ "id": id, "body": read["body"] }),
    );
    assert!(is_error(&out), "{out}");
    let held = tasqx_core::dispatch(&engine, "memory.get", &json!({ "id": id })).expect("get");
    assert!(held["body"] == json!(body), "the doc is intact");
}

/// D305, review round 1: the fit measures what it sends. A body whose first
/// part escapes six-fold and whose rest is plain fooled an estimate from the
/// average ratio; the answer must still fit, and the walk must still be whole.
#[test]
fn a_mixed_escape_doc_fits_the_budget_by_its_real_size() {
    let engine = engine();
    let body = format!("{}{}", "\u{1}".repeat(3_000), "a".repeat(200_000));
    let id = engine
        .memory_add(&json!({ "title": "mixed", "body": body }))
        .expect("memory.add")["id"]
        .clone();
    let server = McpServer::new(&engine, Scope::Read);
    let mut got = String::new();
    let mut next = json!(0);
    let mut n = 1;
    while let Some(at) = next.as_u64() {
        let out = call(
            &server,
            n,
            "tasqx_get_memory",
            json!({ "id": id, "body_offset": at }),
        );
        let sent = out["result"]["content"][0]["text"]
            .as_str()
            .expect("text")
            .len();
        assert!(sent <= 24_576, "read {n} answered {sent} bytes");
        let part = tool_text(&out);
        got.push_str(part["body"].as_str().expect("body"));
        next = part["next_body_offset"].clone();
        n += 1;
        assert!(n < 100, "the walk does not end");
    }
    assert!(got == body, "the walk lost or added bytes");
}

/// D305, review round 1: a doc whose own fields are over the budget has no
/// slice that fits, so the read is refused with `response_too_large` rather
/// than sent oversized.
#[test]
fn a_doc_whose_title_alone_is_over_the_budget_is_refused() {
    let engine = engine();
    let id = engine
        .memory_add(&json!({ "title": "t".repeat(25_000), "body": "body" }))
        .expect("memory.add")["id"]
        .clone();
    let server = McpServer::new(&engine, Scope::Read);
    let out = call(&server, 1, "tasqx_get_memory", json!({ "id": id }));
    assert!(is_error(&out), "{out}");
    assert_eq!(
        out["result"]["structuredContent"]["error"]["code"],
        json!("response_too_large")
    );
}

/// A cut doc written back would destroy its tail: `tasqx_update_memory`
/// refuses a body that is a strict prefix of the stored one, as
/// `tasqx_update_note` does (D241 addendum, D305).
#[test]
fn a_cut_doc_body_written_back_is_refused() {
    let engine = engine();
    let body = "keep every word of this doc. ".repeat(1_000);
    let id = engine
        .memory_add(&json!({ "title": "keep", "body": body }))
        .expect("memory.add")["id"]
        .clone();
    let server = McpServer::new(&engine, Scope::Write);
    let cut = tool_text(&call(&server, 1, "tasqx_get_memory", json!({ "id": id })));
    assert_eq!(cut["body_truncated"], json!(true), "{cut}");
    let out = call(
        &server,
        2,
        "tasqx_update_memory",
        json!({ "id": id, "body": cut["body"] }),
    );
    assert!(is_error(&out), "{out}");
    assert_eq!(
        out["result"]["structuredContent"]["error"]["code"],
        json!("conflict")
    );
    let held = tasqx_core::dispatch(&engine, "memory.get", &json!({ "id": id })).expect("get");
    assert_eq!(held["body"], json!(body), "the doc is intact");

    let out = call(
        &server,
        3,
        "tasqx_update_memory",
        json!({ "id": id, "body": "a real edit", "replace_body": true }),
    );
    assert!(!is_error(&out), "{out}");
}

/// Promotion is final and archives the note, so a host gating on
/// `destructiveHint` must gate it (D241 addendum).
#[test]
fn promoting_a_note_is_destructive() {
    let tools = listed_annotations();
    let promote = &tools
        .iter()
        .find(|(n, _)| n == "tasqx_promote_note")
        .expect("listed")
        .1;
    assert_eq!(promote["destructiveHint"], json!(true));
}

/// A cut row written back would destroy the note's tail for good — notes have
/// no undo (D241) — so `tasqx_update_note` refuses a body that is a strict
/// prefix of the stored one, while a real edit still lands (D241 addendum).
#[test]
fn a_cut_note_body_written_back_is_refused_and_a_real_edit_passes() {
    let engine = engine();
    tasqx_core::dispatch(&engine, "note.add", &json!({ "body": "keep every word" }))
        .expect("note.add");
    let server = McpServer::new(&engine, Scope::Write);

    let page = tool_text(&call(
        &server,
        1,
        "tasqx_list_notes",
        json!({ "max_body_bytes": 5 }),
    ));
    let cut = page["notes"][0].clone();
    assert_eq!(cut["body_truncated"], json!(true), "{cut}");
    let out = call(
        &server,
        2,
        "tasqx_update_note",
        json!({ "id": cut["id"], "body": cut["body"] }),
    );
    assert!(is_error(&out), "{out}");
    assert_eq!(
        out["result"]["structuredContent"]["error"]["code"],
        json!("conflict")
    );
    let held = tasqx_core::dispatch(&engine, "note.get", &json!({ "id": 1 })).expect("get");
    assert_eq!(held["body"], json!("keep every word"), "the note is intact");

    let out = call(
        &server,
        3,
        "tasqx_update_note",
        json!({ "id": 1, "body": "keep every word, and more" }),
    );
    assert!(!is_error(&out), "{out}");
    let out = call(
        &server,
        4,
        "tasqx_update_note",
        json!({ "id": 1, "body": "new text" }),
    );
    assert!(
        !is_error(&out),
        "a shorter body that is not a prefix is an edit: {out}"
    );
}

// ---- tasqx_update_memory: `project: null` clears the scope (#4202, D251) ----

#[test]
fn update_memory_passes_a_null_project_through_to_clear_it() {
    let engine = Engine::open_in_memory().expect("engine");
    tasqx_core::dispatch(&engine, "project.create", &json!({ "name": "ledger" })).expect("project");
    let id = tasqx_core::dispatch(
        &engine,
        "memory.add",
        &json!({ "title": "R", "body": "b", "project": "ledger" }),
    )
    .expect("add")["id"]
        .clone();
    let server = McpServer::new(&engine, Scope::Write).with_legacy_tools(true);
    let resp = call(
        &server,
        1,
        "tasqx_update_memory",
        json!({ "id": id, "project": null }),
    );
    assert!(!is_error(&resp), "{resp}");
    let doc = tasqx_core::dispatch(&engine, "memory.get", &json!({ "id": id })).expect("get");
    assert!(doc["project"].is_null(), "{doc}");

    let listed = server
        .handle_message(&json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }))
        .unwrap();
    let tool = listed["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "tasqx_update_memory")
        .unwrap();
    // D292: one type, never a list of two. `""` clears it on the new
    // `tasqx_memory` update; the earlier tool refuses it as it always did.
    assert_eq!(
        tool["inputSchema"]["properties"]["project"]["type"],
        json!("string")
    );
    let resp = call(
        &server,
        3,
        "tasqx_update_memory",
        json!({ "id": id, "project": "ledger" }),
    );
    assert!(!is_error(&resp), "{resp}");
    let resp = call(
        &server,
        4,
        "tasqx_update_memory",
        json!({ "id": id, "project": "" }),
    );
    assert!(is_error(&resp), "{resp}");
    let resp = call(
        &server,
        5,
        "tasqx_memory",
        json!({ "action": "update", "id": id, "project": "" }),
    );
    assert!(!is_error(&resp), "{resp}");
    let doc = tasqx_core::dispatch(&engine, "memory.get", &json!({ "id": id })).expect("get");
    assert!(doc["project"].is_null(), "{doc}");
}

// ---- D252: the whole handshake is bounded -------------------------------

use tasqx_core::mcp::{handshake_instructions, HandshakeInstructions, MCP_INSTRUCTIONS_CAP};

fn pack(engine: &Engine, scope: Scope, refresh: Option<&str>) -> HandshakeInstructions {
    handshake_instructions(engine, None, scope, refresh).expect("pack")
}

/// `n` standing rulings in project `alpha` (the default project, so the
/// handshake infers it), each with a title and a gist of `gist_len` bytes.
fn alpha_with(n: usize, title: &str, gist_len: usize) -> Engine {
    let engine = engine();
    engine.project_create(&json!({ "name": "alpha" })).unwrap();
    for i in 0..n {
        add_doc(
            &engine,
            &format!("{title} {i}"),
            &"g".repeat(gist_len),
            Some("alpha"),
            true,
        );
    }
    engine
}

#[test]
fn the_whole_handshake_stays_under_the_cap_for_any_number_of_rulings() {
    let refresh = "memory: 3 doc(s) refreshed from disk.";
    for n in [0, 1, 12, 100] {
        let engine = alpha_with(n, "a ruling about something", 200);
        for scope in [Scope::Write, Scope::Read] {
            let got = pack(&engine, scope, Some(refresh));
            assert!(
                got.bytes <= MCP_INSTRUCTIONS_CAP,
                "{n} rulings, {scope:?}: {} bytes",
                got.bytes
            );
            assert_eq!(got.bytes, got.text.len());
            assert_eq!(got.shown + got.omitted, n);
            assert!(got.text.contains(refresh), "{}", got.text);
            assert!(got.text.ends_with(&tasqx_core::mcp::instructions(scope)));
        }
    }
}

#[test]
fn rulings_lead_and_the_read_only_text_is_never_cut() {
    let engine = alpha_with(100, "a ruling about something", 200);
    let got = pack(&engine, Scope::Read, None);
    assert!(got.text.starts_with("Standing rulings for project alpha"));
    assert!(
        got.text.contains("This server is read-only"),
        "{}",
        got.text
    );
    assert!(got.omitted > 0 && got.shown > 0, "{got:?}");
}

#[test]
fn an_empty_store_hands_over_d141_text_alone() {
    let got = pack(&engine(), Scope::Write, None);
    assert_eq!(got.text, tasqx_core::mcp::instructions(Scope::Write));
    assert_eq!((got.shown, got.gist, got.omitted), (0, 0, 0));
}

#[test]
fn unicode_titles_and_a_long_unicode_project_name_stay_under_the_cap() {
    let engine = engine();
    let project = "é".repeat(100) + "日本語";
    engine.project_create(&json!({ "name": project })).unwrap();
    for i in 0..30 {
        add_doc(
            &engine,
            &format!("日本語のルール🙂 {i} {}", "ü".repeat(20)),
            &"ß".repeat(300),
            Some(&project),
            true,
        );
    }
    let got = pack(&engine, Scope::Write, None);
    assert!(got.bytes <= MCP_INSTRUCTIONS_CAP, "{} bytes", got.bytes);
    assert!(got.omitted > 0, "{got:?}");
    assert!(got.text.contains(&project), "{}", got.text);
}

#[test]
fn one_oversized_title_is_skipped_and_counted_and_later_ones_still_show() {
    let engine = engine();
    engine.project_create(&json!({ "name": "alpha" })).unwrap();
    for i in 0..3 {
        add_doc(&engine, &format!("small {i}"), "x", Some("alpha"), true);
    }
    // Newest, so first in rank order.
    add_doc(&engine, &"huge ".repeat(1_000), "x", Some("alpha"), true);
    let got = pack(&engine, Scope::Write, None);
    assert!(got.bytes <= MCP_INSTRUCTIONS_CAP, "{} bytes", got.bytes);
    assert_eq!((got.shown, got.omitted), (3, 1), "{}", got.text);
    for i in 0..3 {
        assert!(got.text.contains(&format!("- small {i}")), "{}", got.text);
    }
    assert!(!got.text.contains("huge"), "{}", got.text);
    assert!(
        got.text.contains("\n1 more standing rulings"),
        "{}",
        got.text
    );
}

#[test]
fn every_short_title_is_listed_before_any_ruling_gets_a_gist() {
    // 12 titles cost far less than the allowance; their gists cost far more.
    let engine = alpha_with(12, "rule", 240);
    let got = pack(&engine, Scope::Write, None);
    assert_eq!((got.shown, got.omitted), (12, 0), "{}", got.text);
    assert!(got.gist < 12, "{got:?}");
    assert!(got.bytes <= MCP_INSTRUCTIONS_CAP);
    // Rank order is newest first: the gists are a prefix.
    for i in 0..12 {
        let want_gist = 11 - i < got.gist;
        let line = got
            .text
            .lines()
            .find(|l| *l == format!("- rule {i}") || l.starts_with(&format!("- rule {i}: ")))
            .unwrap_or_else(|| panic!("rule {i} missing:\n{}", got.text));
        assert_eq!(line.contains(": ggg"), want_gist, "{line}");
    }
}

#[test]
fn pass_two_stops_at_the_first_gist_that_does_not_fit() {
    // Rank order (newest first): A short gist, B long gist, C short gist, then
    // filler titles that eat the room. Over every filler count, C may carry
    // its gist only when B does; and some count has A with B refused.
    let mut exercised = false;
    for filler in 0..160 {
        let engine = engine();
        engine.project_create(&json!({ "name": "alpha" })).unwrap();
        for i in 0..filler {
            add_doc(&engine, &format!("filler {i:02}"), "f", Some("alpha"), true);
        }
        add_doc(&engine, "ruling c", "cgist", Some("alpha"), true);
        add_doc(&engine, "ruling b", &"b".repeat(240), Some("alpha"), true);
        add_doc(&engine, "ruling a", "agist", Some("alpha"), true);
        let t = pack(&engine, Scope::Write, None).text;
        let (a, b, c) = (
            t.contains("- ruling a: agist"),
            t.contains(&format!("- ruling b: {}", "b".repeat(240))),
            t.contains("- ruling c: cgist"),
        );
        assert!(!c || b, "filler {filler}: c has a gist past b:\n{t}");
        exercised |= a && !b && t.contains("- ruling c");
    }
    assert!(exercised, "no filler count put B just out of reach");
}

#[test]
fn the_footer_counts_exactly_what_was_left_out_and_names_the_call() {
    let engine = alpha_with(100, "a ruling about something", 10);
    let got = pack(&engine, Scope::Write, None);
    let listed = got.text.matches("\n- a ruling about something").count();
    assert_eq!(listed, got.shown);
    assert!(got.omitted > 0 && got.shown + got.omitted == 100, "{got:?}");
    assert!(
        got.text.contains(&format!(
            "\n{} more standing rulings do not fit this handshake. List them with \
             tasqx_browse list_memory {{\"project\":\"alpha\",\"standing\":true,\
             \"include_unscoped\":true,\"include_preview\":true}} (page with next_offset), \
             then get_memory for a body.",
            got.omitted
        )),
        "{}",
        got.text
    );
    // Nothing omitted, no footer.
    let few = pack(&alpha_with(2, "r", 10), Scope::Write, None);
    assert_eq!(few.omitted, 0);
    assert!(!few.text.contains("do not fit"), "{}", few.text);
}

#[test]
fn without_a_project_the_footer_asks_for_the_unscoped_ones() {
    let engine = engine();
    for i in 0..100 {
        add_doc(&engine, &format!("an unscoped ruling {i}"), "g", None, true);
    }
    let got = pack(&engine, Scope::Write, None);
    assert!(got
        .text
        .starts_with("Standing rulings (no project inferred"));
    assert!(got.omitted > 0, "{got:?}");
    assert!(
        got.text.contains(
            "tasqx_browse list_memory {\"standing\":true,\"unscoped_only\":true,\
             \"include_preview\":true} (page with next_offset)"
        ),
        "{}",
        got.text
    );
    assert!(!got.text.contains("include_unscoped"), "{}", got.text);
}

#[test]
fn the_footer_escapes_the_project_name_as_a_json_string() {
    let engine = engine();
    let name = "we\"ird\\ name";
    engine.project_create(&json!({ "name": name })).unwrap();
    for i in 0..100 {
        add_doc(
            &engine,
            &format!("a ruling about {i}"),
            "g",
            Some(name),
            true,
        );
    }
    let got = pack(&engine, Scope::Write, None);
    assert!(got.omitted > 0, "{got:?}");
    assert!(
        got.text
            .contains(r#"{"project":"we\"ird\\ name","standing":true"#),
        "{}",
        got.text
    );
}

#[test]
fn topical_notes_fill_only_what_the_standing_rulings_leave() {
    let engine = alpha_with(1, "the one rule", 10);
    add_doc(&engine, "a note", "context", Some("alpha"), false);
    let got = pack(&engine, Scope::Write, None);
    assert!(
        got.text.contains("Recent notes for project alpha"),
        "{}",
        got.text
    );
    // Overflowing standing rulings leave no room for notes (D246).
    let full = alpha_with(100, "a ruling about something", 10);
    add_doc(&full, "a note", "context", Some("alpha"), false);
    assert!(!pack(&full, Scope::Write, None)
        .text
        .contains("Recent notes"));
    // Nor when every title fits but some gist did not.
    // Over rule counts, some leave a gap too small for the next gist but big
    // enough for a short note; none may show the note.
    let mut exercised = false;
    for n in 4..=14 {
        let gisty = alpha_with(n, "rule", 240);
        add_doc(&gisty, "a note", "c", Some("alpha"), false);
        let got = pack(&gisty, Scope::Write, None);
        if got.omitted == 0 && got.gist < got.shown {
            exercised = true;
            assert!(!got.text.contains("Recent notes"), "{n}: {}", got.text);
        }
    }
    assert!(exercised);
}

/// The footer's own call, parsed out of the handshake text and run through
/// `tasqx_list_memory` a page at a time: the titles it returns.
fn footer_call_titles(server: &McpServer, text: &str) -> std::collections::BTreeSet<String> {
    let rest = text
        .split("tasqx_browse list_memory ")
        .nth(1)
        .unwrap_or_else(|| panic!("no recovery call in the footer:\n{text}"));
    let mut filter = serde_json::Deserializer::from_str(rest)
        .into_iter::<Value>()
        .next()
        .expect("a filter")
        .expect("the footer's filter is JSON");
    filter["limit"] = json!(7);
    let mut titles = std::collections::BTreeSet::new();
    let mut pages = 0;
    loop {
        let out = call(server, 90 + pages, "tasqx_list_memory", filter.clone());
        assert!(!is_error(&out), "{out}");
        let page = tool_text(&out);
        for d in page["docs"].as_array().expect("docs") {
            assert!(d["standing"] == json!(true), "{d}");
            titles.insert(d["title"].as_str().unwrap().to_string());
        }
        pages += 1;
        match page["next_offset"].as_i64() {
            Some(n) => filter["offset"] = json!(n),
            None => break,
        }
    }
    assert!(pages > 1, "the filter was paged through");
    titles
}

/// What the handshake listed: the titles on its `- ` lines.
fn listed_titles(text: &str) -> std::collections::BTreeSet<String> {
    text.lines()
        .filter_map(|l| l.strip_prefix("- "))
        .map(|l| l.split(": ").next().unwrap().to_string())
        .collect()
}

/// The footer's call, run as printed, returns every standing ruling the
/// session is owed, so the omitted ones are among them and nothing else is,
/// and `tasqx_get_memory` reads one whole.
#[test]
fn the_footers_call_returns_the_omitted_rulings_with_a_project() {
    let engine = engine();
    engine.project_create(&json!({ "name": "alpha" })).unwrap();
    engine.project_create(&json!({ "name": "beta" })).unwrap();
    let mut owed = std::collections::BTreeSet::new();
    for i in 0..25 {
        for (scope, label) in [(Some("alpha"), "alpha"), (None, "global")] {
            let title = format!("{label} ruling about something {i}");
            add_doc(&engine, &title, &format!("body of {title}"), scope, true);
            owed.insert(title);
        }
    }
    add_doc(&engine, "beta ruling", "b", Some("beta"), true);
    add_doc(&engine, "alpha note", "n", Some("alpha"), false);

    let server = McpServer::new(&engine, Scope::Write).with_workdir(Some(temp_repo("m4198/alpha")));
    let text = instructions_from(&server);
    let listed = listed_titles(&text);
    assert!(
        listed.len() < owed.len(),
        "the handshake overflowed:\n{text}"
    );
    let got = footer_call_titles(&server, &text);
    assert_eq!(got, owed);
    assert!(listed.is_subset(&got) && !got.is_empty());
    let omitted: Vec<_> = owed.difference(&listed).collect();
    assert!(text.contains(&format!("\n{} more standing rulings", omitted.len())));

    let one = omitted[0];
    let docs = tool_text(&call(
        &server,
        200,
        "tasqx_list_memory",
        json!({ "project": "alpha", "standing": true, "include_unscoped": true, "limit": 50 }),
    ));
    let id = docs["docs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["title"] == one.as_str())
        .expect("the omitted doc is listed")["id"]
        .clone();
    let doc = tool_text(&call(&server, 201, "tasqx_get_memory", json!({ "id": id })));
    assert_eq!(doc["body"], json!(format!("body of {one}")));
}

#[test]
fn the_footers_call_returns_the_omitted_rulings_with_no_project() {
    let engine = engine();
    engine.project_create(&json!({ "name": "gone" })).unwrap();
    let mut owed = std::collections::BTreeSet::new();
    for i in 0..80 {
        let title = format!("global ruling about something {i}");
        add_doc(&engine, &title, "g", None, true);
        owed.insert(title);
    }
    add_doc(&engine, "scoped ruling", "s", Some("gone"), true);
    add_doc(&engine, "unscoped note", "n", None, false);
    engine.project_archive(&json!({ "name": "gone" })).unwrap();

    let server = McpServer::new(&engine, Scope::Write);
    let text = instructions_from(&server);
    assert!(text.contains("\"unscoped_only\":true"), "{text}");
    assert!(listed_titles(&text).len() < owed.len(), "{text}");
    assert_eq!(footer_call_titles(&server, &text), owed);
}

/// A project name too long for the header and the exact-name footer to share
/// the allowance must not break the cap: a fixed notice without the name
/// replaces both, and every ruling counts as omitted.
#[test]
fn a_project_name_too_long_for_the_footer_gets_a_bounded_notice() {
    let engine = engine();
    let name = "p".repeat(1600);
    engine.project_create(&json!({ "name": name })).unwrap();
    let mut owed = std::collections::BTreeSet::new();
    let mut ruling = |title: String, scope: Option<&str>| {
        add_doc(&engine, &title, "x", scope, true);
        owed.insert(title);
    };
    ruling("huge ".repeat(1_000), Some(&name));
    for i in 0..10 {
        ruling(format!("small ruling {i}"), Some(&name));
    }
    ruling("an unscoped ruling".into(), None);
    let total = owed.len();
    for scope in [Scope::Write, Scope::Read] {
        let refresh = Some("memory: 1 doc(s) refreshed from disk.");
        let got = pack(&engine, scope, refresh);
        assert!(
            got.bytes <= MCP_INSTRUCTIONS_CAP,
            "{scope:?}: {}",
            got.bytes
        );
        assert_eq!(
            (got.shown, got.gist, got.omitted),
            (0, 0, total),
            "{scope:?}"
        );
        assert!(!got.text.contains(&name), "{scope:?}");
        assert!(
            got.text.starts_with(&format!(
                "{total} standing rulings do not fit this handshake."
            )),
            "{}",
            got.text
        );
        assert!(!got.text.contains("tasqx mcp instructions"));
        assert!(got.text.ends_with(&tasqx_core::mcp::instructions(scope)));
        // The printed call is real JSON and, paged through, reaches every
        // omitted ruling (it lists every scope, so it may reach more).
        let server = McpServer::new(&engine, scope);
        let reached = footer_call_titles(&server, &got.text);
        assert!(owed.is_subset(&reached), "{scope:?}: {reached:?}");
    }
}

// ---- D254: the write-scope base text leaves the rulings room ------------

/// The write-scope text is capped so the standing rulings keep 1,500 bytes
/// under [`MCP_INSTRUCTIONS_CAP`] (D254).
#[test]
fn write_scope_base_text_leaves_the_rulings_at_least_1500_bytes() {
    let base = tasqx_core::mcp::instructions(Scope::Write).len();
    assert!(
        base + 2 <= MCP_INSTRUCTIONS_CAP - 1_500,
        "write-scope base text is {base} bytes"
    );
}

/// Eleven rulings with ~100-byte titles all appear in write scope.
#[test]
fn eleven_realistic_rulings_all_appear_in_write_scope() {
    let engine = engine();
    engine.project_create(&json!({ "name": "alpha" })).unwrap();
    for i in 0..11 {
        let title = format!(
            "{i:02} {}",
            "a ruling title of a realistic length ".repeat(3)
        );
        add_doc(&engine, &title[..100], "g", Some("alpha"), true);
    }
    let got = pack(
        &engine,
        Scope::Write,
        Some("memory: 3 doc(s) refreshed from disk."),
    );
    assert_eq!((got.shown, got.omitted), (11, 0), "{}", got.text);
}

// ---- tools/list snapshot -------------------------------------------------------

/// The whole advertised tool surface, both scopes, as the bytes `tools/list`
/// answers: every name, description, input schema and annotation, in order.
///
/// It pins what a client reads, so a refactor of how the specs are built
/// (#43 split one 1,490-line table into a fn per tool) cannot move a byte of
/// it unseen. A deliberate surface change re-blesses it: run this test with
/// `TASQX_MCP_BLESS=1`, then review the fixture's diff as the change it is.
const TOOLS_LIST_SNAPSHOT: &str = include_str!("fixtures/mcp-tools-list.json");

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

// ---- the handshake as a prompt (D306) ------------------------------------------

/// D306: `prompts/get` of `session` on a server that already ran `initialize`.
fn session_prompt(server: &McpServer, id: u64) -> Value {
    server
        .handle_message(&json!({
            "jsonrpc": "2.0", "id": id, "method": "prompts/get",
            "params": { "name": "session" }
        }))
        .expect("prompts/get is a request")
}

/// D306: a client that drops `initialize.instructions` still lists one prompt,
/// and its text is the handshake string byte for byte, in either scope, rulings
/// included.
#[test]
fn the_session_prompt_is_the_handshake_instructions_byte_for_byte() {
    for scope in [Scope::Read, Scope::Write] {
        let engine = engine();
        add_doc(&engine, "never push to main", "branch first", None, true);
        let server = McpServer::new(&engine, scope);
        let init = server
            .handle_message(&json!({
                "jsonrpc": "2.0", "id": 1, "method": "initialize",
                "params": { "protocolVersion": "2025-06-18", "capabilities": {} }
            }))
            .unwrap();
        assert!(
            init["result"]["capabilities"]["prompts"].is_object(),
            "{init}"
        );
        let handshake = init["result"]["instructions"].as_str().unwrap();
        assert!(handshake.contains("never push to main"), "{handshake}");

        let listed = server
            .handle_message(&json!({ "jsonrpc": "2.0", "id": 2, "method": "prompts/list" }))
            .unwrap();
        let prompts = listed["result"]["prompts"].as_array().expect("prompts");
        assert_eq!(prompts.len(), 1, "{listed}");
        assert_eq!(prompts[0]["name"], "session");
        assert!(prompts[0]["description"].is_string());

        let got = session_prompt(&server, 3);
        let messages = got["result"]["messages"].as_array().expect("messages");
        assert_eq!(messages.len(), 1, "{got}");
        assert_eq!(messages[0]["role"], "user");
        assert_eq!(messages[0]["content"]["type"], "text");
        assert_eq!(messages[0]["content"]["text"].as_str().unwrap(), handshake);
    }
}

/// D306: a ruling stored after `initialize` reaches the prompt, which packs
/// afresh like `tasqx mcp instructions` does.
#[test]
fn the_session_prompt_packs_the_rulings_as_they_stand_now() {
    let engine = engine();
    let server = McpServer::new(&engine, Scope::Write);
    let before = instructions_from(&server);
    add_doc(&engine, "always rebase", "never merge commits", None, true);
    let got = session_prompt(&server, 2);
    let text = got["result"]["messages"][0]["content"]["text"]
        .as_str()
        .unwrap();
    assert!(!before.contains("always rebase"));
    assert!(text.contains("always rebase"), "{text}");
}

/// D306: an unknown prompt name is a JSON-RPC invalid-params error, not an
/// empty prompt.
#[test]
fn an_unknown_prompt_name_is_invalid_params() {
    let engine = engine();
    let server = McpServer::new(&engine, Scope::Write);
    for params in [json!({ "name": "nope" }), json!({})] {
        let resp = server
            .handle_message(&json!({
                "jsonrpc": "2.0", "id": 4, "method": "prompts/get", "params": params
            }))
            .unwrap();
        assert_eq!(resp["error"]["code"], -32602, "{resp}");
        assert!(resp.get("result").is_none());
    }
}
