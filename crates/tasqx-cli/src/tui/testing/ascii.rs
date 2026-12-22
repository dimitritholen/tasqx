//! A screen on a terminal without Unicode, read cell by cell.

use ratatui::backend::TestBackend;
use ratatui::{Frame, Terminal};

use super::harbor::rows_of;
use crate::theme::{Caps, ColorDepth};

/// A legacy console: sixteen colours and no Unicode.
pub(crate) const ASCII: Caps = Caps {
    depth: ColorDepth::Ansi16,
    ansi: true,
    unicode: false,
};

/// Every rung of the dashboard's layout, the sizes the other screens are
/// judged at, their floor, and two windows under every floor.
pub(crate) const SIZES: [(u16, u16); 12] = [
    (160, 44),
    (120, 36),
    (120, 32),
    (96, 28),
    (80, 24),
    (60, 20),
    (60, 16),
    (56, 16),
    (56, 14),
    (40, 12),
    (40, 10),
    (12, 3),
];

/// Nothing `render` draws is outside ASCII, whatever the window: every cell of
/// the whole frame, so a new mark cannot slip in beside the ones a list of
/// known marks names (task #165). The data drawn must be ASCII itself.
pub(crate) fn assert_ascii(what: &str, mut render: impl FnMut((u16, u16), &mut Frame)) {
    for (w, h) in SIZES {
        let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
        term.draw(|f| render((w, h), f)).unwrap();
        let rows = rows_of(term.backend().buffer());
        let bad: Vec<&String> = rows.iter().filter(|r| !r.is_ascii()).collect();
        assert!(
            bad.is_empty(),
            "{what} at {w}x{h} draws {bad:#?} in:\n{}",
            rows.join("\n")
        );
    }
}

/// A help taller than the window is ASCII from its first line to its last.
/// `render` presses `j` first when told to, and gives back how far the help is
/// scrolled: the draw is what tells the help its bound, so a key pressed
/// before one closes it instead (task #262).
pub(crate) fn assert_scrolled_ascii(what: &str, mut render: impl FnMut(bool, &mut Frame) -> usize) {
    let (w, h) = (40, 12);
    let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
    let mut at = None;
    loop {
        let mut now = 0;
        term.draw(|f| now = render(at.is_some(), f)).unwrap();
        let rows = rows_of(term.backend().buffer());
        assert!(rows.iter().all(|r| r.is_ascii()), "{what}: {rows:#?}");
        if at.is_some_and(|before| now <= before) {
            break;
        }
        at = Some(now);
    }
    assert!(at > Some(0), "{what} never scrolled");
}
