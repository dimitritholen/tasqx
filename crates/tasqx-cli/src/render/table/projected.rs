//! The table of `list --fields`: the fields asked for, in that order (D386).
//!
//! `task_row` reads a whole task and spells a missing key as its default, which
//! on a projected row is a false value: urgency `0.0`, "no priority". So this
//! table reads the keys that were asked for and no other.

use jiff::Timestamp;
use serde_json::Value;
use tasqx_core::datetime::duration_secs;
use tasqx_core::markdown::dur_compact;

use crate::columns::{self, Column};
use crate::render::table::cells::{cell, join_cells};
use crate::render::table::dates::{due_cell, field_ts, stamp_cell};
use crate::render::table::list::{shown_and_total, task_table_filtered};
use crate::render::table::summary::count_words;
use crate::render::{prose, rpad, san, summary_line, token_figures, width};
use crate::theme::Ctx;

/// What a cell says when the task has no value for the field.
const NONE: &str = "-";

/// A cut title or name still identifies its task at these widths. No other
/// column is cut: half a date or number reads as another one.
const MIN_TITLE: usize = 20;
const MIN_NAME: usize = 8;

/// [`task_table_filtered`] for a `task.list` answer cut down to `fields`.
pub(crate) fn projected_table(
    ctx: &Ctx,
    result: &Value,
    now: Timestamp,
    filter: &str,
    fields: &[String],
) -> String {
    let tasks = match result["tasks"].as_array() {
        Some(tasks) if !tasks.is_empty() => tasks,
        _ => return task_table_filtered(ctx, result, now, Some(filter)),
    };
    let mut asked: Vec<&str> = Vec::new();
    for field in fields {
        if !asked.contains(&field.as_str()) {
            asked.push(field);
        }
    }
    let rows: Vec<Vec<String>> = tasks
        .iter()
        .map(|t| asked.iter().map(|f| field_text(t, f, now)).collect())
        .collect();
    let widths = fitted(&asked, &rows, ctx.cols);

    let (shown, total) = shown_and_total(result, tasks.len());
    let count = vec![("card.strong", count_words(shown, total))];
    let mut lines = vec![summary_line(ctx, Some(filter), count), String::new()];
    if widths.iter().any(|w| *w > 0) {
        let labels: Vec<String> = asked.iter().map(|f| label(f)).collect();
        lines.push(ctx.paint("table.label", &line(ctx, &asked, &widths, &labels, false)));
        lines.extend(rows.iter().map(|r| line(ctx, &asked, &widths, r, true)));
        lines.push(String::new());
    }
    let note = dropped_note(ctx, &asked, &widths);
    if note.is_empty() {
        lines.join("\n")
    } else {
        lines.join("\n") + "\n" + &note
    }
}

/// The columns' widths; `0` for one the terminal has no room for.
fn fitted(asked: &[&str], rows: &[Vec<String>], budget: usize) -> Vec<usize> {
    let column = |keep: bool, i: usize, field: &str| {
        let cells = rows.iter().map(|r| width(&r[i]));
        let w = cells.max().unwrap_or(0).max(width(&label(field)));
        let floor = match field {
            "title" => w.min(MIN_TITLE),
            "project" | "tags" => w.min(MIN_NAME),
            _ => w,
        };
        if floor > budget {
            // Absent from the start: `fit` drops from the right, so it would
            // take the columns that do fit before this one.
            Column::fixed(0)
        } else if keep && matches!(field, "short_id" | "title") {
            Column::shrinks(w, floor)
        } else {
            Column::drops(w, floor)
        }
    };
    let fit = |keep: bool| {
        let all = asked.iter().enumerate();
        let columns: Vec<Column> = all.map(|(i, f)| column(keep, i, f)).collect();
        columns::fit(&columns, budget)
    };
    // A row is known by its id and title: they go only when that is not enough.
    let widths = fit(true);
    if columns::total(&widths) <= budget {
        widths
    } else {
        fit(false)
    }
}

