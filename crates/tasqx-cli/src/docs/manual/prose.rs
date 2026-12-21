//! Prose: wrapped to the measure, cut, and the follow-on line, with inline code kept whole.

use super::MEASURE;
use crate::render::{truncate, width, wrap_pieces};
use crate::theme::Ctx;

/// Prose split where it may wrap: at a space, but never inside a backtick
/// span. Inline code is copied like any other code, and a span split across
/// two lines pastes as two fragments. A span wider than the line stands alone
/// and overflows rather than being cut.
pub(super) fn prose_pieces(text: &str) -> Vec<String> {
    let mut pieces: Vec<String> = Vec::new();
    let mut open = false;
    for word in text.split_whitespace() {
        match pieces.last_mut() {
            Some(last) if open => {
                last.push(' ');
                last.push_str(word);
            }
            _ => pieces.push(word.to_string()),
        }
        if word.matches('`').count() % 2 == 1 {
            open = !open;
        }
    }
    pieces
}

/// `text` wrapped at words to `max` cells, inline code kept whole.
pub(super) fn wrap_prose(text: &str, max: usize) -> Vec<String> {
    let pieces = prose_pieces(text);
    wrap_pieces(pieces.iter().map(|p| (" ", p.as_str())), max)
}

/// `text` as a paragraph `indent` cells in, wrapped at words to the measure.
pub(super) fn prose(ctx: &Ctx, indent: usize, text: &str) -> String {
    let lead = " ".repeat(indent);
    wrap_prose(text, ctx.cols.min(MEASURE).saturating_sub(indent))
        .iter()
        .map(|line| format!("{lead}{line}\n"))
        .collect()
}

/// [`truncate`], but never inside a backtick span: a cut that would land in
/// one moves back to before the span opens, so a reader never sees half of
/// something to type, or a lone backtick.
pub(super) fn truncate_prose(text: &str, max: usize, unicode: bool) -> String {
    let cut = truncate(text, max, unicode);
    let ellipsis = if unicode { "…" } else { "..." };
    let Some(head) = cut.strip_suffix(ellipsis).filter(|_| cut != text) else {
        return cut;
    };
    match head.rfind('`') {
        Some(open) if head.matches('`').count() % 2 == 1 => {
            format!("{}{ellipsis}", head[..open].trim_end())
        }
        _ => cut,
    }
}

/// `▸ See also: a · b` under a command, `▸ Commands: a · b` under a topic:
/// the pages to open next, unpainted as the table of contents' names are (a
/// row carries no paint of its own), and wrapped under their label.
pub(super) fn follow_on(ctx: &Ctx, label: &str, names: &[&str]) -> String {
    let lead = format!("{} {label} ", ctx.arrow());
    let hang = width(&lead);
    let sep = format!(" {} ", ctx.mid());
    let pieces = names.iter().map(|name| (sep.as_str(), *name));
    wrap_pieces(pieces, ctx.cols.min(MEASURE).saturating_sub(hang))
        .iter()
        .enumerate()
        .map(|(i, line)| {
            let head = if i == 0 {
                lead.clone()
            } else {
                " ".repeat(hang)
            };
            format!("{head}{line}\n")
        })
        .collect()
}
