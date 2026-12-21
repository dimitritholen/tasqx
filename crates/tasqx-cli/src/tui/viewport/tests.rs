//! The highlighted row is always one that is drawn.

use super::*;

/// The viewport invariant, exhaustively: whatever the cursor, the length of
/// the list and the number of body rows, the highlighted entry is inside the
/// window that gets drawn.
///
/// Asserted over every combination rather than at a few sizes, because the
/// bug it replaces was invisible at every size the screens' other render
/// tests use — each fixture fits its own body — and appeared only when the
/// list outgrew the area. The two halves are what "on screen" means:
/// `start <= cursor` (the marker is not above the window) and
/// `cursor - start < height` (not below it).
///
/// It lives here rather than beside one screen because the function does:
/// `pick` and `settings` had the same bug, and only one of them got the fix.
#[test]
fn the_cursor_is_always_inside_the_viewport() {
    for len in 1..40usize {
        for height in 1..24usize {
            for cursor in 0..len {
                let start = first_visible(cursor, len, height);
                assert!(
                    start <= cursor,
                    "len {len} height {height} cursor {cursor}: window starts at {start}, \
                         below the cursor — the marker is off the top"
                );
                assert!(
                    cursor - start < height,
                    "len {len} height {height} cursor {cursor}: window starts at {start}, \
                         so the cursor is {} rows past the bottom",
                    cursor - start - height + 1
                );
                // And the window may not run off the end of the list, which
                // would draw blank rows under the last entry.
                assert!(
                    start + height <= len || start == 0,
                    "len {len} height {height} cursor {cursor}: window {start}..{} overruns",
                    start + height
                );
            }
        }
    }
}