/// One line of the table: the labels, or a task's cells `painted` by field.
fn line(ctx: &Ctx, asked: &[&str], widths: &[usize], cells: &[String], painted: bool) -> String {
    let drawn = asked
        .iter()
        .zip(widths)
        .zip(cells)
        .filter(|((_, w), _)| **w > 0);
    join_cells(
        drawn
            .map(|((field, w), text)| {
                let role = if painted { role(field, text) } else { None };
                let number = matches!(*field, "short_id" | "urgency" | "budget_tokens" | "_rev");
                let text = if number { rpad(text, *w) } else { text.clone() };
                cell(ctx, role, &text, *w)
            })
            .collect(),
    )
}

fn role(field: &str, text: &str) -> Option<&'static str> {
    match (field, text) {
        (_, NONE) => Some("muted"),
        ("priority", "H") => Some("priority.H"),
        ("priority", "M") => Some("priority.M"),
        ("priority", "L") => Some("priority.L"),
        ("project", _) => Some("project"),
        ("tags", _) => Some("tag"),
        _ => None,
    }
}

/// `list`'s own word for the column, or the field's name.
fn label(field: &str) -> String {
    match field {
        "short_id" => "ID".to_string(),
        "id" => "UUID".to_string(),
        "title" => "TASK".to_string(),
        "urgency" => "URG".to_string(),
        _ => field
            .trim_start_matches('_')
            .replace('_', " ")
            .to_uppercase(),
    }
}

/// The field of one task as its cell says it.
fn field_text(t: &Value, field: &str, now: Timestamp) -> String {
    let text = match (field, &t[field]) {
        ("due" | "scheduled" | "wait" | "remind", Value::String(raw)) => {
            field_ts(t, field).map_or_else(|| san(raw), |at| due_cell(at, now))
        }
        ("estimate" | "tracked", Value::String(raw)) => {
            duration_secs(raw).map_or_else(|| san(raw), dur_compact)
        }
        (
            "created" | "modified" | "completed" | "active_since" | "claim_expires"
            | "stalled_since",
            Value::String(raw),
        ) => field_ts(t, field).map_or_else(|| san(raw), |at| stamp_cell(at, now)),
        (_, Value::String(raw)) => san(raw),
        ("urgency", Value::Number(n)) => format!("{:.1}", n.as_f64().unwrap_or_default()),
        (_, Value::Bool(yes)) => if *yes { "yes" } else { "no" }.to_string(),
        (_, Value::Array(items)) => items.iter().map(item).collect::<Vec<_>>().join(" "),
        // `tokens` is the one field that is an object.
        (_, Value::Object(sums)) => {
            token_figures(|k| sums.get(k).and_then(Value::as_u64).unwrap_or(0))
        }
        (_, Value::Null) => String::new(),
        (_, Value::Number(n)) => n.to_string(),
    };
    if text.trim().is_empty() {
        NONE.to_string()
    } else {
        text
    }
}

/// One entry of a list: a tag, or the number of a task.
fn item(v: &Value) -> String {
    v.as_str()
        .map_or_else(|| format!("#{v}"), |tag| san(&format!("+{tag}")))
}

/// Which fields the terminal had no room for; empty when it had room.
fn dropped_note(ctx: &Ctx, asked: &[&str], widths: &[usize]) -> String {
    let dropped: Vec<String> = asked
        .iter()
        .zip(widths)
        .filter(|(_, w)| **w == 0)
        .map(|(field, _)| format!("`{field}`"))
        .collect();
    if dropped.is_empty() {
        return String::new();
    }
    let note = format!(
        "No room for {} in {} columns. Ask for fewer fields, or add --json.",
        dropped.join(", "),
        ctx.cols
    );
    prose(ctx, Some("warn"), &note, "")
}

#[cfg(test)]
mod tests;
