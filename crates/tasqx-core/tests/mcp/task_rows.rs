//! `tasqx_list_tasks`: the page it cuts a long list to (D70) and the fields of a
//! default row (D152).

use crate::common::{engine, mcp_call as call};
use crate::tool_json;
use serde_json::{json, Value};
use tasqx_core::{McpServer, Scope};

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
pub(super) fn row_keys(row: &Value) -> Vec<String> {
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
