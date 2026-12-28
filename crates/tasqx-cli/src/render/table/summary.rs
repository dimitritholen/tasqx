//! The line above the table that says what its rows add up to.

use jiff::Timestamp;
use serde_json::Value;
use tasqx_core::datetime::local_day::{deadline_date, local_date};
use tasqx_core::filter::overdue_at;

use crate::render::table::cols::TaskRow;
use crate::render::table::dates::field_ts;
use crate::render::table::row::is_stalled;
use crate::render::table::stalled::stalled_glyph;
use crate::render::{s, status_is_open, summary_line};
use crate::theme::Ctx;

/// `1 task` / `9 tasks`. The `N task(s)` this replaces was the reader being
/// handed a `match` the writer would not make.
pub(crate) fn plural_tasks(n: i64) -> String {
    if n == 1 {
        "1 task".to_string()
    } else {
        format!("{n} tasks")
    }
}

/// #1126: a page the engine cut says "100 of 192 tasks", not "100".
pub(super) fn count_words(count: i64, total: i64) -> String {
    if total > count {
        format!("{count} of {}", plural_tasks(total))
    } else {
        plural_tasks(count)
    }
}

/// What [`table_summary`] counts and says: the rows on screen, the store's
/// answer (`count`, and `total` when the engine cut a page), the filter or
/// horizon to echo, the clock, and whether the view groups rows by day.
#[derive(Clone, Copy)]
pub(crate) struct Summary<'a> {
    pub(crate) tasks: &'a [&'a Value],
    pub(crate) rows: &'a [TaskRow],
    pub(crate) count: i64,
    pub(crate) total: i64,
    pub(crate) label: Option<&'a str>,
    pub(crate) now: Timestamp,
    pub(crate) day_grouped: bool,
}

/// The line a table opens with: what was asked for, and what the answer holds
/// beyond its own size.
///
/// It replaces the `N task(s)` trailer, which was the least useful summary
/// available — a reader who has the rows in front of them can count them, and
/// what they cannot see at a glance is how much of the list is late, due
/// before the day is out, running, or stuck behind something else. Those four
/// are counted over the rows ON SCREEN, which is why a bounded result
/// (`--limit`) names both numbers: `count` is the
/// store's answer and stays true, and a fact counted over twenty rows must not
/// be read as a claim about forty-four.
///
/// Only non-zero facts are printed. A line that says `0 overdue · 0 blocked`
/// trains the reader to skip it, and then it is not there on the day it says
/// something.
pub(crate) fn table_summary(ctx: &Ctx, sum: &Summary) -> String {
    let Summary {
        tasks,
        rows,
        count,
        total,
        label,
        now,
        day_grouped,
    } = *sum;
    // Collected as (role, plain text) and painted at the END: the line has to
    // be MEASURED before it is emitted, and an SGR escape is not a cell.
    let mut parts: Vec<(&str, String)> = vec![("card.strong", count_words(count, total))];
    if count > rows.len() as i64 {
        parts.push(("muted", format!("{} shown", rows.len())));
    }

    let overdue = rows.iter().filter(|r| r.overdue).count();
    if overdue > 0 {
        parts.push(("overdue", format!("{overdue} overdue")));
    }

    // "Due today" is the rest of THIS day, so a row already past its deadline
    // is late rather than upcoming and is counted once, above. `due_cell`
    // spells both of them `today …`, which is the point: the cell says which
    // day, and this line says which side of now.
    let today = local_date(now);
    let due_today = tasks
        .iter()
        .filter(|t| {
            field_ts(t, "due").is_some_and(|d| {
                !overdue_at(d, now) && deadline_date(d) == today && status_is_open(&s(t, "status"))
            })
        })
        .count();
    // An agenda prints its own `Today · Thu 10 Sep` heading with the rows
    // under it, so the count is already on the screen in a form that also says
    // WHICH rows. Printing it again beside the heading that made it redundant
    // is the kind of line a reader learns to skip.
    if due_today > 0 && !day_grouped {
        parts.push(("warn", format!("{due_today} due today")));
    }

    parts.extend(clock_parts(tasks, ctx.caps.unicode));

    let blocked = tasks
        .iter()
        .filter(|t| t.get("blocked").and_then(Value::as_bool).unwrap_or(false))
        .count();
    if blocked > 0 {
        let glyph = if ctx.caps.unicode { "⊘" } else { "B" };
        parts.push(("muted", format!("{glyph} {blocked} blocked")));
    }
    summary_line(ctx, label, parts)
}

/// The running tasks, those without progress (D359) apart from the others.
///
/// Named by id, not counted. There is normally one timer, and "1 running" makes
/// the reader run a second command to learn which — the question the line
/// exists to answer. The rail glyph leads, so the mark down the left edge is
/// explained here rather than left without a key (#1124).
fn clock_parts(tasks: &[&Value], unicode: bool) -> Vec<(&'static str, String)> {
    let (stalled, running): (Vec<&Value>, Vec<&Value>) = tasks
        .iter()
        .filter(|t| s(t, "status") == "active")
        .partition(|t| is_stalled(t));
    let ids = |of: &[&Value]| {
        let ids = of.iter().map(|t| format!("#{}", t["short_id"]));
        ids.collect::<Vec<_>>().join(" ")
    };
    let mut parts = Vec::new();
    if !running.is_empty() {
        let glyph = if unicode { "▶" } else { "*" };
        parts.push(("timer.active", format!("{glyph} {} running", ids(&running))));
    }
    if !stalled.is_empty() {
        let glyph = stalled_glyph(unicode);
        parts.push(("warn", format!("{glyph} {} stalled", ids(&stalled))));
    }
    parts
}

#[cfg(test)]
mod tests;
