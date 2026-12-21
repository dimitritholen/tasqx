//! Drawing the memory browser.

use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style as RtStyle};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use super::body::{DocLine, Ink};
use super::keys::{keys_for, HELP};
use super::{App, Doc};
use crate::render;
use crate::theme::{Caps, Theme};
use crate::tui::browser::{fit_units, range, Row, RowInk};
use crate::tui::list::Mode;
use crate::tui::{self, line_at, rt_style, task_row};

/// Draw the screen. Decides nothing: `App` made every choice.
pub fn render(app: &App, theme: &Theme, caps: &Caps, frame: &mut Frame) {
    let sty = |role: &str| rt_style(theme.role(role), caps);
    let area = frame.area();
    let surface = tui::Surface::of(theme, caps);
    surface.paint_canvas(frame);
    if tui::too_small(
        frame,
        tui::FLOOR,
        rt_style(theme.role("warn"), caps),
        caps.unicode,
    ) {
        return;
    }
    if area.height == 0 || area.width == 0 {
        return;
    }
    if app.help.is_open() {
        tui::help::draw(frame, &HELP, &app.help, &sty, &surface, caps.unicode);
        return;
    }
    match app.ls.mode {
        Mode::Detail => draw_detail(app, &sty, frame, area),
        Mode::List | Mode::Search => {
            let ink = RowInk {
                theme,
                caps,
                surface: &surface,
            };
            draw_list(app, &ink, frame, area)
        }
    }

    // The key bar: always the bottom row, always the table for the mode on
    // screen. A bar that said `j/k move` while j was typing into the query
    // would be describing a different screen.
    let foot = Rect {
        y: area.bottom() - 1,
        height: 1,
        ..area
    };
    // Where the reader is in a long doc: `tui::key_bar` measures it first,
    // so the hints give way to it (the one bar `pick`'s card uses too).
    let position =
        (app.ls.mode == Mode::Detail).then(|| (app.ls.scroll, app.detail_rows(), app.detail_len()));
    surface.paint_strip(frame, foot);
    let spans = tui::key_bar(
        &keys_for(app),
        area.width,
        position,
        surface.key,
        surface.keys,
        app.unicode,
    );
    frame.render_widget(Paragraph::new(Line::from(spans)), foot);
}

fn ink_style(ink: Ink, sty: &dyn Fn(&str) -> RtStyle) -> RtStyle {
    let plain = RtStyle::default();
    match ink {
        Ink::Text => plain,
        // Four looks that stay apart without colour: bold and underlined,
        // bold, underlined, italic.
        Ink::Heading(1) => sty("header").add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
        Ink::Heading(2) => sty("header").add_modifier(Modifier::BOLD),
        Ink::Heading(3) => plain.add_modifier(Modifier::UNDERLINED),
        Ink::Heading(_) => plain.add_modifier(Modifier::ITALIC),
        Ink::Strong => plain.add_modifier(Modifier::BOLD),
        Ink::Emph => plain.add_modifier(Modifier::ITALIC),
        Ink::Label => sty("table.label"),
        Ink::Quiet => sty("muted"),
        Ink::Code => sty("accent"),
    }
}

fn doc_spans(line: &DocLine, sty: &dyn Fn(&str) -> RtStyle) -> Vec<Span<'static>> {
    line.iter()
        .map(|(ink, text)| Span::styled(text.clone(), ink_style(*ink, sty)))
        .collect()
}

/// The facts line over a body: the project, when it has one, and when the doc
/// was updated.
fn facts(
    doc: &Doc,
    room: usize,
    unicode: bool,
    sty: &dyn Fn(&str) -> RtStyle,
) -> Vec<Span<'static>> {
    let mut units = vec![(format!("updated {}", doc.updated), "table.label")];
    if !doc.project.is_empty() {
        units.insert(0, (doc.project.clone(), "project"));
    }
    let sep = if unicode { "  ·  " } else { "  -  " };
    let mut spans = Vec::new();
    for (text, role) in fit_units(units, room, unicode) {
        if !spans.is_empty() {
            spans.push(Span::styled(sep, sty("muted")));
        }
        spans.push(Span::styled(text, sty(role)));
    }
    spans
}

fn draw_head(app: &App, sty: &dyn Fn(&str) -> RtStyle, frame: &mut Frame, area: Rect) {
    // One line: the name of the screen, then either what the list holds or
    // the query and how much of the list it kept (rule 8: say what the reader
    // cannot count, and only the facts that are there). The query lives here
    // rather than on a line of its own, so the list does not move when a
    // search opens and does not sit under empty rows when none is open.
    let total = app.docs.len();
    let room = (area.width as usize).saturating_sub(1 + 6 + 3);
    let scope = app.scope.as_ref().map(|p| format!("project {p}"));
    let mut head = vec![
        Span::raw(" "),
        Span::styled("memory".to_string(), sty("header")),
        Span::raw("   "),
    ];
    if app.ls.mode == Mode::Search || !app.ls.query.is_empty() {
        // `pick`'s search line too: one function fits both, and the count
        // never gives way (D124).
        head.extend(tui::search_spans(
            &tui::SearchLine {
                filter: scope.as_deref().unwrap_or(""),
                query: &app.ls.query,
                searching: app.ls.mode == Mode::Search,
                kept: app.ls.matches.len(),
                total,
            },
            room,
            sty("accent"),
            sty("muted"),
            app.unicode,
        ));
    } else {
        let mut facts = vec![format!(
            "{total} {}",
            if total == 1 { "doc" } else { "docs" }
        )];
        match (scope, app.projects()) {
            (Some(p), _) => facts.push(p),
            (None, 0) => {}
            (None, 1) => facts.push("1 project".to_string()),
            (None, n) => facts.push(format!("{n} projects")),
        }
        if let Some(first) = app.docs.first() {
            facts.push(format!("newest {}", first.updated));
        }
        let facts = facts.join(if app.unicode { " · " } else { " - " });
        head.push(Span::styled(
            render::truncate(&facts, room, app.unicode),
            sty("table.label"),
        ));
    }
    line_at(frame, area, area.y, area.x, head);
}

