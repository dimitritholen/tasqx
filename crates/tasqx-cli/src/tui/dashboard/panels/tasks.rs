//! TASKS: the grouped list and its selected task.

use ratatui::style::Style as RtStyle;
use ratatui::text::{Line, Span};

use super::fit::{empty, more_line};
use super::styles::Styles;
use super::tasks_window::{tasks_fit, tasks_window};
use super::{Cursor, Open, PanelCtx};
use crate::tui::dashboard::model::{self, Dashboard, TaskGroup};
use crate::tui::reader::{place, Origin, Sheet};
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
    let t = &dash.tasks;
    if t.total == 0 {
        return empty("nothing open — everything is done or waiting", ctx);
    }
    let shown = shown(t, ctx, cursor);
    let mut out: Vec<Line<'static>> = shown.lines.into_iter().map(|(l, _)| l).collect();
    out.extend(more_line(shown.hidden, &ctx.s, ctx.w, ctx.unicode()));
    out
}

/// The list with the task under the cursor open: its text below its row, the
/// neighbours that still fit around it, and the count of the ones below.
pub(super) fn tasks_open(
    dash: &Dashboard,
    ctx: &PanelCtx,
    cursor: Cursor,
    open: &Open,
) -> (Vec<Line<'static>>, Seen, Origin) {
    let t = &dash.tasks;
    let shown = shown(t, ctx, cursor);
    let fit = tasks_fit(t, ctx.w, ctx.height);
    let sheet = Sheet {
        width: fit.width.saturating_sub(fit.indent()),
        title: row_at(t, cursor.row).is_some_and(|task| fit.cuts_title(&task.row)),
    };
    let text = open.card.lines(&open.paper, sheet);
    let (above, own) = (shown.at.start, shown.at.len());
    // The line that counts what is hidden below comes out of the room the
    // reader is given, or it would be drawn over the last line of the text.
    let height = ctx.height as usize;
    let after = t.total - cursor.row - 1;
    let whole = above + own + text.len() + 2 + after;
    let counts = height >= MIN_COUNTED && after > 0 && whole > height;
    let room = height - usize::from(counts);
    let place = place(room, above, own, text.len());
    let mut lines = shown.lines;
    let under = shown.at.end;
    let laid = (text.len(), place.view);
    let origin = open.origin_in(sheet, laid);
    let at = origin.line_in(laid);
    let read = place.lines(&text, at, fit.indent());
    lines.splice(under..under, read.into_iter().map(|l| (l, None)));
    lines.drain(..place.shift);
    lines.truncate(room);
    let rows = || lines.iter().filter_map(|(_, at)| *at);
    let (first, last) = (rows().min().unwrap_or(0), rows().max().unwrap_or(0));
    let mut out: Vec<Line<'static>> = lines.into_iter().map(|(l, _)| l).collect();
    if counts {
        out.extend(more_line(t.total - last - 1, &ctx.s, ctx.w, ctx.unicode()));
    }
    let seen = Seen {
        range: (first + 1, last + 1),
        view: place.view,
        lines: text.len(),
        at,
        sheet: Some(sheet),
    };
    (out, seen, origin)
}

/// Shorter than this, the open list spends every line on tasks and text.
const MIN_COUNTED: usize = 8;

/// What one frame of the open list showed, which the keys scroll by and the
/// strip and the closing rule count from.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Seen {
    /// The first and last task on screen, 1-based.
    pub range: (usize, usize),
    /// Lines of the text shown, and lines it has.
    pub view: usize,
    pub lines: usize,
    /// The line of the text the frame starts on.
    pub at: usize,
    /// What the text was laid out on.
    pub(in crate::tui::dashboard) sheet: Option<Sheet>,
}

/// The rows on screen while nothing is open.
struct Shown {
    /// Each line, and the row it belongs to; a heading belongs to none.
    lines: Vec<(Line<'static>, Option<usize>)>,
    /// The selected task's lines.
    at: std::ops::Range<usize>,
    /// Rows below the last one shown.
    hidden: usize,
}

fn row_at(t: &model::Tasks, at: usize) -> Option<&model::Task> {
    t.groups.iter().flat_map(|g| &g.rows).nth(at)
}

/// The drawn body is headings and rows interleaved, but the CURSOR walks rows
/// only, so the window is computed over rows and the headings are laid in
/// around whatever it chose.
///
/// Headings are dropped entirely when they would cost more than they say. A
/// panel with one row of space spent it on `▍ work — 5 open` and drew no task
/// at all, which is a heading for nothing: the group's whole meaning is the
/// rows under it. Half the panel is the line — below that the rows win, and the
/// project is still on every row's own group when the panel grows.
///
/// The panel's selection keeps its room while focus is elsewhere, so Tab moves
/// the cursor between panels without reflowing either of them; only the marker
/// and the band follow focus.
fn shown(t: &model::Tasks, ctx: &PanelCtx, cursor: Cursor) -> Shown {
    let fit = tasks_fit(t, ctx.w, ctx.height);
    let (headings, start, room, hidden) = tasks_window(t, &fit, ctx.height, cursor.row);
    let look = row::Look::of(ctx.theme, ctx.caps);
    let mut out = Shown {
        lines: Vec::new(),
        at: 0..0,
        hidden,
    };
    let mut first = 0usize; // the row index the cursor is expressed in
    for g in &t.groups {
        let last = first + g.rows.len();
        // A group entirely above or below the window contributes nothing —
        // not even its heading, which would otherwise announce a project whose
        // rows are all off screen.
        let (from, to) = (first.max(start), last.min(start + room));
        if from < to && headings {
            out.lines
                .push((group_heading(g, &ctx.s, ctx.w, ctx.unicode()), None));
        }
        for at in from..to {
            let on = at == cursor.row;
            let was = out.lines.len();
            let facts = &g.rows[at - first].row;
            let lines = row::lines(facts, on, on && cursor.shown, &fit, &look, ctx.unicode());
            out.lines
                .extend(lines.into_iter().map(|l| (banded(l, ctx), Some(at))));
            if on {
                out.at = was..out.lines.len();
            }
        }
        first = last;
    }
    out
}

/// A row's line on the ground it takes.
fn banded((line, ground): (Line<'static>, row::Ground), ctx: &PanelCtx) -> Line<'static> {
    let band = match ground {
        row::Ground::Plain => return line,
        row::Ground::Selected => ctx.s.selected,
        // Only the band's ground: the context line's words keep their own
        // colours (task #153).
        row::Ground::Context => RtStyle {
            bg: ctx.s.context.bg,
            ..RtStyle::default()
        },
    };
    Line::from(crate::tui::band(line.spans, band, ctx.w))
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
