//! TASKS: the grouped list and its selected task.

use ratatui::style::Style as RtStyle;
use ratatui::text::{Line, Span};

use super::fit::{empty, more_line, window};
use super::styles::Styles;
use super::{Cursor, PanelCtx};
use crate::tui::dashboard::model::{self, Dashboard, Sort, TaskGroup};
use crate::tui::task_row as row;

/// The TASKS panel: one list, grouped by project, each row the shared task
/// row (D312).
///
/// Five panels folded in here (D80). What each of them selected on is the
/// row's right edge now — the running clock, `blocked`, `! overdue` or the
/// deadline in `due_cell`'s words — and what was RECENT is a sort, cycled
/// with `s`. The selected row takes the room its title needs and one quieter
/// line of context under it; every other row is one line, so the queue stays
/// a list the eye can run down.
pub(super) fn tasks_body(dash: &Dashboard, ctx: &PanelCtx, cursor: Cursor) -> Vec<Line<'static>> {
    let (s, w, height, unicode) = (&ctx.s, ctx.w, ctx.height, ctx.unicode());
    let t = &dash.tasks;
    if t.total == 0 {
        return empty("nothing open — everything is done or waiting", ctx);
    }

    // The drawn body is headings and rows interleaved, but the CURSOR walks
    // rows only, so the window is computed over rows and the headings are laid
    // in around whatever it chose.
    //
    // Headings are dropped entirely when they would cost more than they say. A
    // panel with one row of space spent it on `▍ work — 5 open` and drew no
    // task at all, which is a heading for nothing: the group's whole meaning is
    // the rows under it. Half the panel is the line — below that the rows win,
    // and the project is still on every row's own group when the panel grows.
    //
    // The panel's selection keeps its room while focus is elsewhere, so Tab
    // moves the cursor between panels without reflowing either of them; only
    // the marker and the band follow focus.
    let fit = tasks_fit(t, w, height);
    let (headings, start, room, hidden) = tasks_window(t, &fit, height, cursor.row);
    let look = row::Look::of(ctx.theme, ctx.caps);

    let mut out: Vec<Line<'static>> = Vec::new();
    let mut idx = 0usize; // the row index the cursor is expressed in
    for g in &t.groups {
        let first = idx;
        let last = idx + g.rows.len();
        idx = last;
        // A group entirely above or below the window contributes nothing —
        // not even its heading, which would otherwise announce a project whose
        // rows are all off screen.
        if last <= start || first >= start + room {
            continue;
        }
        if headings {
            out.push(group_heading(g, s, w, unicode));
        }
        for (n, task) in g.rows.iter().enumerate() {
            let at = first + n;
            if at < start || at >= start + room {
                continue;
            }
            let on = at == cursor.row;
            let lines = row::lines(&task.row, on, on && cursor.shown, &fit, &look, unicode);
            for (line, ground) in lines {
                let band = match ground {
                    row::Ground::Plain => None,
                    row::Ground::Selected => Some(s.selected),
                    // Only the band's ground: the context line's words
                    // keep their own colours (task #153).
                    row::Ground::Context => Some(RtStyle {
                        bg: s.context.bg,
                        ..RtStyle::default()
                    }),
                };
                out.push(match band {
                    Some(b) => Line::from(crate::tui::band(line.spans, b, w)),
                    None => line,
                });
            }
        }
    }
    if let Some(line) = more_line(hidden, s, w, unicode) {
        out.push(line);
    }
    out
}

/// How the TASKS rows are laid out in a body `w` cells wide and `height`
/// rows tall (D312). One cell short of the panel, so a deadline does not run
/// into the panel's right rule; the selected title may take at most half the
/// panel, because the neighbours are what the reader is choosing between.
fn tasks_fit(t: &model::Tasks, w: usize, height: u16) -> row::Fit {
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
/// [`tasks_body`] and [`tasks_range`] use. The selected row's extra lines
/// come out of the viewport BEFORE it is placed, so a selection near the
/// bottom scrolls far enough to show its whole title and its context.
fn tasks_window(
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

/// The rows the list shows, 1-based and inclusive, at this height with the
/// cursor on `row`: what the narrow rung's closing rule reads as `1–8 of 14`
/// (D313). `(0, 0)` on an empty list. `width` is the body's, because the
/// selected row's height, and so the window, depends on it (D312).
pub fn tasks_range(dash: &Dashboard, width: u16, height: u16, at: usize) -> (usize, usize) {
    let t = &dash.tasks;
    if t.total == 0 {
        return (0, 0);
    }
    let fit = tasks_fit(t, width as usize, height);
    let (_, start, room, _) = tasks_window(t, &fit, height, at);
    (start + 1, start + room)
}

/// `▍ fin-9695 — 5 open · 1 overdue`, the heading over one project's rows.
///
/// The same shape `agenda` gives a day heading, and for the same reason: a
/// group that is not announced is a change of subject the reader has to infer
/// from the rows themselves.
fn group_heading(g: &TaskGroup, s: &Styles, w: usize, unicode: bool) -> Line<'static> {
    let bar = if unicode { "▍" } else { "|" };
    let name = g.project().unwrap_or("(no project)").to_string();
    let mut tail = format!(" — {} open", g.rows.len());
    if g.overdue > 0 {
        tail.push_str(&format!(" · {} overdue", g.overdue));
    }
    Line::from(vec![
        // Two cells of nothing, so the heading starts where the cursor column
        // does and the bar sits above the rail rather than beside it.
        Span::styled("  ".to_string(), s.muted),
        Span::styled(format!("{bar} "), s.muted),
        Span::styled(
            row::cut(&name, w.saturating_sub(row::cells(&tail) + 2), unicode),
            s.project,
        ),
        Span::styled(tail, if g.overdue > 0 { s.overdue } else { s.muted }),
    ])
}
