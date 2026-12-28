//! One frame of the browser.

mod list;

use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use super::app::App;
use super::keys::{keys_for, CHOOSE_HELP, HELP};
use crate::render;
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
    list::draw(app, &sty, &surface, frame);

    draw_bar(app, sty("warn"), &surface, frame);
}

/// The key bar: always the bottom row, always the table for the mode on
/// screen. A bar that said `j/k move` while j was typing into the query would
/// be describing a different screen.
fn draw_bar(app: &App, warn: Style, surface: &tui::Surface, frame: &mut Frame) {
    let area = frame.area();
    let foot = Rect {
        y: area.bottom() - 1,
        height: 1,
        ..area
    };
    if let Some(why) = app.unread.as_ref().or(app.status.as_ref()) {
        // Why the last key did nothing, in place of the bar until the next key.
        let room = (area.width as usize).saturating_sub(1);
        let why = render::truncate(why, room, app.caps.unicode);
        let line = Line::from(vec![Span::raw(" "), Span::styled(why, warn)]);
        frame.render_widget(Paragraph::new(line), foot);
        return;
    }
    // Where the text is, when it is longer than its lines: `tui::key_bar`
    // measures that number first, so the hints give way to it.
    let position = app
        .place()
        .map(|p| (app.ls.scroll, p.view, app.text().len()));
    surface.paint_strip(frame, foot);
    // `s` is offered on a task it would start (task #69); on any other it
    // says why it does not.
    let starts = app.selected().is_some() && app.refusal().is_none();
    let keys: Vec<tui::Key> = keys_for(app)
        .iter()
        .filter(|k| k.keys != "s" || starts)
        .copied()
        .collect();
    let spans = tui::key_bar(
        &keys,
        area.width,
        position,
        surface.key,
        surface.keys,
        app.caps.unicode,
    );
    frame.render_widget(Paragraph::new(Line::from(spans)), foot);
}
