//! The name-and-bar rows PROJECTS, EFFORT and TOKENS share.

use ratatui::style::{Modifier, Style as RtStyle};
use ratatui::text::Span;

use crate::tui::dashboard::charts;
use crate::tui::task_row as row;

/// A bar's four parts: the space before it, its whole cells, its end, and
/// what is left of its column with a space after it. The whole cells are
/// drawn reversed, which leaves a line of the ground under each
/// ([`charts::bar`]) on a terminal of any kind.
pub(super) fn bar_spans(
    value: f64,
    top: f64,
    cells: usize,
    ink: RtStyle,
    unicode: bool,
) -> [Span<'static>; 4] {
    let (whole, end, left) = charts::bar(value, top, cells, unicode);
    let solid = if unicode {
        ink.add_modifier(Modifier::REVERSED)
    } else {
        ink
    };
    [
        Span::raw(" "),
        Span::styled(whole, solid),
        Span::styled(end, ink),
        Span::raw(" ".repeat(left + 1)),
    ]
}

/// The longest a bar gets: past this the eye has to travel to its value.
const BAR_MAX: usize = 60;

/// `(name, bar)`: how `free` cells are split between a name column and the
/// bars beside it.
///
/// The name gets the longest of the whole panel, not of the rows on screen, so
/// scrolling moves nothing: up to 24 cells, or whatever is left once the bar
/// has all it wants, and never the third the bar needs to compare anything.
pub(super) fn name_and_bar<'a>(
    names: impl Iterator<Item = &'a str>,
    free: usize,
) -> (usize, usize) {
    let longest = names.map(row::cells).max().unwrap_or(0);
    let cap = 24.max(free.saturating_sub(BAR_MAX));
    let name = longest
        .min(cap)
        .min(free - free.div_ceil(3))
        .max(1)
        .min(free);
    (name, (free - name).min(BAR_MAX))
}
