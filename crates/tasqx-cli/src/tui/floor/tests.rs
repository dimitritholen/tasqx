//! The message fits the smallest window.

use super::*;

/// The warning at one and two columns: the size line is cut to the width
/// rather than to a mark wider than it, and nothing underflows.
#[test]
fn the_warning_draws_in_a_one_or_two_column_window() {
    use ratatui::backend::TestBackend;
    for w in 1..=3u16 {
        for unicode in [false, true] {
            let mut term = ratatui::Terminal::new(TestBackend::new(w, 5)).unwrap();
            term.draw(|f| {
                draw_too_small(f, FLOOR, ratatui::style::Style::default(), unicode);
            })
            .unwrap();
        }
    }
    assert_eq!(crate::render::truncate("window too small", 2, false), "..");
    assert_eq!(crate::render::truncate("window too small", 1, false), ".");
}
