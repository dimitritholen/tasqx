//! One frame of the browser.

use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use super::app::App;
use super::keys::{keys_for, CHOOSE_HELP, HELP};
use crate::render;
use crate::tui::list::{no_match, Mode};
use crate::tui::{self, rt_style};

/// Draw the screen. Decides nothing: `App` made every choice, and every colour
/// comes from the theme at the terminal's real depth, through the printed
/// renderers wherever a task is drawn.
pub fn render(app: &App, frame: &mut Frame) {
    let area = frame.area();
    if area.height == 0 || area.width == 0 {
        return;
    }
    let sty = |role: &str| rt_style(app.theme.role(role), &app.caps);
    let surface = tui::Surface::of(&app.theme, &app.caps);
    surface.paint_canvas(frame);
    if tui::too_small(frame, tui::FLOOR, sty("warn"), app.caps.unicode) {
        return;
    }
    if app.help.is_open() {
        let help = if app.choose { &CHOOSE_HELP } else { &HELP };
        tui::help::draw(frame, help, &app.help, &sty, &surface, app.caps.unicode);
        return;
    }
    match app.ls.mode {
        Mode::Detail => draw_detail(app, frame, area),
        Mode::List | Mode::Search => draw_list(app, &sty, &surface, frame, area),
    }

    // The key bar: always the bottom row, always the table for the mode on
    // screen. A bar that said `j/k move` while j was typing into the query
    // would be describing a different screen.
    let foot = Rect {
        y: area.bottom() - 1,
        height: 1,
        ..area
    };
    let mut spans = vec![Span::raw(" ")];
    if let Some(why) = &app.status {
        // Why the last key did nothing, in place of the bar until the next key.
        spans.push(Span::styled(
            render::truncate(
                why,
                (area.width as usize).saturating_sub(1),
                app.caps.unicode,
            ),
            sty("warn"),
        ));
        frame.render_widget(Paragraph::new(Line::from(spans)), foot);
        return;
    }
    // Where the card is, when it is longer than the screen: `tui::key_bar`
    // measures that number first, so the hints give way to it.
    let position = (app.ls.mode == Mode::Detail).then(|| {
        let card = app.card().len();
        (app.ls.scroll, app.detail_rows(), card)
    });
    surface.paint_strip(frame, foot);
    let spans = tui::key_bar(
        keys_for(app),
        area.width,
        position,
        surface.key,
        surface.keys,
        app.caps.unicode,
    );
    frame.render_widget(Paragraph::new(Line::from(spans)), foot);
}

fn draw_list(
    app: &App,
    sty: &dyn Fn(&str) -> ratatui::style::Style,
    surface: &tui::Surface,
    frame: &mut Frame,
    area: Rect,
) {
    let w = area.width as usize;
    let unicode = app.caps.unicode;

    // One line: the name of the screen, the question that was asked (the
    // filter), and then either what the answer holds — `list`'s own summary,
    // non-zero facts only, fitted by dropping from the right (rules 8 and 9)
    // — or the query and how much of the list it kept. The query lives here
    // rather than on a line of its own, so the list does not move when a
    // search opens (the memory browser's lesson).
    let name = if app.choose { "work" } else { "pick" };
    let mut head = vec![
        Span::raw(" "),
        Span::styled(name, sty("header")),
        Span::raw("   "),
    ];
    let lead_w = 1 + name.len() + 3;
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
            w.saturating_sub(lead_w + 1),
            sty("accent"),
            sty("muted"),
            unicode,
        ));
    } else {
        let summary = app.summary_at(w.saturating_sub(lead_w + 1));
        head.extend(tui::painted_line(&summary).spans);
    }
    tui::line_at(frame, area, area.y, area.x, head);

    if app.ls.matches.is_empty() {
        let lines = if app.rows.is_empty() {
            let msg = render::truncate("Nothing to pick.", w.saturating_sub(3), unicode);
            vec![vec![Span::raw("   "), Span::styled(msg, sty("muted"))]]
        } else {
            let n = app.rows.len();
            no_match(
                &app.ls.query,
                app.ls.mode == Mode::Search,
                &format!("{n} {}", if n == 1 { "task" } else { "tasks" }),
                w,
                sty("accent"),
                sty("muted"),
                unicode,
            )
        };
        for (y, line) in (area.y + 2..).zip(lines) {
            tui::line_at(frame, area, y, area.x, line);
        }
        return;
    }

    // A quiet label where `list`'s column headings were: the rows carry no
    // columns to name any more (D312), and the order is the one thing about
    // them the header does not already say. The chooser's label is not
    // quiet: Enter launches an agent there, and the same rows only read in
    // `pick`, so it says so before the key is pressed (D320).
    let (label, label_style) = if app.choose {
        ("CHOOSE A TASK TO LAUNCH", sty("header"))
    } else {
        ("TASKS", sty("table.label"))
    };
    let label = render::truncate(label, w.saturating_sub(2), unicode);
    // A query ranks by how well each task matches, not by urgency.
    let order = if app.ls.query.is_empty() {
        "by urgency"
    } else {
        "by match"
    };
    let gap = w.saturating_sub(2 + render::width(&label) + render::width(order));
    let mut spans = vec![Span::raw(" "), Span::styled(label, label_style)];
    if gap >= 3 {
        spans.push(Span::raw(" ".repeat(gap)));
        spans.push(Span::styled(order, sty("table.label")));
    }
    tui::line_at(frame, area, area.y + 2, area.x, spans);

    // One margin cell at each side, then the shared row. The selected row's
    // extra lines come out of the viewport before it is placed, so a
    // selection at the bottom scrolls far enough to show all of itself.
    let rows = app.list_rows();
    let fit = tui::task_row::Fit {
        width: w.saturating_sub(2),
        ..app.fit()
    };
    let look = tui::task_row::Look::of(&app.theme, &app.caps);
    let top = area.y + 3;
    let bottom = top + rows as u16;
    let (first, _) = app.viewport();
    let mut y = top;
    for (n, &i) in app.ls.matches.iter().enumerate().skip(first) {
        if y >= bottom {
            break;
        }
        let on = n == app.ls.cursor;
        for (line, ground) in tui::task_row::lines(&app.facts[i], on, on, &fit, &look, unicode) {
            if y >= bottom {
                break;
            }
            tui::line_at(frame, area, y, area.x + 1, line.spans);
            let band = Rect {
                y,
                height: 1,
                ..area
            };
            match ground {
                tui::task_row::Ground::Selected => surface.paint_selected(frame, band),
                tui::task_row::Ground::Context => surface.paint_context(frame, band),
                tui::task_row::Ground::Plain => {}
            }
            y += 1;
        }
    }
}

fn draw_detail(app: &App, frame: &mut Frame, area: Rect) {
    let rows = app.detail_rows();
    for (r, line) in app.card().iter().skip(app.ls.scroll).take(rows).enumerate() {
        let mut spans = vec![Span::raw(" ")];
        spans.extend(tui::painted_line(line).spans);
        tui::line_at(frame, area, area.y + r as u16, area.x, spans);
    }
}
