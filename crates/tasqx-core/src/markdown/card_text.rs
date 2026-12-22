//! Text made to fit a card: cut, cleaned and wrapped by display width.

use super::card_frame::VALUE_TEXT;

/// Wrapped lines any one prose value may occupy before it is cut with `…`. A
/// card is a summary; the annotation it quotes is one `task.get` away.
const PROSE_LINES: usize = 8;

/// A quoted paragraph, wrapped and capped at [`PROSE_LINES`] with `…` on the
/// cut line. The cap is what keeps a card a card: one annotation in this
/// project routinely runs longer than the whole box.
pub(super) fn prose(text: &str) -> Vec<String> {
    let lines = wrap(text, VALUE_TEXT);
    if lines.len() <= PROSE_LINES {
        return lines;
    }
    let mut cut: Vec<String> = lines.into_iter().take(PROSE_LINES).collect();
    if let Some(last) = cut.last_mut() {
        *last = with_ellipsis(last);
    }
    cut
}

/// `…` appended, with as much of the line dropped as that costs. The marker is
/// one cell, and the line it lands on is already full, so something has to go.
fn with_ellipsis(line: &str) -> String {
    let mut s = line.trim_end().to_string();
    while width(&s) + 1 > VALUE_TEXT {
        if s.pop().is_none() {
            break;
        }
    }
    s.push('…');
    s
}

/// The text up to the first blank line, as one line.
///
/// Bodies in this project open with the ruling and then argue for it (the
/// convention `tasqx_add_memory` asks for, applied to annotations). The first
/// paragraph is therefore the summary somebody already wrote, which is a better
/// summary than any this renderer could compute.
pub(super) fn first_paragraph(body: &str) -> String {
    let para: Vec<&str> = body
        .lines()
        .skip_while(|l| l.trim().is_empty())
        .take_while(|l| !l.trim().is_empty())
        .map(str::trim)
        .collect();
    sanitize(&para.join(" "))
}

/// Text made safe to put inside a box: tabs and newlines become one space,
/// every other control character and every mark that turns the direction of
/// text is dropped.
///
/// Stored text is whatever an agent wrote, and an annotation carrying a tab, a
/// stray `\r` or the `\x1b[` of a copied terminal capture would otherwise break
/// the card in a way no width arithmetic can fix — a newline ends the line
/// early, a tab is expanded by the reader rather than by us, and an escape
/// sequence is invisible where it is counted and visible where it is not.
/// U+2028 and U+2029 are here for the same reason and are not `is_control`.
pub(super) fn sanitize(s: &str) -> String {
    s.chars()
        .filter_map(|c| match c {
            '\t' | '\n' | '\u{2028}' | '\u{2029}' => Some(' '),
            c if c.is_control() || crate::engine::turns_text(c) => None,
            c => Some(c),
        })
        .collect()
}

/// Word-wrap to `width` cells.
pub(super) fn wrap(s: &str, width: usize) -> Vec<String> {
    wrap_widths(s, width, width)
}

/// Word-wrap with a hanging indent: the first line gets the full column, every
/// continuation is inset by `indent` and wrapped `indent` cells narrower.
///
/// The indent is capped at half the column so a pathological prefix cannot
/// squeeze the text down to a letter per line.
pub(super) fn wrap_hanging(s: &str, indent: usize) -> Vec<String> {
    let indent = indent.min(VALUE_TEXT / 2);
    let mut lines = wrap_widths(s, VALUE_TEXT, VALUE_TEXT - indent);
    for line in lines.iter_mut().skip(1) {
        *line = format!("{}{line}", " ".repeat(indent));
    }
    lines
}

