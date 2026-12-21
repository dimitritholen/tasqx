//! What starting and picking up work carries: the client's name on the events,
//! and the memory and standing rulings beside the answer (D186).

use crate::common::{engine, is_error, mcp_call as call};
use crate::rulings::add_doc;
use crate::session_project::temp_repo;
use crate::{tool_json, tool_text};
use serde_json::{json, Value};
use tasqx_core::{Engine, McpServer, Scope};

/// The newest event payload of the given op, straight from the store — events
/// are the durable correlation record, so this is the surface under test.
pub(super) fn event_payload(engine: &Engine, op: &str) -> Value {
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
