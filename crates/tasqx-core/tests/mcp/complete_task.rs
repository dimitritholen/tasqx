//! `tasqx_complete_task` and `tasqx_add_tokens`: the tokens and tool recorded,
//! the checks hint, the closing card and the retro block.

use crate::common::{engine, is_error, mcp_call as call};
use crate::start_task::event_payload;
use crate::{tool_json, tool_text};
use serde_json::{json, Value};
use tasqx_core::{Engine, McpServer, Scope};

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
        notice.starts_with("Closing card omitted") && notice.contains("task.get"),
        "an over-budget card is replaced by a notice naming a read that answers: {notice}"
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
