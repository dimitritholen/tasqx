//! What a `task.modify` did to a task's tracked time, and what its undo takes
//! back (D389).

use std::collections::HashSet;

use jiff::Timestamp;

use super::LoggedEvent;
use crate::datetime::{duration_secs, parse_duration, parse_ts};

/// The total that `modify tracked:` set, or `None` for an event that set none or
/// is one of `undone`. A total wipes what was counted before it, so nothing its
/// undo could add would bring that back: it must not be set at all.
pub(super) fn reset_to(ev: &LoggedEvent, undone: &HashSet<String>) -> Option<i64> {
    if ev.op != "modify" || undone.contains(&ev.id) {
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

/// The instant from which an `undo` made the clock run again.
pub(super) fn interval_reopened(undo: &LoggedEvent) -> Option<Timestamp> {
    let restored = &undo.payload["restored"];
    let since = match undo.payload["reverted_op"].as_str() {
        Some("modify") => &restored["fields"]["active_since"],
        _ => &restored["interval_started"],
    };
    since.as_str().and_then(parse_ts)
}

/// The ids of the `modify` events that an `undo` took back. They stay in the
/// log that is counted: when they were written still says that their store was
/// at work then.
pub(super) fn undone(log: &[&LoggedEvent]) -> HashSet<String> {
    log.iter()
        .filter(|e| e.op == "undo" && e.payload["reverted_op"] == "modify")
        .filter_map(|e| e.payload["reverted"].as_str().map(str::to_string))
        .collect()
}