/// The wrapper both of the above are made of: `first` cells for the first line,
/// `rest` for the others.
///
/// Greedy, on whitespace, measuring in CELLS. A word too wide for a line of its
/// own is broken rather than allowed to overflow — a 120-character URL in an
/// annotation is not rare, and a box that one line pushes open is not a box.
/// Always returns at least one line, so a row that has been decided worth
/// drawing is drawn.
fn wrap_widths(s: &str, first: usize, rest: usize) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut cur_w = 0usize;
    for word in s.split_whitespace() {
        let mut word = word;
        loop {
            let limit = if out.is_empty() { first } else { rest }.max(1);
            let sep = usize::from(!cur.is_empty());
            let w = width(word);
            if cur_w + sep + w <= limit {
                if sep == 1 {
                    cur.push(' ');
                }
                cur.push_str(word);
                cur_w += sep + w;
                break;
            }
            if !cur.is_empty() {
                let room = limit.saturating_sub(cur_w + sep);
                // A word too wide for a line of its OWN is going to be broken
                // wherever it lands, so it is broken here, filling the line it
                // is already on. Flushing first would leave a hole — a URL
                // after `See`, or a CJK criterion after its `[ ]` marker,
                // pushed off a line that then holds three cells of text. Not
                // when the hole is small: under four cells the fragment left
                // behind is noise rather than a word.
                if w > rest.max(1) && room >= 4 {
                    let (head, tail) = split_at_width(word, room);
                    if sep == 1 {
                        cur.push(' ');
                    }
                    cur.push_str(head);
                    out.push(std::mem::take(&mut cur));
                    cur_w = 0;
                    word = tail;
                    if word.is_empty() {
                        break;
                    }
                    continue;
                }
                // Otherwise try again on a line of its own: it may well fit
                // there, and `rest` may differ from `first`, so the limit is
                // re-read.
                out.push(std::mem::take(&mut cur));
                cur_w = 0;
                continue;
            }
            let (head, tail) = split_at_width(word, limit);
            out.push(head.to_string());
            word = tail;
            if word.is_empty() {
                break;
            }
        }
    }
    if !cur.is_empty() || out.is_empty() {
        out.push(cur);
    }
    out
}

/// Split `s` at the last char boundary that still fits in `max` cells.
///
/// Char by char with the widths accumulated, because a cell count cannot be
/// divided out of a byte offset. A zero-width char (a combining mark, a
/// variation selector, a ZWJ) attaches to what precedes it rather than starting
/// the next line, where it would modify the wrong character or nothing at all.
/// At least one char always moves, so a caller looping on the tail terminates.
fn split_at_width(s: &str, max: usize) -> (&str, &str) {
    let mut w = 0usize;
    let mut end = 0usize;
    for (i, c) in s.char_indices() {
        let cw = unicode_width::UnicodeWidthChar::width(c).unwrap_or(0);
        if cw > 0 && w + cw > max {
            if end == 0 {
                // Wider than the whole line: take it anyway. `fit` below is the
                // backstop, and the alternative is a loop that never advances.
                end = i + c.len_utf8();
            }
            break;
        }
        w += cw;
        end = i + c.len_utf8();
    }
    s.split_at(end)
}

/// `s` cut to at most `max` cells, re-measuring after every char dropped.
/// Re-measuring is the point: dropping the last char of a cluster can change
/// what the rest of it measures, so the answer cannot be computed once.
pub(super) fn fit(s: &str, max: usize) -> String {
    if width(s) <= max {
        return s.to_string();
    }
    let mut out = s.to_string();
    while width(&out) > max {
        if out.pop().is_none() {
            break;
        }
    }
    out
}

/// How many display cells this text occupies — the only unit a card can be
/// measured in, for the reason `crates/tasqx-cli/src/render.rs` names: a column
/// is a grid position and a grid is made of cells, not of bytes or chars.
///
/// `pub`: the CLI renderer's own `width` (`render.rs`) is the identical
/// one-line call into `unicode_width` and delegates here rather than keeping
/// a second copy (#736 part B).
pub fn width(s: &str) -> usize {
    unicode_width::UnicodeWidthStr::width(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #290: a card's text holds no mark that turns the words around it, and
    /// right-to-left letters keep their order.
    #[test]
    fn a_card_drops_the_marks_that_turn_text() {
        assert_eq!(sanitize("pay \u{202e}the\u{2069} bill"), "pay the bill");
        assert_eq!(sanitize("\u{634}\u{627}\u{64a}"), "\u{634}\u{627}\u{64a}");
    }
}
