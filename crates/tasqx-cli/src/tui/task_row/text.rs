//! Measuring and cutting in the cells the buffer draws.

use ratatui::buffer::CellWidth;
use unicode_segmentation::UnicodeSegmentation;

/// One grapheme's cells, as the buffer draws it: ratatui's own measure
/// (`CellWidth`), and none for a cluster holding a control character, which
/// `Buffer::set_stringn` drops.
///
/// Every width on this row comes from here rather than from measuring a
/// whole string, because the two disagree: `unicode-width` reads lam–alef
/// (لا) as one ligature cell across the pair, while the buffer draws its two
/// clusters in two. A row padded by the whole-string answer ran past its edge
/// and lost the end of its title.
pub(super) fn grapheme_cells(g: &str) -> usize {
    if g.contains(char::is_control) {
        0
    } else {
        usize::from(g.cell_width())
    }
}

/// `s`'s cells, as the buffer draws it.
pub(crate) fn cells(s: &str) -> usize {
    if s.is_ascii() {
        return s.bytes().filter(|b| !b.is_ascii_control()).count();
    }
    s.graphemes(true).map(grapheme_cells).sum()
}

/// The longest head of `s` within `w` cells, and the cells it takes. Walks
/// no further than the first cluster that does not fit.
pub(crate) fn head(s: &str, w: usize) -> (&str, usize) {
    let mut used = 0;
    for (i, g) in s.grapheme_indices(true) {
        let gw = grapheme_cells(g);
        if used + gw > w {
            return (&s[..i], used);
        }
        used += gw;
    }
    (s, used)
}

/// `s` in at most `w` cells, an ellipsis standing for what was cut: `…`, or
/// `...` in ASCII, itself cut below its own width.
pub(crate) fn cut(s: &str, w: usize, unicode: bool) -> String {
    let (whole, _) = head(s, w);
    if whole.len() == s.len() {
        return s.to_string();
    }
    let (mark, mark_w) = head(if unicode { "…" } else { "..." }, w);
    let (kept, _) = head(s, w - mark_w);
    format!("{kept}{mark}")
}

/// [`cut`] from the other side: the END of `s` in at most `w` cells, the
/// ellipsis standing for the head that was dropped. A search line keeps the
/// end the reader is typing at.
pub(crate) fn cut_head(s: &str, w: usize, unicode: bool) -> String {
    let (whole, _) = head(s, w);
    if whole.len() == s.len() {
        return s.to_string();
    }
    let (mark, mark_w) = head(if unicode { "…" } else { "..." }, w);
    let mut used = mark_w;
    let mut from = s.len();
    for (i, g) in s.grapheme_indices(true).rev() {
        used += grapheme_cells(g);
        if used > w {
            break;
        }
        from = i;
    }
    format!("{mark}{}", &s[from..])
}

/// `s` cut to `w` cells and padded out to exactly `w`.
pub(crate) fn fill(s: &str, w: usize, unicode: bool) -> String {
    let mut out = cut(s, w, unicode);
    out.push_str(&" ".repeat(w.saturating_sub(cells(&out))));
    out
}
