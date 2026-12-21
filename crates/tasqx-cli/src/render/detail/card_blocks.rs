//! The blocks under the card's facts, line by line inside the rail: the checks and
//! the notes.

use crate::render::detail::values::CheckNumbers;
use crate::render::detail::wrap::wrap_words;
use crate::theme::Ctx;

/// The lines of every check: its number and marker, its criterion, and its
/// evidence under it.
pub(super) fn check_lines(
    ctx: &Ctx,
    checks: &[(&'static str, String)],
    numbers: &CheckNumbers,
    avail: usize,
) -> Vec<String> {
    let mut out = Vec::new();
    let cw = avail.saturating_sub(4 + numbers.0 + 1).max(10);
    let mut at = 0;
    for (mark, body) in checks {
        let evidence = mark.trim().is_empty();
        let lead = numbers.lead(mark, &mut at);
        // Each source line wraps on its own, as the plain layout keeps
        // them, and an empty one is still a row so its marker shows.
        let lines = body.split('\n').flat_map(|l| {
            let w = wrap_words(l, cw);
            if w.is_empty() {
                vec![String::new()]
            } else {
                w
            }
        });
        for (j, line) in lines.enumerate() {
            out.push(if j == 0 && !evidence {
                format!("{lead}{} {line}", ctx.paint(check_role(mark), mark))
            } else {
                format!("{}    {line}", " ".repeat(numbers.0 + 1))
            });
        }
    }
    out
}

/// The role a check's marker is painted in.
fn check_role(mark: &str) -> &'static str {
    match mark {
        "[x]" => "ok",
        "[!]" => "danger",
        _ => "muted",
    }
}

/// The lines of every note, numbered on from `base`.
pub(super) fn annotation_lines(
    ctx: &Ctx,
    annotations: &[String],
    base: usize,
    avail: usize,
) -> Vec<String> {
    // The widest marker sets the hanging indent, so a page that crosses
    // 9 -> 10 keeps its text in one column.
    let mw = format!("[{}]", base + annotations.len()).len();
    let mut out = Vec::new();
    for (i, body) in annotations.iter().enumerate() {
        let marker = format!("{:<mw$}", format!("[{}]", base + i + 1));
        out.extend(note_lines(ctx, &marker, body, avail));
    }
    out
}

/// One note, hanging under its `marker`.
fn note_lines(ctx: &Ctx, marker: &str, body: &str, avail: usize) -> Vec<String> {
    let mw = marker.len();
    let aw = avail.saturating_sub(mw + 1).max(10);
    let mut out = Vec::new();
    // #76.2: `wrap_words` reflows on `str::split_whitespace`, which
    // reads a `\n` as just another space — so a markdown annotation
    // (headers, a table, a list) came out as one run-on paragraph,
    // its line breaks gone. Each of the AUTHOR'S OWN lines is now
    // wrapped on its own; only a line too wide for the terminal still
    // gets `wrap_words`'s reflow, and a blank line (a paragraph
    // break) still prints as one.
    let mut first = true;
    for src_line in body.split('\n') {
        if src_line.is_empty() {
            out.push(String::new());
            first = false;
            continue;
        }
        for line in wrap_words(src_line, aw) {
            if first {
                out.push(format!("{} {line}", ctx.paint("card.label", marker)));
                first = false;
            } else {
                out.push(format!("{} {line}", " ".repeat(mw)));
            }
        }
    }
    out
}
