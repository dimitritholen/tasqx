//! Which rows of the list are on screen.

use super::fit::window;
use crate::tui::dashboard::model::{self, Sort};
use crate::tui::task_row as row;

/// How the TASKS rows are laid out in a body `w` cells wide and `height`
/// rows tall (D312). One cell short of the panel, so a deadline does not run
/// into the panel's right rule; the selected title may take at most half the
/// panel, because the neighbours are what the reader is choosing between.
pub(super) fn tasks_fit(t: &model::Tasks, w: usize, height: u16) -> row::Fit {
    let h = height as usize;
    row::Fit {
        width: w.saturating_sub(1),
        cols: t.cols,
        title_lines: (h / 2).max(1),
        context: h >= 3,
        // The group headings already name it.
        project: false,
    }
}

/// `(headings drawn, first row, rows drawn, rows hidden below)` for the list
/// in `height` body rows with the cursor on `at` — the one viewport both
/// the closed and the open list use. The selected row's extra lines
/// come out of the viewport BEFORE it is placed, so a selection near the
/// bottom scrolls far enough to show its whole title and its context.
pub(super) fn tasks_window(
    t: &model::Tasks,
    fit: &row::Fit,
    height: u16,
    at: usize,
) -> (bool, usize, usize, usize) {
    let extra = t
        .groups
        .iter()
        .flat_map(|g| &g.rows)
        .nth(at)
        .map_or(0, |task| row::height(&task.row, true, fit) - 1);
    let rows_in = |h: usize| h.saturating_sub(extra).max(1);
    let headings = t.sort != Sort::Touched && height as usize > t.groups.len() * 2;
    if !headings {
        let (start, room, hidden) = window(at, t.total, rows_in(height as usize));
        return (false, start, room, hidden);
    }
    // A heading row for each group the window shows, and only those: set
    // aside for every group, the rows of the groups below the fold stayed
    // blank under `…N more`. Fewer rows never show more groups, so the
    // smallest count that covers the window it leaves is the answer, found
    // by stepping up one at a time (a jump can overshoot it).
    let mut reserved = 1;
    loop {
        let visible_rows = rows_in((height as usize).saturating_sub(reserved));
        let (start, room, hidden) = window(at, t.total, visible_rows);
        if groups_in(t, start, room) <= reserved || reserved >= t.groups.len() {
            return (true, start, room, hidden);
        }
        reserved += 1;
    }
}

/// How many groups have a row in `[start, start + room)`.
fn groups_in(t: &model::Tasks, start: usize, room: usize) -> usize {
    let mut first = 0;
    t.groups
        .iter()
        .filter(|g| {
            let (a, b) = (first, first + g.rows.len());
            first = b;
            b > start && a < start + room
        })
        .count()
}
