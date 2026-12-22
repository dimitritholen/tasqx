//! What an event says its task was before it and left it as (D369).
//!
//! A client that draws an earlier day walks a task back through its events.
//! This is the one reading of those events: the CLI's charts call it, and a
//! client over the socket gets it from `event.list {statuses: true}`.

use serde_json::Value;

/// The status an event leaves its task in, or `None` when it sets none.
pub fn status_after<'a>(op: &str, payload: &'a Value) -> Option<&'a str> {
    match op {
        "add" => text(payload, "status").or(Some("pending")),
        // D238: a reopened proposal goes back to triage, and the event says so.
        "reopen" => text(payload, "to").or(Some("pending")),
        // The only cancel the JSON API's `task.modify` and MCP can write.
        "modify" => text(payload, "status"),
        // An undo names the status it put back: `restored.status` after a
        // done or a cancel, `restored.fields.status` after a modify.
        "undo" => {
            let restored = payload.get("restored")?;
            text(restored, "status").or_else(|| text(restored.get("fields")?, "status"))
        }
        _ => always_leaves(op),
    }
}

/// The status an event found its task in, where it says or implies one.
pub fn status_before<'a>(op: &str, payload: &'a Value) -> Option<&'a str> {
    match op {
        "add" => None,
        "stop" => Some("active"),
        "modify" => text(payload.get("before")?, "status"),
        "undo" => match text(payload, "reverted_op")? {
            "reopen" => Some("pending"),
            reverted => always_leaves(reverted),
        },
        _ => text(payload, "from"),
    }
}

/// The status of an operation that leaves every task the same.
fn always_leaves(op: &str) -> Option<&'static str> {
    match op {
        "start" => Some("active"),
        "stop" | "accept" => Some("pending"),
        "done" => Some("done"),
        "cancel" => Some("cancelled"),
        _ => None,
    }
}

fn text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key)?.as_str()
}
