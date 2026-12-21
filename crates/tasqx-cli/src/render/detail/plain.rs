//! The plain detail, for a pipe or a terminal without Unicode.

use jiff::Timestamp;
use serde_json::Value;

use crate::render::detail::card::task_detail_card;
use crate::render::detail::rows::{detail_rows, DetailField};
use crate::render::detail::values::{annotation_base, CheckNumbers};
use crate::render::s;
use crate::theme::Ctx;

pub fn task_detail(ctx: &Ctx, result: &Value, now: Timestamp) -> String {
    // The card is the interactive rendering (D76); everything below it is the
    // byte-stable plain layout every pipe, script and docs example reads.
    if ctx.caps.unicode {
        return task_detail_card(ctx, result, now);
    }
    let sid = result.get("short_id").and_then(Value::as_i64).unwrap_or(0);
    let mut out = String::new();
    out.push_str(&ctx.paint("header", &format!("#{sid}  {}", s(result, "title"))));
    out.push('\n');
    let rows = detail_rows(ctx, result, now);
    let numbers = CheckNumbers::new(&rows);
    let mut at = annotation_base(result);
    let mut check_at = 0;
    for row in rows {
        if matches!(row.field, DetailField::Annotation) {
            at += 1;
            out.push_str(&format!(
                "  {} {}\n",
                ctx.paint("muted", &format!("[{at}]")),
                row.value
            ));
            continue;
        }
        // D138: the marker carries the state, so it is painted and the
        // criterion is not — a failed check should catch the eye at the marker
        // rather than shouting its whole line.
        if matches!(row.field, DetailField::Check) {
            let role = match row.label {
                "[x]" => "ok",
                "[!]" => "danger",
                _ => "muted",
            };
            let lead = numbers.lead(row.label, &mut check_at);
            out.push_str(&format!(
                "  {lead}{} {}\n",
                ctx.paint(role, row.label),
                row.value
            ));
            continue;
        }
        // The plain layout's emphasis map over the SAME row set the card
        // renders — the facts and their conditions live in `detail_rows`.
        let cell = match row.field {
            DetailField::Project => ctx.paint("project", &row.value),
            DetailField::Remind | DetailField::Repeats => ctx.paint("accent", &row.value),
            DetailField::Blocked => ctx.paint("danger", &row.value),
            DetailField::Tags => ctx.paint("tag", &row.value),
            _ => row.value,
        };
        out.push_str(&format!("  {:<11}{cell}\n", row.label));
    }
    out
}

#[cfg(test)]
mod tests;
