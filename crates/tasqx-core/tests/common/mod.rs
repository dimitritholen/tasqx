#![allow(dead_code)]

#[path = "../support/steps.rs"]
mod steps;

use tasqx_scratch as _;

use serde_json::{json, Value};
use tasqx_core::{dispatch, ApiError, Engine, McpServer};

pub fn engine() -> Engine {
    Engine::open_in_memory().expect("open in-memory store")
}

pub fn call(e: &Engine, method: &str, params: Value) -> Result<Value, ApiError> {
    dispatch(e, method, &params)
}

/// `event.revert` after writes that did not go through [`call`].
pub fn revert(e: &Engine, params: &Value) -> Result<Value, ApiError> {
    steps::number_steps(e.conn());
    dispatch(e, "event.revert", params)
}

pub fn ok(e: &Engine, method: &str, params: Value) -> Value {
    dispatch(e, method, &params).unwrap_or_else(|err| panic!("{method} {params}: {err:?}"))
}

pub fn add(e: &Engine, title: &str) -> i64 {
    ok(e, "task.add", json!({ "title": title }))["short_id"]
        .as_i64()
        .expect("short_id")
}

pub fn add_with(e: &Engine, title: &str, extra: Value) -> i64 {
    let mut params = json!({ "title": title });
    if let Some(obj) = extra.as_object() {
        for (k, v) in obj {
            params[k] = v.clone();
        }
    }
    ok(e, "task.add", params)["short_id"]
        .as_i64()
        .expect("add returns short_id")
}

pub fn count(e: &Engine, sql: &str) -> i64 {
    e.conn().query_row(sql, [], |r| r.get(0)).unwrap()
}

pub fn mcp_call(server: &McpServer, id: i64, name: &str, arguments: Value) -> Value {
    server
        .handle_message(&json!({
            "jsonrpc": "2.0", "id": id, "method": "tools/call",
            "params": { "name": name, "arguments": arguments }
        }))
        .expect("tools/call is a request and yields a response")
}

pub fn is_error(result: &Value) -> bool {
    result["result"]["isError"].as_bool().unwrap_or(false)
}

/// Pin `TASQX_NOW` for this whole test binary, once, before any engine call.
///
/// For a binary whose tests compare two reads byte for byte: a value computed
/// from the clock, such as an active task's `tracked`, differs when the reads
/// straddle a wall-clock second. The pin is process-global (CONTRIBUTING), so
/// call it only from a binary in which every test is meant to run pinned, and
/// first thing in each test: `Once` makes the other threads wait for the write
/// instead of reading the environment while it changes.
pub fn pin_clock(at: &str) {
    static PIN: std::sync::Once = std::sync::Once::new();
    PIN.call_once(|| std::env::set_var("TASQX_NOW", at));
    assert_eq!(
        std::env::var("TASQX_NOW").as_deref(),
        Ok(at),
        "one binary, one pin"
    );
}

/// A `task.get` answer without `tracked`, the one field that follows the clock.
///
/// For a test that compares two reads of a task whose timer may run: `tracked`
/// moves when a second passes between them. What it is computed from stays in the
/// comparison: `active_since` here, and the events when the test reads them.
pub fn untimed(mut task: Value) -> Value {
    let fields = task.as_object_mut().expect("a task is an object");
    fields.remove("tracked").expect("task.get answers tracked");
    task
}

/// Every text block of a tool's answer, the bytes the response budget counts.
pub fn text_of(result: &Value) -> String {
    result["result"]["content"]
        .as_array()
        .map(|blocks| {
            blocks
                .iter()
                .filter_map(|b| b["text"].as_str())
                .collect::<Vec<_>>()
                .join("\n---\n")
        })
        .unwrap_or_default()
}

/// The last text block of a tool's answer, as JSON where it is JSON.
pub fn json_of(result: &Value) -> Value {
    let text = result["result"]["content"]
        .as_array()
        .and_then(|c| c.last())
        .and_then(|b| b["text"].as_str())
        .expect("a text block");
    serde_json::from_str(text).unwrap_or(Value::String(text.to_string()))
}

/// The answers of the `tasqx api` calls that `text` names, each run as printed.
pub fn all_recovered(e: &Engine, text: &str) -> Vec<Value> {
    let run = |rest: &str| {
        let (envelope, _) = rest.split_once("` to `tasqx api`").expect(text);
        let envelope = &format!("{{{envelope}");
        let answer = tasqx_core::handle_envelope(e, envelope);
        assert_eq!(answer["ok"], true, "{envelope}: {answer}");
        answer["result"].clone()
    };
    text.split("send `{").skip(1).map(run).collect()
}

/// The answer of the one `tasqx api` call that `text` names.
pub fn recovered(e: &Engine, text: &str) -> Value {
    let mut answers = all_recovered(e, text);
    assert_eq!(answers.len(), 1, "one call: {text}");
    answers.remove(0)
}
