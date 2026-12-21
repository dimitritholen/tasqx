//! Drawing the notes browser.

use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style as RtStyle};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use super::keys::HELP;
use super::removal::draw_answer;
use super::{App, Show};
use crate::render;
use crate::theme::{Caps, Theme};
use crate::tui::browser::{range, Row, RowInk};
use crate::tui::list::Mode;
use crate::tui::{self, line_at, rt_style, task_row, Hint, Key};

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
    if area.height < 2 || area.width == 0 {
        return;
    }
    if app.help.is_open() {
        tui::help::draw(frame, &HELP, &app.help, &sty, &surface, caps.unicode);
        return;
    }
    let ink = RowInk {
        theme,
        caps,
        surface: &surface,
    };
    draw_head(app, &sty, frame, area);
    let shown = draw_list(app, &ink, frame, area);

    // Over the key bar: what a write did, or why not, else which notes these
    // are when the list goes on.
    let line = match &app.echo {
        Some((text, true)) => Some((text.clone(), sty("danger"))),
        Some((text, false)) => Some((
            text.clone(),
            RtStyle::default().add_modifier(Modifier::BOLD),
        )),
        None => shown.map(|s| (s, sty("table.label"))),
    };
    if let Some((text, style)) = line {
        let room = (area.width as usize).saturating_sub(2);
        let text = render::truncate(&text, room, app.unicode);
        let spans = vec![Span::raw(" "), Span::styled(text, style)];
        line_at(frame, area, area.bottom() - 2, area.x, spans);
    }

    let foot = Rect {
        y: area.bottom() - 1,
        height: 1,
        ..area
    };
    let position = (app.ls.mode == Mode::Detail && app.confirm.is_none())
        .then(|| (app.ls.scroll, app.reader().body, app.body_lines().len()));
    // `a` is named for what it will do to the note under the cursor.
    let unarchive = app.selected().is_some_and(|n| n.archived);
    let keys: Vec<Key> = app
        .keys()
        .into_iter()
        .map(|k| Key {
            keys: k.keys,
            help: k.help,
            footer: k.footer.as_ref().map(|h| Hint {
                word: if k.keys == "a" && unarchive {
                    "unarchive"
                } else {
                    h.word
                },
                ..*h
            }),
        })
        .collect();
    surface.paint_strip(frame, foot);
    let spans = tui::key_bar(
        &keys,
        area.width,
        position,
        surface.key,
        surface.keys,
        app.unicode,
    );
    frame.render_widget(Paragraph::new(Line::from(spans)), foot);
}

/// What the list holds, in words: the question asked (rule 8), and only the
/// parts of it that narrow anything.
fn question(app: &App) -> String {
    let mid = if app.unicode { " · " } else { " - " };
    let n = app.ls.matches.len();
    let what = match app.filter.show {
        Show::Open => "open ",
        Show::Archived => "archived ",
        Show::All => "",
    };
    let mut parts = vec![format!(
        "{n} {what}{}",
        if n == 1 { "note" } else { "notes" }
    )];
    if app.filter.links {
        parts.push("with a link".to_string());
    }
    if let Some(p) = &app.filter.project {
        parts.push(format!("project {}", render::san(p)));
    }
    parts.join(mid)
}

fn draw_head(app: &App, sty: &dyn Fn(&str) -> RtStyle, frame: &mut Frame, area: Rect) {
    let mut head = vec![
        Span::raw(" "),
        Span::styled("notes".to_string(), sty("header")),
        Span::raw("   "),
    ];
    if app.ls.mode == Mode::Search || !app.ls.query.is_empty() {
        let total = app.notes.iter().filter(|n| app.shown(n)).count();
        let project = app.filter.project.as_ref();
        let project = project.map_or_else(String::new, |p| format!("project {}", render::san(p)));
        head.extend(tui::search_spans(
            &tui::SearchLine {
                filter: &project,
                query: &app.ls.query,
                searching: app.ls.mode == Mode::Search,
                kept: app.ls.matches.len(),
                total,
            },
            (area.width as usize).saturating_sub(1 + 5 + 3),
            sty("accent"),
            sty("muted"),
            app.unicode,
        ));
    } else {
        head.push(Span::styled(question(app), sty("table.label")));
    }
    line_at(frame, area, area.y, area.x, head);
}

/// The notes, the one under the cursor opened by a preview or, in the
/// reader, by its whole text. Returns which notes are shown, when the list
/// goes on past them.
fn draw_list(app: &App, ink: &RowInk, frame: &mut Frame, area: Rect) -> Option<String> {
    let unicode = app.unicode;
    let top = area.y + 2;
    if app.ls.matches.is_empty() {
        let msg = if app.ls.mode == Mode::Search && !app.ls.query.is_empty() {
            format!(
                "Nothing matches {:?}. Backspace or ctrl-u edits the search.",
                app.ls.query
            )
        } else if !app.ls.query.is_empty() {
            format!("Nothing matches {:?}. Esc clears the search.", app.ls.query)
        } else if app.filter.links {
            "No notes here hold a link. l shows them all.".to_string()
        } else {
            "No notes here. `tasqx note <text…>` captures one.".to_string()
        };
        let msg = render::truncate(&msg, (area.width as usize).saturating_sub(4), unicode);
        let spans = vec![Span::raw("   "), Span::styled(msg, ink.sty("muted"))];
        line_at(frame, area, top, area.x, spans);
        return None;
    }

    ink.label(frame, area, top, "NOTES", "newest first");
    let c = app.cols();
    let reading = app.ls.mode == Mode::Detail;
    let first = if reading {
        app.ls.cursor - app.reader().above
    } else {
        app.first()
    };
    let bottom = top + 1 + app.list_rows() as u16;
    let mut y = top + 1;
    let mut shown = 0;
    let mark = if unicode { "↗" } else { "L" };
    for (n, &i) in app.ls.matches.iter().enumerate().skip(first) {
        if y >= bottom {
            break;
        }
        let note = &app.notes[i];
        let on = n == app.ls.cursor;
        shown += 1;
        let text = if on && !reading {
            note.preview(c.text_w(), unicode)
        } else {
            vec![task_row::cut(&note.first, c.text_w(), unicode)]
        };
        let row = Row {
            id: &note.handle(),
            mark: if note.links { mark } else { "" },
            text: &text,
            edge: if on && reading {
                &note.added
            } else {
                note.edge()
            },
            on,
            quiet: note.archived || reading,
        };
        y = ink.row(frame, area, y, &c, &row);
        if !on {
            continue;
        }
        let facts = note.facts(reading, c.under_w(), unicode);
        ink.context(frame, area, y, c.indent(), facts);
        y += 1;
        if reading {
            y = draw_body(app, frame, area, y, c.indent());
        }
        if app.answer_rows() > 0 {
            // Under the text being read, a blank line sets the answer apart.
            y = draw_answer(app, ink, frame, area, y + u16::from(reading));
        }
        // And one before the next neighbour of a note being read.
        y += u16::from(reading);
    }
    range(first, shown, app.ls.matches.len(), unicode).filter(|_| !reading)
}

/// The note's text as it was written, from the line it is scrolled to.
fn draw_body(app: &App, frame: &mut Frame, area: Rect, y: u16, indent: usize) -> u16 {
    let lines = app.body_lines();
    let shown = lines.iter().skip(app.ls.scroll).take(app.reader().body);
    let mut y = y;
    for line in shown {
        let spans = vec![Span::raw(" ".repeat(indent)), Span::raw(line.clone())];
        line_at(frame, area, y, area.x, spans);
        y += 1;
    }
    y
}
