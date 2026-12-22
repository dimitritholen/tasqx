//! Cutting and padding what a panel writes, and the window of rows it shows.

use ratatui::text::{Line, Span};

use super::styles::Styles;
use super::PanelCtx;
use crate::tui::{first_visible, task_row as row};

/// Right-align `right` against `left` inside `cells`, cutting `left` if needed.
pub(super) fn split_row(left: &str, right: &str, cells: usize, unicode: bool) -> String {
    let rw = row::cells(right);
    if rw + 1 >= cells {
        return row::cut(right, cells, unicode);
    }
    let room = cells - rw - 1;
    let l = row::cut(left, room, unicode);
    format!("{}{}{}", l, " ".repeat(room - row::cells(&l) + 1), right)
}

/// A sentence for a panel with nothing to show.
///
/// An empty body reads as a hung screen — the rule `pick` states in its own
/// tests. Every panel here answers, even when the answer is "nothing".
///
/// Wrapped when the panel is narrower than the sentence and has the rows for
/// it, so the end of the answer is not lost; cut with an ellipsis otherwise.
pub(super) fn empty(text: &str, ctx: &PanelCtx) -> Vec<Line<'static>> {
    let text = if ctx.unicode() {
        text.to_string()
    } else {
        text.replace('—', "-")
    };
    let mut rows: Vec<String> = Vec::new();
    for word in text.split(' ') {
        match rows.last_mut() {
            Some(r) if row::cells(r) + 1 + row::cells(word) <= ctx.w => {
                r.push(' ');
                r.push_str(word);
            }
            _ => rows.push(word.to_string()),
        }
    }
    if rows.len() > ctx.height as usize {
        rows = vec![text];
    }
    rows.iter()
        .map(|r| Line::from(Span::styled(row::cut(r, ctx.w, ctx.unicode()), ctx.s.muted)))
        .collect()
}

/// `(first line, lines to draw, lines still hidden below)` for a list panel,
/// placed so the cursor's line is on screen.
///
/// The viewport is DERIVED here and stored nowhere. `App` keeps a row index and
/// is deliberately never told the terminal's height — the same division
/// `pick::first_visible` makes, and this is that function, reused rather than
/// re-derived.
///
/// Two shipped defects are encoded in the arithmetic and must survive:
///
/// * The marker line is only reserved when there is something to mark.
///   Reserving it unconditionally left a blank row at the bottom of every panel
///   scrolled to its end — the marker had nothing to say, and the row it had
///   taken stayed empty.
/// * A single-row panel spends its row on DATA, never on the count of the data
///   it is not showing. With `visible == 1` the marker took the only line there
///   was, so BLOCKED and RECENT at 80x24 read `…3 more` and `…31 more` and
///   showed no task at any position — panels that had become counters for their
///   own emptiness.
///
/// The marker line is reserved BEFORE the viewport is placed, not after. Sized
/// against the unreduced height, the last screenful puts the cursor on the
/// `…N more` row.
pub(super) fn window(cursor: usize, len: usize, visible: usize) -> (usize, usize, usize) {
    let visible = visible.max(1);
    let start = first_visible(cursor, len, visible);
    if len - start <= visible || visible == 1 {
        // The last screenful, or a viewport with no line to spare: nothing is
        // hidden below, so no line is reserved and the panel fills.
        return (start, (len - start).min(visible), 0);
    }
    // Something IS hidden below, so the marker takes a line and the viewport is
    // placed AGAIN against the room that is left. Placed once, against the
    // unreduced height, the last row of a scrolled panel is the `…N more` line
    // and the cursor sits on it.
    let room = visible - 1;
    let start = first_visible(cursor, len, room);
    let drawn = if len - start > room {
        room
    } else {
        (len - start).min(visible)
    };
    (start, drawn, len - start - drawn)
}

pub(super) fn more_line(
    hidden: usize,
    s: &Styles,
    w: usize,
    unicode: bool,
) -> Option<Line<'static>> {
    (hidden > 0).then(|| {
        Line::from(Span::styled(
            row::cut(&more(hidden, unicode), w, unicode),
            s.muted,
        ))
    })
}

/// `…3 more`: what a list says of its rows below the last one shown.
pub(super) fn more(hidden: usize, unicode: bool) -> String {
    let mark = if unicode { "…" } else { "..." };
    format!("{mark}{hidden} more")
}

pub(super) fn width_of(spans: &[Span<'static>]) -> usize {
    spans.iter().map(|sp| row::cells(&sp.content)).sum()
}

/// The first of `forms` that fits in `w` cells, longest form first; the last,
/// clipped with an ellipsis, when none does.
pub(super) fn first_fit(forms: Vec<Vec<Span<'static>>>, w: usize, unicode: bool) -> Line<'static> {
    let mut last = Vec::new();
    for f in forms {
        if width_of(&f) <= w {
            return Line::from(f);
        }
        last = f;
    }
    Line::from(clip(last, w, unicode))
}

/// `spans` in at most `w` cells, the one that crosses the edge cut short.
pub(super) fn clip(spans: Vec<Span<'static>>, w: usize, unicode: bool) -> Vec<Span<'static>> {
    if width_of(&spans) <= w {
        return spans;
    }
    let mut left = w;
    let mut out = Vec::new();
    for sp in spans {
        let sw = row::cells(&sp.content);
        if sw > left {
            out.push(Span::styled(row::cut(&sp.content, left, unicode), sp.style));
            break;
        }
        left -= sw;
        out.push(sp);
    }
    out
}

/// What joins the facts of the header, a heading and a chart.
pub(super) fn mid(unicode: bool) -> &'static str {
    if unicode {
        " · "
    } else {
        " - "
    }
}

/// `text` cut to `cells` and padded out to them, so what follows starts at
/// the same column on every row.
pub(super) fn cell(text: &str, cells: usize, unicode: bool) -> String {
    row::fill(text, cells, unicode)
}
