//! A task's status as a detail view names and colours it.

use serde_json::Value;

use crate::render::s;
use crate::theme::Ctx;

/// True when the core flagged this task's `status` as text it could not
/// recognize. Reads the explicit boolean rather than re-parsing the string, so
/// one answer comes from the core and the CLI does not grow a second opinion.
pub(crate) fn status_is_unrecognized(t: &Value) -> bool {
    t.get("status_unrecognized")
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

/// Full task detail (task.get): fields plus tags, deps, annotations, blocked.
/// The status cell both detail layouts print: the plain string, unless the
/// wire sent a status this build cannot parse — then say so, and say what the
/// real ones are. The list of real ones is derived, never retyped:
/// `Status::ALL` is the canonical list. One helper, because the card layout
/// (D76) renders the same fact and two copies of the unrecognized branch is
/// how they would drift apart.
///
/// `now` is a parameter rather than a `Timestamp::now()` call inside — the same
/// reason [`task_table`] takes one: relative rendering (`detail.time_format`)
/// must be reproducible and testable, not a hidden clock.
pub(crate) fn status_cell(ctx: &Ctx, result: &Value) -> String {
    if status_is_unrecognized(result) {
        ctx.paint(
            "warn",
            &format!(
                "{}  (unrecognized — not one of {})",
                s(result, "status"),
                tasqx_core::types::Status::ALL
                    .map(tasqx_core::types::Status::as_str)
                    .join(", ")
            ),
        )
    } else {
        s(result, "status")
    }
}

/// The rail's one decision: which role colors the edge. Blocked outranks
/// every status (it is the fact that stops the reader working), an
/// unrecognized status is the warning it is everywhere else, `active` gets
/// the timer's green, `pending` the theme accent, and the parked or closed
/// states recede into muted.
pub(crate) fn rail_role(result: &Value) -> &'static str {
    if result
        .get("blocked")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        return "danger";
    }
    if status_is_unrecognized(result) {
        return "warn";
    }
    match s(result, "status").as_str() {
        "active" => "timer.active",
        "pending" => "accent",
        _ => "muted",
    }
}

#[cfg(test)]
mod tests;
