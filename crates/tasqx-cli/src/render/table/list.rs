//! The table itself, and the footer of one that was cut.

use jiff::Timestamp;
use serde_json::Value;

use crate::render::prose;
use crate::render::table::cols::{TaskCols, TaskRow};
use crate::render::table::empty::{onboarding_hint, store_is_empty};
use crate::render::table::health::store_health_notes;
use crate::render::table::row::{header_line, row_line, task_row};
use crate::render::table::summary::{table_summary, Summary};
use crate::theme::Ctx;

/// Where the next page starts when the engine cut this `task.list` answer at
/// its `limit` (D110), `None` for a complete one.
fn cut_at(result: &Value) -> Option<u64> {
    result.get("next_offset").and_then(Value::as_u64)
}

/// How many tasks the answer holds, and of how many when it was cut.
pub(super) fn shown_and_total(result: &Value, rows: usize) -> (i64, i64) {
    let count = result["count"].as_i64().unwrap_or(rows as i64);
    let total = cut_at(result).and_then(|_| result["total"].as_i64());
    (count, total.unwrap_or(count))
}

/// `word` as one shell word: bare when it is plainly safe, else single-quoted.
pub(crate) fn shell_word(word: &str) -> String {
    if !word.is_empty()
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "@:._+-/,=".contains(c))
    {
        word.to_string()
    } else {
        format!("'{}'", word.replace('\'', "'\\''"))
    }
}

/// The line under a cut `list` (#1126): how many more matched and the flags
/// that reach them. Empty for a complete answer, so an uncut list is
/// byte-for-byte what it was. `sort` rides along because `--offset` pages the
/// order the rows were sorted in, and a footer that dropped it would hand over
/// the wrong second page; `fields`, so that page has the same columns.
pub fn cut_footer(
    ctx: &Ctx,
    result: &Value,
    filter: Option<&str>,
    sort: &[String],
    fields: &[String],
) -> String {
    let Some(next) = cut_at(result) else {
        return String::new();
    };
    let total = result.get("total").and_then(Value::as_u64).unwrap_or(next);
    let mut cmd = String::from("tasqx list");
    if let Some(f) = filter {
        cmd.push(' ');
        cmd.push_str(&shell_word(f));
    }
    if !sort.is_empty() && sort != ["-urgency"] {
        cmd.push_str(&format!(" --sort {}", shell_word(&sort.join(","))));
    }
    if !fields.is_empty() {
        cmd.push_str(&format!(" --fields {}", shell_word(&fields.join(","))));
    }
    let all = total.min(tasqx_core::engine::task::MAX_TASK_LIST_LIMIT);
    prose(
        ctx,
        Some("muted"),
        &format!(
            "{} more match. Next page: {cmd} --offset {next} · all of them: --limit {all}",
            total.saturating_sub(next)
        ),
        "",
    )
}

/// Render a `task.list` result as an aligned, themed table.
///
/// `now` is a parameter and never the system clock — the rule this module
/// already states at `agenda_select`, adopted here late: an internal read
/// made the overdue highlight untestable at the day boundary.
pub fn task_table(ctx: &Ctx, result: &Value, now: Timestamp) -> String {
    task_table_filtered(ctx, result, now, None)
}

/// [`task_table`], plus the filter DSL that produced `result` — echoed on an
/// empty result so "no pending tasks" and "this filter excludes everything"
/// (which look identical from outside) get different answers. Finding #4
/// (audit-2026-09): D55 wrote this argument for `pick`'s empty-set line
/// (DESIGN.md:1554) and it was never applied to the plain-list verb everyone
/// runs far more often. `None` (every other caller) keeps the original
/// unconditional "No tasks." — those callers have no single filter string to
/// name (the dashboard's `@working` repaint, the HTML report's grouped
/// tables).
pub fn task_table_filtered(
    ctx: &Ctx,
    result: &Value,
    now: Timestamp,
    filter: Option<&str>,
) -> String {
    let empty = Vec::new();
    let tasks = result
        .get("tasks")
        .and_then(Value::as_array)
        .unwrap_or(&empty);
    if tasks.is_empty() {
        // #229 item 1: matches `report`'s phrasing for the same situation —
        // an empty result set from a read verb — rather than the CLI naming
        // the same outcome two different ways depending which verb answered.
        // A genuinely empty store gets the onboarding hint regardless of
        // whether a filter was named; a filter that matched nothing on a
        // non-empty store gets to see the filter it excluded everything with.
        return if store_is_empty(result) {
            onboarding_hint(ctx)
        } else {
            match filter {
                Some(f) => format!("No tasks match `{f}`.\n"),
                None => "No matching tasks.\n".to_string(),
            }
        };
    }

    let refs: Vec<&Value> = tasks.iter().collect();
    let rows: Vec<TaskRow> = tasks
        .iter()
        .map(|t| task_row(t, now, ctx.caps.unicode))
        .collect();
    let c = TaskCols::fit(&rows, ctx.cols, "DUE", ctx.caps.unicode);

    let (count, total) = shown_and_total(result, tasks.len());

    // Summary, blank, header — three lines of chrome where the
    // header/rule/rule/trailer shape cost four, so `serve::watch_repaint`'s
    // row budget gains one.
    let mut out = String::new();
    out.push_str(&table_summary(
        ctx,
        &Summary {
            tasks: &refs,
            rows: &rows,
            count,
            total,
            label: filter,
            now,
            day_grouped: false,
        },
    ));
    out.push('\n');
    out.push('\n');
    out.push_str(&ctx.paint("table.label", &header_line(&c, "DUE")));
    out.push('\n');

    for r in &rows {
        out.push_str(&row_line(ctx, &c, r));
        out.push('\n');
    }

    // Set off by a blank line. These are sentences carrying a command to
    // paste, not more rows, and the table no longer has a closing rule to end
    // it — without the gap the first note reads as a row whose columns broke.
    let notes = store_health_notes(tasks);
    if !notes.is_empty() {
        out.push('\n');
    }
    for note in notes {
        out.push_str(&prose(ctx, Some("warn"), &note, ""));
    }
    out
}

#[cfg(test)]
mod tests;
