//! Merges of made-up histories: the fixtures.

use super::*;

#[cfg(test)]
mod clock_skew;
#[cfg(test)]
mod intervals;

// Crafted two-machine histories, so the intervals below are hours long
// and every stamp is chosen rather than read off the clock.
const TID: &str = "0193bbbb-0000-7000-8000-00000000f001";

/// One machine's copy of the task and its log.
type Machine = (Value, Vec<Value>);

fn at(hm: &str) -> String {
    format!("2099-01-01T{hm}:00Z")
}

/// Task event number `n` (its id sorts by `n`), at `hm`.
fn logged(n: u32, op: &str, payload: Value, hm: &str) -> Value {
    json!({
        "id": format!("0193bbbb-0000-7000-8000-{n:012}"),
        "entity": "task", "entity_id": TID, "op": op,
        "payload": payload, "ts": at(hm), "actor": "user",
    })
}

/// The `add` both machines share.
fn added() -> Value {
    logged(1, "add", json!({ "title": "shared" }), "08:00")
}

fn started(n: u32, hm: &str) -> Value {
    logged(n, "start", json!({ "interval_started": at(hm) }), hm)
}

/// One copy of the task row, `fields` laid over a pending default.
fn crafted_row(fields: Value) -> Value {
    let mut row = json!({
        "id": TID, "short_id": 1, "title": "shared", "status": "pending",
        "created": at("08:00"), "modified": at("08:00"),
    });
    for (k, v) in fields.as_object().expect("fields") {
        row[k] = v.clone();
    }
    row
}

/// A store holding exactly this copy and this log.
fn machine(row: &Value, events: &[Value]) -> Engine {
    let e = Engine::open_in_memory().expect("open");
    e.store_import(&json!({ "tasks": [row], "events": events }))
        .expect("seed the machine");
    e
}

/// Merge the other machine's copy and log into `e`, then read the row.
fn merged_with(e: &Engine, row: &Value, events: &[Value]) -> Value {
    e.store_import(&json!({ "merge": true, "tasks": [row], "events": events }))
        .expect("merge");
    exported_row(e, TID)
}

/// Both directions of one merge: A absorbing B, and B absorbing A.
fn both_ways(a: (&Value, &[Value]), b: (&Value, &[Value])) -> (Value, Value) {
    let into_a = merged_with(&machine(a.0, a.1), b.0, b.1);
    let into_b = merged_with(&machine(b.0, b.1), a.0, a.1);
    (into_a, into_b)
}

/// An instant to the second, for the skewed histories below.
fn at_s(hms: &str) -> String {
    format!("2099-01-01T{hms}Z")
}

/// Task event number `n` at the exact instant `hms`.
fn logged_s(n: u32, op: &str, payload: Value, hms: &str) -> Value {
    json!({
        "id": format!("0193bbbb-0000-7000-8000-{n:012}"),
        "entity": "task", "entity_id": TID, "op": op,
        "payload": payload, "ts": at_s(hms), "actor": "user",
    })
}
