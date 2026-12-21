//! The wire: the handshake sequence, the protocol revision it settles on, and how
//! a message, a batch or a malformed one is framed and answered.

use crate::common::{engine, is_error, mcp_call as call};
use crate::{common, tool_text};
use serde_json::{json, Value};
use tasqx_core::{Engine, McpServer, Scope};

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
pub(super) fn negotiated<'e>(engine: &'e Engine, version: Option<&str>) -> McpServer<'e> {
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
