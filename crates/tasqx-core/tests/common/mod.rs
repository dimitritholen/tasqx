#![allow(dead_code)]

use serde_json::{json, Value};
use tasqx_core::{dispatch, ApiError, Engine, McpServer};

pub fn engine() -> Engine {
    Engine::open_in_memory().expect("open in-memory store")
}

pub fn call(e: &Engine, method: &str, params: Value) -> Result<Value, ApiError> {
    dispatch(e, method, &params)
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
