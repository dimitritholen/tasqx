//! That a key strip is whole, and wastes no room, at every width.

use ratatui::style::Style;

use crate::render::width;
use crate::tui::{key_bar, Key};

/// The words of each hint in `table`, as a strip draws them.
fn hints(table: &[Key], unicode: bool) -> Vec<String> {
    let one = |k: &Key| {
        let strip = key_bar(
            &[*k],
            200,
            None,
            Style::default(),
            Style::default(),
            unicode,
        );
        let text: String = strip.iter().map(|s| s.content.as_ref()).collect();
        text.trim().to_string()
    };
    table
        .iter()
        .filter(|k| k.footer.is_some())
        .map(one)
        .collect()
}

/// The strip of `table` as text, `position` at its right end.
pub(crate) fn strip(
    table: &[Key],
    cols: u16,
    position: Option<(usize, usize, usize)>,
    unicode: bool,
) -> String {
    let plain = Style::default();
    key_bar(table, cols, position, plain, plain, unicode)
        .iter()
        .map(|s| s.content.as_ref())
        .collect()
}

/// The strip at `cols` is `hints`, whole, in the table's order and three cells
/// apart, inside the window. No hint is left out that would still have
/// fitted: the last one needs no gutter after it (task #167).
fn assert_whole(state: &str, bare: &str, hints: &[String], cols: u16) {
    let text = bare.trim();
    let drawn: Vec<&str> = text.split("   ").filter(|h| !h.is_empty()).collect();
    let mut rest = hints.iter();
    assert!(
        drawn.iter().all(|d| rest.any(|h| h == d)),
        "{state} at {cols}: {bare:?} is not whole hints in order"
    );
    assert!(width(bare) <= cols as usize, "{state} at {cols}: {bare:?}");
    let gutter = if drawn.is_empty() { 0 } else { 3 };
    for left in hints.iter().filter(|h| !drawn.contains(&h.as_str())) {
        assert!(
            1 + width(text) + gutter + width(left) > cols as usize,
            "{state} at {cols}: {left:?} fits after {bare:?}"
        );
    }
}

/// `1-9 of 40` is inside the window and keeps its distance from the last hint.
fn assert_position_apart(state: &str, placed: &str, cols: u16) {
    let at = placed.rfind('1').expect("the position is on the strip");
    let before = &placed[..at];
    let apart = before.trim().is_empty() || before.ends_with("   ");
    let fits = width(placed) <= cols as usize;
    assert!(apart && fits, "{state} at {cols}: {placed:?}");
}

/// The strip of `table` is whole at every width, with Unicode and without,
/// and with a position at its end.
pub(crate) fn assert_strip_is_whole(state: &str, table: &[Key]) {
    for unicode in [true, false] {
        let hints = hints(table, unicode);
        for cols in 12..=200u16 {
            assert_whole(state, &strip(table, cols, None, unicode), &hints, cols);
            let placed = strip(table, cols, Some((0, 9, 40)), unicode);
            assert_position_apart(state, &placed, cols);
        }
    }
}
