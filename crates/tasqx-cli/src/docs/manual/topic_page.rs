//! A topic's page: its body in four shapes, its tables, and the commands it offers.

use super::prose::{follow_on, prose, prose_pieces, wrap_prose};
use super::topic_source::topic_body;
use super::{heading, title, HANG, INDENT, MEASURE, STACK_BELOW, TEXT_FLOOR};
use crate::columns::{self, Column, GAP};
use crate::docs::cmddoc::{self, Topic};
use crate::render::{pad, width};
use crate::theme::Ctx;

pub(super) fn topic_section(ctx: &Ctx, t: Topic) -> String {
    // In the topic's own case: it names the page, and a section heading is
    // the line in capitals.
    let mut s = title(ctx, t.title());
    s.push('\n');
    s.push_str(&body(ctx, topic_body(t)));
    let verbs = topic_verbs(t);
    if !verbs.is_empty() {
        s.push('\n');
        s.push_str(&follow_on(ctx, "Commands:", &verbs));
    }
    s
}

/// A topic's body, fitted to the terminal rather than to the width its source
/// happened to be typed at. [`shapes`] writes it in four shapes, told apart by
/// how a line starts:
///
/// - **prose**, at the margin. Consecutive lines are one paragraph, reflowed
///   to the measure by `wrap_prose`, which keeps inline code whole.
/// - a **heading**: a margin line with no lowercase letter in it.
/// - a **row**, `  term\tdefinition`. Consecutive rows are one two-column
///   table, fitted by `columns::fit`, with the definition wrapped in its own
///   column: it is prose. A row with no term, `  \ttext`, adds a line to the
///   row above, kept as written.
/// - **code**: any other indented line, printed as written. A reader copies
///   it, so it is never wrapped or cut.
///
/// A blank line separates blocks and is kept.
fn body(ctx: &Ctx, src: &str) -> String {
    let mut out = String::new();
    let mut para: Vec<&str> = Vec::new();
    let mut rows: Vec<(&str, &str)> = Vec::new();
    for line in src.lines() {
        let row = line.strip_prefix("  ").and_then(|l| l.split_once('\t'));
        if row.is_none() && !rows.is_empty() {
            out.push_str(&table(ctx, &rows));
            rows.clear();
        }
        let at_margin = !line.is_empty() && !line.starts_with(' ');
        let is_heading = at_margin
            && line.chars().any(char::is_alphabetic)
            && !line.chars().any(char::is_lowercase);
        if at_margin && !is_heading {
            para.push(line);
            continue;
        }
        if !para.is_empty() {
            out.push_str(&prose(ctx, 0, &para.join(" ")));
            para.clear();
        }
        match row {
            Some((term, text)) => rows.push((term.trim(), text.trim())),
            None if is_heading => out.push_str(&heading(ctx, line)),
            None => {
                out.push_str(line);
                out.push('\n');
            }
        }
    }
    if !rows.is_empty() {
        out.push_str(&table(ctx, &rows));
    }
    if !para.is_empty() {
        out.push_str(&prose(ctx, 0, &para.join(" ")));
    }
    out
}

/// A topic's two-column table: the term whole (it is what gets typed), the
/// definition wrapped in whatever `columns::fit` leaves it, or stacked under
/// its term where that is narrower than `STACK_BELOW`, narrower than a piece
/// of a definition that cannot break, or too narrow for a kept code line
/// that would fit stacked.
fn table(ctx: &Ctx, rows: &[(&str, &str)]) -> String {
    let term_w = rows.iter().map(|(t, _)| width(t)).max().unwrap_or(0);
    let text_w = rows.iter().map(|(_, d)| width(d)).max().unwrap_or(0);
    let w = columns::fit(
        &[Column::fixed(term_w), Column::shrinks(text_w, TEXT_FLOOR)],
        ctx.cols.min(MEASURE).saturating_sub(INDENT),
    );
    let lead = " ".repeat(INDENT);
    let mut out = String::new();
    // A piece that cannot break (a path, a variable) and is wider than the
    // column would run past the terminal beside its term, so it stacks too.
    let widest_piece = rows
        .iter()
        .filter(|(term, _)| !term.is_empty())
        .flat_map(|(_, text)| prose_pieces(text))
        .map(|piece| width(&piece))
        .max()
        .unwrap_or(0);
    // A code line continuing a row is kept as written. Where it does not fit
    // beside its term but would fit under it, the table stacks: left in the
    // definition column, it ran past a terminal that could have held it.
    let kept_fits_only_stacked =
        rows.iter()
            .filter(|(term, _)| term.is_empty())
            .any(|(_, text)| {
                INDENT + w[0] + GAP + width(text) > ctx.cols
                    && INDENT + HANG + width(text) <= ctx.cols
            });
    if w[1] < STACK_BELOW.min(text_w) || widest_piece > w[1] || kept_fits_only_stacked {
        let under = " ".repeat(INDENT + HANG);
        let width_left = ctx.cols.min(MEASURE).saturating_sub(INDENT + HANG);
        for (term, text) in rows {
            if term.is_empty() {
                out.push_str(&format!("{under}{text}\n"));
                continue;
            }
            out.push_str(&format!("{lead}{term}\n"));
            for line in wrap_prose(text, width_left) {
                out.push_str(&format!("{under}{line}\n"));
            }
        }
        return out;
    }
    let hang = " ".repeat(INDENT + w[0] + GAP);
    for (term, text) in rows {
        if term.is_empty() {
            out.push_str(&format!("{hang}{text}\n"));
            continue;
        }
        for (i, line) in wrap_prose(text, w[1]).iter().enumerate() {
            if i == 0 {
                let gap = " ".repeat(GAP);
                out.push_str(&format!("{lead}{}{gap}{line}\n", pad(term, w[0])));
            } else {
                out.push_str(&format!("{hang}{line}\n"));
            }
        }
    }
    out
}

/// The commands a topic's page offers next.
pub(super) fn topic_verbs(t: Topic) -> Vec<&'static str> {
    cmddoc::COMMAND_REF
        .iter()
        .filter(|d| d.topic == t)
        .map(|d| d.verb)
        .collect()
}
