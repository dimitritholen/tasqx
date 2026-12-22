//! The task's facts: the line that decides, the checks, and the rest.

use ratatui::style::Style;
use ratatui::text::Span;
use serde_json::Value;

use super::body::Body;
use crate::render::{blocker_names, rail_role, status_is_unrecognized, DetailField, DetailRow};
use crate::tui::task_row::{cells, late};

/// The facts on the first lines, and so nowhere else.
const DECIDES: [&str; 6] = ["status", "claimed", "project", "due", "estimate", "blocked"];

/// What the store keeps about the row rather than about the work.
const RECORD: [&str; 4] = ["created", "modified", "rev", "tokens"];

/// Which of the remaining facts a table names.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Which {
    Work,
    Record,
}

/// The value of the row labelled `label`, when the task has it.
fn value<'a>(rows: &'a [DetailRow], label: &str) -> Option<&'a str> {
    rows.iter()
        .find(|r| r.label == label)
        .map(|r| r.value.as_str())
}

/// An instant without the words the line it stands on already says: the
/// elapsed half (`(in 5 hours)`), and `today` before a clock.
pub(super) fn short_instant(value: &str) -> &str {
    let day = value.split(" (").next().unwrap_or(value);
    match day.strip_prefix("today ") {
        Some(clock) if clock.contains(':') => clock,
        _ => day,
    }
}

/// `value` with the instant behind `word` in [`short_instant`]'s spelling, and
/// `word` as this terminal can draw it. The last `word` is the row's own; one
/// before it is part of a name.
fn short_tail(value: &str, word: &str, body: &Body) -> String {
    match value.rsplit_once(word) {
        Some((head, at)) => marked(&format!("{head}{word}{}", short_instant(at)), word, body),
        None => value.to_string(),
    }
}

/// The mark between a row's own words, as this terminal can draw it.
fn dot(body: &Body) -> &'static str {
    if body.paper.caps.unicode {
        " · "
    } else {
        " - "
    }
}

/// `value` with the row's own mark, the last one spelled `with`, as this
/// terminal can draw it. The same mark before it, in a name or in a status
/// tasqx does not know, was typed by a person and stays (task #262).
fn marked(value: &str, with: &str, body: &Body) -> String {
    match value.rsplit_once(with) {
        Some((head, tail)) if !body.paper.caps.unicode => {
            let with = with.replace(['·', '—'], "-");
            format!("{head}{with}{tail}")
        }
        _ => value.to_string(),
    }
}

/// `Pending  /  harbor  /  due 17:00 UTC  /  2h estimate`, and what blocks the
/// task under it.
pub(super) fn summary(body: &mut Body, task: &Value, rows: &[DetailRow]) {
    let style = |role: &str| body.paper.style(role);
    let plain = Style::default();
    let mut units: Vec<(String, Style)> = Vec::new();
    if let Some(status) = value(rows, "status") {
        let role = match rail_role(task) {
            "warn" => style("warn"),
            "timer.active" => style("timer.active"),
            _ => plain,
        };
        let text = if status_is_unrecognized(task) {
            marked(status, "(unrecognized — ", body)
        } else {
            capitalised(&short_tail(status, " · since ", body))
        };
        units.push((text, role));
    }
    if let Some(by) = value(rows, "claimed") {
        let by = short_tail(by, " · until ", body);
        units.push((format!("claimed by {by}"), plain));
    }
    if let Some(project) = value(rows, "project") {
        units.push((crate::render::san(project), style("project")));
    }
    if let Some(due) = value(rows, "due") {
        let role = if late(task, body.paper.now) {
            style("overdue")
        } else {
            plain
        };
        units.push((format!("due {}", short_instant(due)), role));
    }
    if let Some(estimate) = value(rows, "estimate") {
        units.push((format!("{estimate} estimate"), plain));
    }
    flow(body, units);
    if value(rows, "blocked").is_some() {
        let danger = body.paper.style("danger");
        let by = blocker_names(task, dot(body));
        body.hang(Vec::new(), &format!("Blocked by {by}"), danger);
    }
}

fn capitalised(s: &str) -> String {
    let mut chars = s.chars();
    chars.next().map_or_else(String::new, |c| {
        c.to_uppercase().chain(chars).collect::<String>()
    })
}

/// Units on as few lines as hold them whole.
fn flow(body: &mut Body, units: Vec<(String, Style)>) {
    const SEP: &str = "  /  ";
    let muted = body.paper.style("muted");
    let (mut line, mut used): (Vec<Span<'static>>, usize) = (Vec::new(), 0);
    for (text, style) in units {
        let w = cells(&text);
        if used > 0 && used + SEP.len() + w > body.width {
            body.push(std::mem::take(&mut line));
            used = 0;
        }
        if w > body.width {
            body.hang(Vec::new(), &text, style);
            continue;
        }
        if used > 0 {
            line.push(Span::styled(SEP, muted));
            used += SEP.len();
        }
        line.push(Span::styled(text, style));
        used += w;
    }
    if !line.is_empty() {
        body.push(line);
    }
}

/// The acceptance checks, numbered as `check set` takes them, each with its
/// evidence under it.
pub(super) fn checks(body: &mut Body, rows: &[DetailRow]) {
    let checks: Vec<&DetailRow> = rows
        .iter()
        .filter(|r| matches!(r.field, DetailField::Check))
        .collect();
    let numbered = |r: &&&DetailRow| !r.label.trim().is_empty();
    let total = checks.iter().filter(numbered).count();
    if total == 0 {
        return;
    }
    let passed = checks.iter().filter(|r| r.label == "[x]").count();
    let muted = body.paper.style("muted");
    body.heading("Checks", &format!("{passed} of {total} passed"));
    let digits = total.to_string().len();
    let mut n = 0;
    for row in checks {
        if row.label.trim().is_empty() {
            body.hang(vec![Span::raw(" ".repeat(digits + 5))], &row.value, muted);
            continue;
        }
        n += 1;
        let mark = match row.label {
            "[!]" => body.paper.style("warn"),
            _ => Style::default(),
        };
        let lead = vec![
            Span::styled(format!("{n:>digits$} "), muted),
            Span::styled(format!("{} ", row.label), mark),
        ];
        body.hang(lead, &row.value, Style::default());
    }
}

/// The facts [`summary`] does not name, one `label  value` line each.
pub(super) fn table(body: &mut Body, rows: &[DetailRow], which: Which) {
    let listed = |r: &&DetailRow| {
        let record = RECORD.contains(&r.label);
        !DECIDES.contains(&r.label)
            && !matches!(r.field, DetailField::Check | DetailField::Annotation)
            && record == (which == Which::Record)
    };
    let facts: Vec<&DetailRow> = rows.iter().filter(listed).collect();
    let Some(wide) = facts.iter().map(|r| r.label.len()).max() else {
        return;
    };
    body.part();
    let (label, muted) = (body.paper.style("table.label"), body.paper.style("muted"));
    for row in facts {
        let style = match row.field {
            DetailField::Tags => body.paper.style("tag"),
            _ if which == Which::Record => muted,
            _ => Style::default(),
        };
        let name = row.label.replace('_', " ");
        let lead = vec![Span::styled(format!("{name:<wide$}  "), label)];
        let value = match row.label {
            "budget" => marked(&row.value, " — ", body),
            "git" => marked(&row.value, " · ", body),
            _ => row.value.clone(),
        };
        body.hang(lead, &value, style);
    }
}
