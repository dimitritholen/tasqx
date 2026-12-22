//! The smallest window a screen draws in, and what it says and answers under it.

use super::viewport::line_at;

/// The smallest window a full-screen view lays itself out in (owner ruling
/// 2026-12-20): below it every screen draws [`too_small`]'s two lines instead
/// of a layout too cramped to read. The supported size is 60x20; between the
/// two a screen draws, tighter.
pub(crate) const FLOOR: (u16, u16) = (40, 12);

/// Whether a `width` x `height` window is under `floor`, where a screen draws
/// only [`too_small`]'s message.
pub(crate) fn under_floor(width: u16, height: u16, floor: (u16, u16)) -> bool {
    width < floor.0 || height < floor.1
}

/// Whether the frame just drawn, of `area`, was the warning: what the loops
/// gate their keys on, taken from the drawn frame (`CompletedFrame::area`)
/// and never from a size read before the draw.
pub(crate) fn drew_warning(area: ratatui::layout::Rect) -> bool {
    under_floor(area.width, area.height, FLOOR)
}

/// The keys a screen under its floor answers: `q`, `esc` and `ctrl-c`, which
/// leave it, and nothing else. Its message names `q`; every other key would
/// act on rows the reader cannot see (a hidden `s` in `pick` started a task),
/// so the loops drop them until the window is big enough to show them.
pub(crate) fn leaves(key: &ratatui::crossterm::event::KeyEvent) -> bool {
    use ratatui::crossterm::event::{KeyCode, KeyEventKind, KeyModifiers};
    key.kind == KeyEventKind::Press
        && (matches!(key.code, KeyCode::Char('q') | KeyCode::Esc)
            || (key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL)))
}

/// When the frame is under `floor`, draw the clean "window too small" message
/// in `warn`, centred, each line cut to the width, and say so; the caller then
/// draws nothing else, and its loop answers only [`leaves`].
pub(crate) fn too_small(
    frame: &mut ratatui::Frame,
    floor: (u16, u16),
    warn: ratatui::style::Style,
    unicode: bool,
) -> bool {
    let area = frame.area();
    if !under_floor(area.width, area.height, floor) {
        return false;
    }
    draw_too_small(frame, floor, warn, unicode);
    true
}

/// [`too_small`]'s message, drawn unconditionally: for the dashboard, whose
/// own layout decides when it cannot draw. Three lines, the last the way
/// out, each cut to the width (to nothing at all in a one-cell window).
pub(crate) fn draw_too_small(
    frame: &mut ratatui::Frame,
    floor: (u16, u16),
    warn: ratatui::style::Style,
    unicode: bool,
) {
    let area = frame.area();
    if area.width == 0 || area.height == 0 {
        return;
    }
    let size = format!(
        "{}x{} {} needs {}x{}",
        area.width,
        area.height,
        if unicode { '·' } else { '-' },
        floor.0,
        floor.1
    );
    let lines = ["window too small", size.as_str(), "q to close"];
    let lines = &lines[..lines.len().min(area.height as usize)];
    let top = area.y + (area.height - lines.len() as u16) / 2;
    for (i, text) in lines.iter().enumerate() {
        let cut = crate::render::truncate(text, area.width as usize, unicode);
        let w = (crate::render::width(&cut) as u16).min(area.width);
        line_at(
            frame,
            area,
            top + i as u16,
            area.x + (area.width - w) / 2,
            vec![ratatui::text::Span::styled(cut, warn)],
        );
    }
}

#[cfg(test)]
mod tests;
