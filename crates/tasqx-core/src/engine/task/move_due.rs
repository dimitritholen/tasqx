//! `move_due` in the `set` of `task.modify`: the due date, moved from where it is.

use super::*;
use crate::datetime::moved_by;

type Set = serde_json::Map<String, Value>;

/// What is wrong with it on every task, seen before the lock.
pub(super) fn check_move_due(set: &Set) -> Result<(), ApiError> {
    let Some(by) = set.get("move_due") else {
        return Ok(());
    };
    if set.contains_key("due") {
        return Err(ApiError::bad_request(
            "a due date is set or cleared with `due`, or moved with `move_due`, not both",
        ));
    }
    let known = by
        .as_str()
        .and_then(|by| moved_by(Timestamp::UNIX_EPOCH, by));
    known.map(|_| ()).ok_or_else(|| {
        ApiError::bad_request(format!(
            "{by} does not move a due date — give days, weeks, months or years, as 3d, 1w, -2mo \
             or 1y"
        ))
    })
}

/// `set` with the date it comes to on `task`. The event then holds that date and
/// not the offset, so nothing that reads the event back can move it again.
pub(super) fn with_moved_due(mut set: Set, task: &Task) -> Result<Set, ApiError> {
    let Some(by) = set.remove("move_due") else {
        return Ok(set);
    };
    let due = task.due.as_deref().and_then(parse_ts);
    let due = due.ok_or_else(|| {
        ApiError::bad_request(format!("#{} has no due date to move", task.short_id))
    })?;
    let moved = by.as_str().and_then(|by| moved_by(due, by));
    let moved = moved
        .ok_or_else(|| ApiError::bad_request(format!("{by} moves the due date out of range")))?;
    set.insert("due".into(), json!(moved.to_string()));
    Ok(set)
}