/// The docs, one line each, and the one under the cursor opened: its whole
/// title, and what it says first, under the title or, on a wide screen, in a
/// pane beside the list.
fn draw_list(app: &App, ink: &RowInk, frame: &mut Frame, area: Rect) {
    let sty = |role: &str| ink.sty(role);
    draw_head(app, &sty, frame, area);
    let top = area.y + 2;
    if app.ls.matches.is_empty() {
        let msg = if app.docs.is_empty() {
            "No memory docs yet. `tasqx memory add <title> <body>` stores one.".to_string()
        } else if app.ls.mode == Mode::Search {
            format!(
                "Nothing matches {:?}. Backspace or ctrl-u edits the search.",
                app.ls.query
            )
        } else {
            format!("Nothing matches {:?}. Esc clears the search.", app.ls.query)
        };
        let msg = render::truncate(&msg, (area.width as usize).saturating_sub(4), app.unicode);
        let spans = vec![Span::raw("   "), Span::styled(msg, sty("muted"))];
        line_at(frame, area, top, area.x, spans);
        return;
    }

    let c = app.cols();
    let list = Rect {
        width: c.width as u16,
        ..area
    };
    let order = if app.ls.query.is_empty() {
        "newest first"
    } else {
        "by match"
    };
    ink.label(frame, list, top, "DOCS", order);
    let bottom = top + 1 + app.list_rows() as u16;
    let first = app.first();
    let mut y = top + 1;
    let mut shown = 0;
    for (n, &i) in app.ls.matches.iter().enumerate().skip(first) {
        if y >= bottom {
            break;
        }
        let doc = &app.docs[i];
        let on = n == app.ls.cursor;
        shown += 1;
        let text = if on {
            app.title_lines(doc)
        } else {
            vec![task_row::cut(&doc.title, c.text_w(), app.unicode)]
        };
        let row = Row {
            id: "",
            mark: "",
            text: &text,
            edge: &doc.updated,
            on,
            quiet: false,
        };
        y = ink.row(frame, list, y, &c, &row);
        if on {
            for units in app.preview(doc) {
                ink.context(frame, list, y, c.indent(), units);
                y += 1;
            }
        }
    }
    if let Some(text) = range(first, shown, app.ls.matches.len(), app.unicode) {
        let spans = vec![Span::raw(" "), Span::styled(text, sty("table.label"))];
        line_at(frame, area, area.bottom() - 2, area.x, spans);
    }
    if app.has_pane() {
        draw_pane(app, &sty, frame, area, c.width as u16 + 1);
    }
}

/// The body of the doc under the cursor beside the list. The title is not
/// repeated: it stands whole on the row the pane belongs to.
fn draw_pane(app: &App, sty: &dyn Fn(&str) -> RtStyle, frame: &mut Frame, area: Rect, x: u16) {
    let Some(doc) = app.selected() else { return };
    let (top, rows) = (area.y + 2, app.list_rows() + 1);
    let rule = if app.unicode { "│" } else { "|" };
    for r in 0..rows as u16 {
        let spans = vec![Span::styled(rule, sty("card.frame"))];
        line_at(frame, area, top + r, area.x + x, spans);
    }
    let w = (area.width as usize).saturating_sub(x as usize + 4);
    let mut lines = vec![facts(doc, w, app.unicode, sty), Vec::new()];
    let room = rows - lines.len();
    match app.doc_body(&doc.id, w) {
        Some(body) => {
            let body = &body[app.opening(w)..];
            let fits = body.len() <= room;
            let shown = if fits { room } else { room - 1 };
            lines.extend(body.iter().take(shown).map(|l| doc_spans(l, sty)));
            if !fits {
                let more = format!("{} more lines", body.len() - shown);
                lines.push(vec![Span::styled(more, sty("muted"))]);
            }
        }
        None => lines.push(vec![Span::styled(
            render::truncate(&doc.lead, w, app.unicode),
            sty("muted"),
        )]),
    }
    for (r, spans) in lines.into_iter().enumerate() {
        line_at(frame, area, top + r as u16, area.x + x + 3, spans);
    }
}

fn draw_detail(app: &App, sty: &dyn Fn(&str) -> RtStyle, frame: &mut Frame, area: Rect) {
    let Some(doc) = app.selected() else { return };
    let mut y = area.y;
    for line in app.detail_title() {
        let spans = vec![Span::raw(" "), Span::styled(line, sty("header"))];
        line_at(frame, area, y, area.x, spans);
        y += 1;
    }
    let mut spans = vec![Span::raw(" ")];
    spans.extend(facts(doc, app.detail_width(), app.unicode, sty));
    line_at(frame, area, y, area.x, spans);
    y += 2;
    let body = app.body_lines(app.detail_width());
    let about = app.about();
    let lines = body
        .iter()
        .skip(app.opening(app.detail_width()))
        .chain(about.iter());
    for line in lines.skip(app.ls.scroll).take(app.detail_rows()) {
        let mut spans = vec![Span::raw(" ")];
        spans.extend(doc_spans(line, sty));
        line_at(frame, area, y, area.x, spans);
        y += 1;
    }
}
