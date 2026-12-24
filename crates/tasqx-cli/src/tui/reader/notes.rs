//! The task's annotations: the latest first, the others further down.

use jiff::Timestamp;
use serde_json::Value;
use tasqx_core::markdown::TimeFormat;

use super::body::Body;
use super::facts::short_instant;
use crate::render::{instant_value, DetailField, DetailRow, InstantKind};
use crate::theme::Ctx;
use crate::tui::memory;

/// One annotation: when it was written, in words, and what it says.
pub(super) struct Note<'a> {
    when: String,
    body: &'a str,
}

/// The task's annotations, oldest first, as the store keeps them. The bodies
/// come from the shared walk, which has sanitised them.
pub(super) fn of<'a>(
    task: &Value,
    rows: &'a [DetailRow],
    ctx: &Ctx,
    now: Timestamp,
) -> Vec<Note<'a>> {
    let created = task["annotations"].as_array().map(Vec::as_slice);
    rows.iter()
        .filter(|r| matches!(r.field, DetailField::Annotation))
        .zip(created.unwrap_or_default())
        .map(|(row, a)| Note {
            when: written(ctx, a["created"].as_str().unwrap_or_default(), now),
            body: row.value.trim_end(),
        })
        .collect()
}

/// When a note was written, its clock marked as UTC (D132): it stands apart
/// from the deadline, so neither can lend the other its mark.
fn written(ctx: &Ctx, at: &str, now: Timestamp) -> String {
    let value = instant_value(ctx, InstantKind::Stamp, at, now);
    let short = short_instant(&value);
    if short.contains(':') && ctx.time_format != TimeFormat::Iso {
        format!("{short} UTC")
    } else {
        short.to_string()
    }
}

/// What was written last.
pub(super) fn latest(body: &mut Body, notes: &[Note]) {
    if let Some(note) = notes.last() {
        one(body, "Latest annotation", note);
    }
}

/// Every other annotation, newest first, under the number the CLI takes for it.
pub(super) fn earlier(body: &mut Body, notes: &[Note]) {
    let Some((_, older)) = notes.split_last() else {
        return;
    };
    for (i, note) in older.iter().enumerate().rev() {
        one(body, &format!("Annotation {}", i + 1), note);
    }
}

fn one(body: &mut Body, heading: &str, note: &Note) {
    let paper = body.paper;
    body.heading(heading, &note.when);
    for line in memory::body::doc_lines(note.body, body.width, paper.caps.unicode) {
        body.push(memory::draw::doc_spans(&line, &|role| paper.style(role)));
    }
}
