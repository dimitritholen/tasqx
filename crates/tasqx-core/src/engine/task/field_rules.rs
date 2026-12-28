//! The rules `task.add` and `task.modify` hold a task's fields to.

use super::*;
use crate::datetime::local_day::{clock::date_said, clock_instant};

/// #141: `wait`/`scheduled` set later than `due` hides a task past its own
/// deadline — every default surface (`@working`, `next`, `pick`) excludes
/// `backlog`, so a task that only leaves `backlog` after its own `due` has
/// passed is invisible until it is already overdue, with no signal anywhere.
/// Called with the EFFECTIVE (post-merge) values, so `task.add` and
/// `task.modify` share one rule regardless of which fields a given call
/// actually named.
///
/// Strict `>` only: `wait`/`scheduled` equal to `due` still releases the task
/// before it is overdue, not after, so that boundary is left alone.
pub(super) fn check_dates_not_inverted(
    due: Option<&str>,
    scheduled: Option<&str>,
    wait: Option<&str>,
) -> Result<(), ApiError> {
    let Some(due_ts) = due.and_then(parse_ts).map(clock_instant) else {
        return Ok(());
    };
    for (field, val) in [("wait", wait), ("scheduled", scheduled)] {
        if let Some(v) = val {
            if parse_ts(v).is_some_and(|at| clock_instant(at) > due_ts) {
                return Err(ApiError::bad_request(format!(
                    "{field} ({}) is after due ({}) — the task would be hidden \
                     until after its own deadline",
                    date_said(v),
                    date_said(due.expect("due_ts came from this same Option"))
                )));
            }
        }
    }
    Ok(())
}

/// #142: a `due`-anchored offset `remind` (`-1h`, `+15m`, …) on a task with no
/// `due` has nothing to anchor to and can never fire — worse than not setting
/// one at all, because the caller believes they are covered. An ABSOLUTE
/// remind (a resolved instant) needs no anchor and is unaffected. Called with
/// the EFFECTIVE (post-merge) `remind`/`due`, so `task.modify` catches this
/// whichever field the caller changed — setting an offset remind with no
/// `due`, or clearing `due` out from under an existing offset remind.
pub(super) fn check_remind_has_anchor(
    remind: Option<&str>,
    due: Option<&str>,
) -> Result<(), ApiError> {
    if due.is_some() {
        return Ok(());
    }
    let Some(r) = remind else { return Ok(()) };
    if matches!(remind::parse_spec(r), Some(remind::Remind::Offset(_))) {
        return Err(ApiError::bad_request(format!(
            "remind:{r} is measured from `due`, and this task has none — \
             set due:, or give remind: an absolute date"
        )));
    }
    Ok(())
}

/// #621 (D169): this door stores a title verbatim and parses none of the CLI's
/// inline sugar, so a title carrying `+bug due:friday` gets an additive
/// `warnings` entry naming those words. Absent, not empty, when there are none
/// — the `spawned`/`tokens_hint` convention for a conditional key.
pub(super) fn with_title_warning(out: &mut Value, title: &str) {
    if let Some(w) = crate::sugar::title_sugar_warning(title) {
        out["warnings"] = json!([w]);
    }
}

/// `task.modify`'s answer to a new title: the one it replaced, so a slip can be
/// seen and typed back (D384), and the warning `task.add` gives.
pub(super) fn with_title_change(out: &mut Value, previous: &str) {
    let Some(title) = out["set"]["title"].as_str().map(str::to_string) else {
        return;
    };
    out["previous_title"] = json!(previous);
    with_title_warning(out, &title);
}
