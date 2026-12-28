//! What a `task.modify` did to a task's tracked time, and what its undo takes
//! back (D389).

use std::collections::HashSet;

use jiff::Timestamp;

use super::LoggedEvent;
use crate::datetime::{duration_secs, parse_duration, parse_ts};

/// The total that `modify tracked:` set, or `None` for an event that set none.
pub(super) fn reset_to(ev: &LoggedEvent) -> Option<i64> {
    if ev.op != "modify" {
        return None;
    }
    let set = ev.payload.get("tracked")?.as_str();
    let secs = set
        .and_then(|s| parse_duration(s).ok())
        .and_then(|iso| duration_secs(&iso));
    Some(secs.unwrap_or(0))
}

/// The instant at which the interval that `ev` names was opened. A `modify` that
/// cancelled a running task has it with the values it replaced.
pub(super) fn interval_opened(ev: &LoggedEvent) -> Option<Timestamp> {
    let named = match ev.op.as_str() {
        "modify" => &ev.payload["before"]["active_since"],
        _ => &ev.payload["interval_started"],
    };
    named.as_str().and_then(parse_ts)
}

/// Leave out every `modify` that an `undo` took back. A total it set wiped what
/// was counted before it, so nothing the undo could add would bring that back:
/// the count has to run as if the `modify` was never there.
pub(super) fn drop_undone(log: &mut Vec<&LoggedEvent>) {
    let undone: HashSet<&str> = log
        .iter()
        .filter(|e| e.op == "undo" && e.payload["reverted_op"] == "modify")
        .filter_map(|e| e.payload["reverted"].as_str())
        .collect();
    log.retain(|e| !undone.contains(e.id.as_str()));
}
