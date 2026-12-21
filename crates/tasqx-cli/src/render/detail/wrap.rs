//! Wrapping text, and dropping facts, to a width.

use crate::render::width;
use crate::theme::Ctx;

/// A note printed under a screen, wrapped at words to the terminal and
/// painted in `role`, each line prefixed with `indent` (#346).
///
/// The prose under `agenda`, `next`, `report` and `memory search` used to be
/// printed at whatever length it was written, and the longest of them, the
/// onboarding hint, ran to 100 cells: a 60-column terminal broke it mid-word.
/// Every such note goes through here, so none of them can come to wrap on its
/// own again.
///
/// A command quoted in backticks is one word to the wrap: split across two
/// lines it is a command nobody can paste, and these notes exist to hand the
/// reader one.
pub(crate) fn prose(ctx: &Ctx, role: Option<&str>, text: &str, indent: &str) -> String {
    /// Stands in for a space inside a quoted span while the line is wrapped. A
    /// private-use character, so `split_whitespace` cannot see it and no note
    /// can contain it.
    const HELD: char = '\u{E000}';
    // Only PAIRED backticks open and close a span. A stray one (raw store
    // text, a query as typed) would otherwise hold the rest of the note as
    // one word, and the note would run past the terminal it exists to fit.
    let mut toggles = text.matches('`').count() / 2 * 2;
    let mut quoted = false;
    let held: String = text
        .chars()
        .map(|c| {
            if c == '`' && toggles > 0 {
                toggles -= 1;
                quoted = !quoted;
            }
            if quoted && c == ' ' {
                HELD
            } else {
                c
            }
        })
        .collect();
    let mut out = String::new();
    for line in wrap_words(&held, ctx.cols.saturating_sub(width(indent))) {
        let line = line.replace(HELD, " ");
        out.push_str(indent);
        match role {
            Some(r) => out.push_str(&ctx.paint(r, &line)),
            None => out.push_str(&line),
        }
        out.push('\n');
    }
    out
}

/// Which parts of a line of facts survive the width, by the one rule every
/// such line follows (`docs/maintainers/terminal-style.md` rule 9): the parts are taken
/// in rank order, lowest rank first, and the first that does not fit ends the
/// line, so nothing less important survives a part that was dropped.
/// Dropping says less; truncating mid-word would say something else. The
/// lowest-ranked part is always kept, since a line with nothing on it says
/// less than one that runs over.
///
/// `summary_line` ranks its parts in the order they print, which makes this
/// "drop from the right". `next`'s facts are ranked by what
/// the reader loses without each, which is not where each prints: the first
/// version took facts left to right, and a long project name pushed the
/// deadline off `next`'s line. A second version skipped a fact that did not
/// fit and carried on, so `next` kept the tags after dropping the project
/// (round 2 review of #346). There is one rule now, and it lives here.
pub(crate) fn keep_ranked(widths: &[usize], ranks: &[u8], sep: usize, budget: usize) -> Vec<bool> {
    let mut order: Vec<usize> = (0..widths.len()).collect();
    order.sort_by_key(|&i| ranks[i]);
    let mut keep = vec![false; widths.len()];
    let mut used = 0usize;
    for (n, i) in order.into_iter().enumerate() {
        let need = widths[i] + if n == 0 { 0 } else { sep };
        if n > 0 && used + need > budget {
            break;
        }
        keep[i] = true;
        used += need;
    }
    keep
}

/// Greedy word-wrap into lines of at most `max` cells, measured with
/// [`width`]. Wraps, never truncates: this feeds the card's title and
/// annotation blocks, which are the user's own words. A single word wider
/// than `max` gets its own overlong line rather than being cut — the
/// enclosing layout budgets generously enough that only pathological input
/// reaches that arm.
pub(crate) fn wrap_words(text: &str, max: usize) -> Vec<String> {
    wrap_pieces(text.split_whitespace().map(|word| (" ", word)), max)
}

/// The greedy fill behind [`wrap_words`], over pieces that each carry what
/// joins them to the piece before: a space between words, ` · ` between the
/// names in a list, nothing before a usage line's `|alternative`. The joiner
/// is dropped where a piece starts a line. Like `wrap_words` it never cuts: a
/// piece wider than `max` gets an overlong line of its own.
pub(crate) fn wrap_pieces<'a>(
    pieces: impl IntoIterator<Item = (&'a str, &'a str)>,
    max: usize,
) -> Vec<String> {
    wrap_hanging(pieces, max, max)
}

/// [`wrap_pieces`] with a first line of its own width: a synopsis whose
/// continuation lines hang further in than its first.
pub(crate) fn wrap_hanging<'a>(
    pieces: impl IntoIterator<Item = (&'a str, &'a str)>,
    first: usize,
    rest: usize,
) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut line = String::new();
    for (joiner, piece) in pieces {
        if line.is_empty() {
            line = piece.to_string();
            continue;
        }
        let max = if lines.is_empty() { first } else { rest }.max(1);
        if width(&line) + width(joiner) + width(piece) <= max {
            line.push_str(joiner);
            line.push_str(piece);
        } else {
            lines.push(std::mem::take(&mut line));
            line = piece.to_string();
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

#[cfg(test)]
mod tests;
