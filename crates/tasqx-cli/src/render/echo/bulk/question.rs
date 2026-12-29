//! The question before a filter or a range changes its tasks (D393).

use jiff::Timestamp;
use serde_json::Value;

use super::{listed, muted_line, new_values, packed, tasks, tasks_of, Told, INDENT};
use crate::render::echo::fact::Fact;
use crate::theme::Ctx;
use crate::verbs::Found;

/// The tasks as they are, what is left out, the new values, and the question.
/// Its last line has the count, so that is on the screen however many there are.
/// `tried` is the answer of the same changes that were taken back.
pub(crate) fn question(
    ctx: &Ctx,
    tried: &Value,
    changes: &[(&str, Value)],
    found: &Found,
    now: Timestamp,
) -> String {
    let mut out = listed(ctx, tried, changes, (found.first(), Told::Before), now);
    let unused = match found.unused {
        1 => "number without a task",
        _ => "numbers without a task",
    };
    let left_out = [
        (found.closed, "not open, left as they are"),
        (found.unused, unused),
        (found.undated, "without a due date, left as they are"),
    ];
    for (count, what) in left_out {
        if count > 0 {
            out.push_str(&muted_line(ctx, &format!("{count} {what}")));
        }
    }
    let new = new_values(ctx, tried, changes, now);
    if !new.is_empty() {
        let mut facts = vec![Fact::role(ctx, "muted", "new")];
        facts.extend(new);
        out.push_str(&format!("{}{}", " ".repeat(INDENT), packed(ctx, facts)));
    }
    let verb = match changes.first().map(|(method, _)| *method) {
        Some("task.done") => "Finish",
        Some("task.cancel") => "Cancel",
        _ => "Change",
    };
    let count = tasks(tasks_of(tried).len());
    format!("{out}{verb} {count}? [y/N] ")
}

#[cfg(test)]
mod tests;
