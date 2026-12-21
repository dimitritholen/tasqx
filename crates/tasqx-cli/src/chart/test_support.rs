//! Events and members the chart tests are built from.

use jiff::civil::Date;
use serde_json::{json, Value};

use crate::chart::burndown::burndown;
use crate::chart::members::Member;

pub(super) fn ev(op: &str, ts: &str, id: &str) -> Value {
    json!({ "op": op, "ts": ts, "entity": "task", "entity_id": id })
}

pub(super) fn result(evs: Vec<Value>) -> Value {
    json!({ "count": evs.len(), "events": evs })
}

// Anchor all tests on a fixed Monday so ISO weeks are deterministic.
// 2026-07-13 is a Monday (ISO week 29 of 2026).
pub(super) fn anchor() -> Date {
    Date::constant(2026, 7, 13)
}

/// A member born on `created`, open now or not.
///
/// Both facts are the caller's, not the event log's — which is the whole
/// point of the backwards reconstruction. A test that only listed ids could
/// not express "this task is done now", and that is exactly the fact the
/// forwards version had to guess at and got wrong.
pub(super) fn member(id: &str, created: (i16, i8, i8), open_now: bool) -> Member {
    // Every existing burndown fixture only ever cared about open/closed,
    // never about "done" vs "cancelled" specifically, so a closed member
    // defaults to "done" here — the common case — and the heatmap/
    // throughput tests that DO care use `member_status` instead.
    member_status(id, created, if open_now { "pending" } else { "done" })
}

/// A member with an explicit status string, for the tests that need to
/// tell "done" apart from "cancelled" (#164) rather than merely open vs
/// closed.
pub(super) fn member_status(id: &str, created: (i16, i8, i8), status: &str) -> Member {
    Member {
        id: id.to_string(),
        created: Date::constant(created.0, created.1, created.2),
        open_now: crate::render::status_is_open(status),
        status: status.to_string(),
        done_on: None,
    }
}

/// Collect a burndown into a date→remaining map, so a case can assert the
/// days it cares about by name.
pub(super) fn series_by_date(
    evs: Vec<Value>,
    members: &[Member],
    days: usize,
) -> std::collections::HashMap<Date, u32> {
    burndown(&result(evs), members, days, anchor())
        .iter()
        .map(|p| (p.date, p.remaining))
        .collect()
}
