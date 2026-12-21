//! Cells: cutting text to a width, and lines of padded cells.

use crate::columns;
use crate::columns::{Column, GAP};
use crate::render::width;
use crate::theme::Ctx;

/// Fit `text` into `w` cells, paint it in `role`, and pad the RESULT — so the
/// spaces sit OUTSIDE the escape sequence. Padding inside it is padding a
/// `trim_end` cannot reach, which is how a table grows invisible trailing cells.
///
/// `role: None` is a deliberately unpainted cell (the title, an ordinary due
/// date): the alternative is inventing a role name no theme file defines, which
/// would read as themed and paint nothing.
pub(crate) fn cell(ctx: &Ctx, role: Option<&str>, text: &str, w: usize) -> String {
    let t = truncate(text, w, ctx.caps.unicode);
    let padding = " ".repeat(w.saturating_sub(width(&t)));
    match role {
        Some(r) => format!("{}{padding}", ctx.paint(r, &t)),
        None => format!("{t}{padding}"),
    }
}

/// Cells between two columns, applied by the ONE joiner both the header and
/// every row go through — so a dropped column cannot survive in one of them and
/// not the other.
pub(crate) fn join_cells(cells: Vec<String>) -> String {
    cells.join(&" ".repeat(GAP)).trim_end().to_string()
}

/// Column widths for a table whose first column is a name and whose others are
/// numbers (#234 item 2): the name is sized to its entries and `key_extra`
/// (the header, a TOTAL label), capped, and is the one column that gives when
/// the terminal is narrow. A number cut to fit is a different number, while
/// one dropped to fit hides a bucket the reader may have asked for by name
/// (`--metrics tokens_in`), so past the key's floor the row overflows.
/// `rows` pairs each key with its cells, a total row included; `labels` heads
/// the number columns.
pub(crate) fn num_widths<'a>(
    ctx: &Ctx,
    key_extra: &[&str],
    labels: &[String],
    rows: impl Iterator<Item = (&'a str, &'a [String])> + Clone,
) -> Vec<usize> {
    const MIN_KEY: usize = 8;
    const MAX_KEY: usize = 32;
    let key_w = rows
        .clone()
        .map(|(key, _)| width(key))
        .chain(key_extra.iter().map(|k| width(k)))
        .max()
        .unwrap_or(0)
        .min(MAX_KEY);
    let mut cols = vec![Column::shrinks(key_w, MIN_KEY.min(key_w))];
    for (n, label) in labels.iter().enumerate() {
        let w = rows
            .clone()
            .map(|(_, cells)| width(&cells[n]))
            .chain([width(label)])
            .max()
            .unwrap_or(0);
        cols.push(Column::fixed(w));
    }
    columns::fit(&cols, ctx.cols)
}

/// One line of a [`num_widths`] table: the key cell, then every other cell
/// right-aligned. The padding goes OUTSIDE any paint, so `join_cells` can trim
/// the end and the escapes never count as width.
pub(crate) fn num_line(
    ctx: &Ctx,
    w: &[usize],
    key: String,
    cells: Vec<(Option<&str>, String)>,
) -> String {
    let mut parts = vec![key];
    for ((role, c), cw) in cells.into_iter().zip(&w[1..]) {
        if *cw == 0 {
            continue;
        }
        let pad = " ".repeat(cw.saturating_sub(width(&c)));
        let c = match role {
            Some(r) => ctx.paint(r, &c),
            None => c,
        };
        parts.push(format!("{pad}{c}"));
    }
    join_cells(parts)
}

/// Truncate `s` to at most `max` cells, with a trailing ellipsis when it had to
/// cut. The other half of the pair [`pad`] completes — see [`cell`], which
/// applies both to a column whose budget the table's layout depends on.
///
/// The ellipsis degrades to ASCII `...` when the terminal can't render Unicode
/// (piped/dumb/legacy), so the script-safe path never leaks a stray `…` —
/// matching the rest of the glyph gating (arrow/mid/chart bars).
///
/// The cut is made by `unicode_truncate`, which walks GRAPHEME CLUSTERS: half a
/// ZWJ sequence is not a shorter emoji but a different one — or a dangling
/// joiner the terminal draws as tofu — and it would still overflow the column,
/// so a cluster is never sliced. The `pad` that follows it is not redundant:
/// cutting a budget just before a double-width glyph leaves one cell short, and
/// the spaces make up the difference.
/// `pub(crate)` for the dashboard, which cannot lean on ratatui's own clipping:
/// a silent clip loses the ellipsis that says something was cut, and on a
/// multi-column screen an over-wide string erases the neighbouring column
/// rather than only the space to its right.
pub(crate) fn truncate(s: &str, max: usize, unicode: bool) -> String {
    if width(s) <= max {
        return s.to_string();
    }
    // `…` is one cell, `...` is three; reserve the room either way so the
    // ellipsis lands INSIDE the budget instead of blowing it by its own width.
    // Below the ellipsis's own width the mark is clipped too: `..` in two
    // cells, `.` in one, never three dots that overflow a tiny window.
    let (ellipsis, ell_w) = unicode_truncate::UnicodeTruncateStr::unicode_truncate(
        if unicode { "…" } else { "..." },
        max,
    );
    let (head, _) = unicode_truncate::UnicodeTruncateStr::unicode_truncate(s, max - ell_w);
    format!("{head}{ellipsis}")
}

/// The END of `text` in at most `cells` cells, an ellipsis standing for what
/// was cut from the FRONT: the mirror of [`truncate`], for the strings whose
/// LAST characters identify them — the part of a query the reader is typing
/// at, and a path, whose leaf says which directory this is while every
/// sibling shares its root.
pub(crate) fn tail_fit(text: &str, cells: usize, unicode: bool) -> String {
    if width(text) <= cells {
        return text.to_string();
    }
    let (dots, dots_w) = unicode_truncate::UnicodeTruncateStr::unicode_truncate(
        if unicode { "…" } else { "..." },
        cells,
    );
    let keep = cells - dots_w;
    let (tail, _) = unicode_truncate::UnicodeTruncateStr::unicode_truncate_start(text, keep);
    format!("{dots}{tail}")
}

#[cfg(test)]
mod tests;
