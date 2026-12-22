//! What holds of the frame whatever mode it draws.

use super::super::tests::{all_text, app, draw_at};

/// Under `tui::FLOOR` the screen draws the "window too small" lines and
/// nothing else (owner ruling 2026-12-20).
#[test]
fn under_the_floor_the_screen_says_the_window_is_too_small() {
    let a = app();
    let text = all_text(&draw_at(&a, 60, 11));
    assert!(
        text.contains("window too small") && text.contains("60x11 · needs 40x12"),
        "{text}"
    );
    assert!(!all_text(&draw_at(&a, 60, 12)).contains("too small"));
}
