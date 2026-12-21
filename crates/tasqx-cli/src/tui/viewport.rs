//! Which rows of a list show, and which row a click or a cursor is on.

/// Map a tasqx role style onto a ratatui style at the terminal's real depth.
///
/// Quantization goes through `Rgb::to_xterm256` / `Rgb::to_ansi16`, the same
/// functions the SGR printer uses. A private nearest-color search here would let
/// the settings screen and `tasqx list` render "nord accent" as two different
/// colors on a 256-color terminal — and the live theme preview exists precisely
/// to show the user the colors they are about to commit to.
/// The index of the first list entry that fits on screen — the scroll window,
/// shared by every screen here that draws a marked list taller than its area.
///
/// A pure function of the cursor, the length of the list and the number of body
/// rows, which is what lets each screen's `App` stay terminal-free while still
/// scrolling. An `App` cannot hold a scroll offset without being told the
/// terminal's height, and the moment it is told that it stops being a state
/// machine a test can drive with nothing but key presses.
///
/// # The failure this closes
///
/// `pick` pushed every match into one `Paragraph` starting at index 0 while its
/// `step` clamped the cursor to the number of MATCHES, not to what fits. On a
/// 24-row terminal that is about 20 visible rows, and `@working` routinely holds
/// more: pressing Down past row 20 moved a cursor nobody could see, no row on
/// screen was marked at all, and `⏎` started a task that had never been drawn.
///
/// `settings` had the identical bug and did not get the identical fix, which is
/// why this function now lives here instead of in `pick`: one rule in one place
/// cannot be applied to one screen and forgotten on the other. There the units
/// are drawn LINES rather than list entries, because an open picker inserts a
/// line per candidate under one row — see `settings::render`.
///
/// # Why centred, and not "scroll only when the cursor would fall off"
///
/// The minimal rule (`start = cursor + 1 - height` once the cursor passes the
/// bottom) is also pure, and it pins the highlight to the last visible row for
/// the whole rest of the list: moving UP then scrolls the list under a cursor
/// that never moves, which reads as the screen ignoring the key. Centring keeps
/// the highlight in the middle of the window while scrolling in either
/// direction, with context above and below it, and degrades to "no scrolling at
/// all" whenever the list fits — which is the common case and the one the
/// existing render tests pin.
///
/// The invariant, asserted exhaustively by `the_cursor_is_always_inside_the_
/// viewport`: for `height >= 1` and a non-empty list, `start <= cursor` and
/// `cursor - start < height`. The marker is therefore on screen for every
/// (cursor, length, height) any of these screens can be in.
pub fn first_visible(cursor: usize, len: usize, height: usize) -> usize {
    // `min` against the tail: without it the last screenful would scroll past
    // the end of the list and draw blank rows below the final entry.
    len.saturating_sub(height)
        .min(cursor.saturating_sub(height / 2))
}

/// Draw `spans` as one row of `area` at (`x`, `y`), clipped to the area's
/// right edge; a position outside the area draws nothing.
pub(crate) fn line_at(
    frame: &mut ratatui::Frame,
    area: ratatui::layout::Rect,
    y: u16,
    x: u16,
    spans: Vec<ratatui::text::Span<'static>>,
) {
    if y >= area.bottom() || x >= area.right() {
        return;
    }
    let rect = ratatui::layout::Rect {
        x,
        y,
        width: area.right() - x,
        height: 1,
    };
    frame.render_widget(
        ratatui::widgets::Paragraph::new(ratatui::text::Line::from(spans)),
        rect,
    );
}

/// Whether every one of `lines` stands whole on a row of the frame just drawn.
pub(crate) fn shows(frame: &ratatui::buffer::Buffer, lines: &[String]) -> bool {
    let rows: Vec<String> = frame
        .content
        .chunks(usize::from(frame.area.width).max(1))
        .map(|row| row.iter().map(|c| c.symbol()).collect())
        .collect();
    lines.iter().all(|l| rows.iter().any(|r| r.contains(l)))
}

#[cfg(test)]
mod tests;
