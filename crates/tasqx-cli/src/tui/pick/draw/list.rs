//! The list: its header, its label, and its rows with the open task among
//! them.

use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::Frame;

use super::super::app::App;
use crate::render;
use crate::tui::list::{no_match, Mode};
use crate::tui::task_row::{self, Ground};
use crate::tui::{self, Surface};

type Sty<'a> = &'a dyn Fn(&str) -> Style;

pub(super) fn draw(app: &App, sty: Sty, surface: &Surface, frame: &mut Frame) {
    let area = frame.area();
    let w = area.width as usize;
    tui::line_at(frame, area, area.y, area.x, header(app, sty, w));
    if app.ls.matches.is_empty() {
        for (y, line) in (area.y + 2..).zip(nothing(app, sty, w)) {
            tui::line_at(frame, area, y, area.x, line);
        }
        return;
    }
    tui::line_at(frame, area, area.y + 2, area.x, label(app, sty, w));
    for (y, (line, ground)) in (area.y + 3..).zip(rows(app, w)) {
        tui::line_at(frame, area, y, area.x + 1, line.spans);
        let band = Rect {
            y,
            height: 1,
            ..area
        };
        match ground {
            Ground::Selected => surface.paint_selected(frame, band),
            Ground::Context => surface.paint_context(frame, band),
            Ground::Plain => {}
        }
    }
}

/// One line: the name of the screen, the question that was asked (the filter),
/// and then either what the answer holds, `list`'s own summary, non-zero facts
/// only, fitted by dropping from the right (rules 8 and 9), or the query and
/// how much of the list it kept. The query lives here rather than on a line of
/// its own, so the list does not move when a search opens (the memory
/// browser's lesson).
fn header(app: &App, sty: Sty, w: usize) -> Vec<Span<'static>> {
    let name = if app.choose { "work" } else { "pick" };
    let mut head = vec![
        Span::raw(" "),
        Span::styled(name, sty("header")),
        Span::raw("   "),
    ];
    let room = w.saturating_sub(1 + name.len() + 3 + 1);
    if app.ls.mode == Mode::Search || !app.ls.query.is_empty() {
        // The memory browser's search line too: one function fits both.
        head.extend(tui::search_spans(
            &tui::SearchLine {
                filter: &app.filter,
                query: &app.ls.query,
                searching: app.ls.mode == Mode::Search,
                kept: app.ls.matches.len(),
                total: app.rows.len(),
            },
            room,
            sty("accent"),
            sty("muted"),
            app.caps.unicode,
        ));
    } else {
        head.extend(tui::painted_line(&app.summary_at(room)).spans);
    }
    head
}

/// What an empty list says.
fn nothing(app: &App, sty: Sty, w: usize) -> Vec<Vec<Span<'static>>> {
    let unicode = app.caps.unicode;
    let n = app.rows.len();
    if n == 0 {
        let msg = render::truncate("Nothing to pick.", w.saturating_sub(3), unicode);
        return vec![vec![Span::raw("   "), Span::styled(msg, sty("muted"))]];
    }
    no_match(
        &app.ls.query,
        app.ls.mode == Mode::Search,
        &format!("{n} {}", if n == 1 { "task" } else { "tasks" }),
        w,
        sty("accent"),
        sty("muted"),
        unicode,
    )
}

/// A quiet label where `list`'s column headings were: the rows carry no columns
/// to name any more (D312), and the order is the one thing about them the
/// header does not already say. The chooser's label is not quiet: Enter
/// launches an agent there, and the same rows only read in `pick`, so it says
/// so before the key is pressed (D320).
fn label(app: &App, sty: Sty, w: usize) -> Vec<Span<'static>> {
    let (label, style) = if app.choose {
        ("CHOOSE A TASK TO LAUNCH", sty("header"))
    } else {
        ("TASKS", sty("table.label"))
    };
    let label = render::truncate(label, w.saturating_sub(2), app.caps.unicode);
    // A query ranks by how well each task matches, not by urgency.
    let order = if app.ls.query.is_empty() {
        "by urgency"
    } else {
        "by match"
    };
    let gap = w.saturating_sub(2 + render::width(&label) + render::width(order));
    let mut spans = vec![Span::raw(" "), Span::styled(label, style)];
    if gap >= 3 {
        spans.push(Span::raw(" ".repeat(gap)));
        spans.push(Span::styled(order, sty("table.label")));
    }
    spans
}

/// The lines under the label: the shared rows, and under the selected one the
/// text of the open task. The selected row's extra lines come out of the
/// viewport before it is placed, so a selection at the bottom scrolls far
/// enough to show all of itself.
fn rows(app: &App, w: usize) -> Vec<(Line<'static>, Ground)> {
    let height = app.list_rows();
    // One margin cell at each side of the frame being drawn.
    let fit = task_row::Fit {
        width: w.saturating_sub(2),
        ..app.fit()
    };
    let look = task_row::Look::of(&app.theme, &app.caps);
    let (first, _) = app.viewport();
    let mut out: Vec<(Line<'static>, Ground)> = Vec::new();
    let mut under = 0;
    for (n, &i) in app.ls.matches.iter().enumerate().skip(first) {
        if out.len() >= height {
            break;
        }
        let on = n == app.ls.cursor;
        let facts = &app.facts[i];
        out.extend(task_row::lines(
            facts,
            on,
            on,
            &fit,
            &look,
            app.caps.unicode,
        ));
        if on {
            under = out.len();
        }
    }
    if let Some(place) = app.place() {
        let text = place.lines(&app.text(), app.ls.scroll, fit.indent());
        out.splice(under..under, text.into_iter().map(|l| (l, Ground::Plain)));
        out.drain(..place.shift);
    }
    out.truncate(height);
    out
}
