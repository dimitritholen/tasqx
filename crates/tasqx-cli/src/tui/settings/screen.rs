//! The frame every mode of the settings screen shares: title, list, messages,
//! Sync line, range and keys.

use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use super::keys::{keys_for, HELP};
use super::list_page::{held_by_flag, settings_page};
use super::listing::{words, Listing, Look};
use super::sync::SyncForm;
use super::sync_page::{
    connector_list, connector_purpose, form_list, question_list, replaces, sync_facts, SYNC_LABEL,
};
use super::{App, Mode};
use crate::theme::{Caps, Theme};
use crate::tui::browser::wrap_body;
use crate::tui::help;
use crate::tui::{key_bar, rt_style, Surface};

/// From this many rows the screen spends blank lines between its parts;
/// below it they go to the list.
pub(super) const ROOMY: u16 = 20;

/// Draw the whole screen. Decides nothing: every choice was already made in
/// `App`, and every colour comes from `theme` at `caps`' real depth.
///
/// The mode owns the screen: its title, its list or question, what is said
/// under the selected line, and its keys. The settings' help used to stay in
/// the footer whatever was open, so the connector list and the disconnect
/// question stood over a sentence about the terminal theme (#78).
pub fn render(app: &App, theme: &Theme, caps: &Caps, frame: &mut Frame) {
    let sty = |role: &str| rt_style(theme.role(role), caps);
    let surface = Surface::of(theme, caps);
    surface.paint_canvas(frame);
    if crate::tui::too_small(frame, crate::tui::FLOOR, sty("warn"), caps.unicode) {
        return;
    }
    if app.help.is_open() {
        help::draw(frame, &HELP, &app.help, &sty, &surface, caps.unicode);
        return;
    }
    let look = Look {
        sty: &sty,
        surface: &surface,
        context: if theme.role("surface.context").bg.is_some() {
            surface.context
        } else {
            sty("muted")
        },
        chosen: if caps.ansi {
            sty("accent").add_modifier(Modifier::BOLD)
        } else {
            sty("accent")
        },
        unicode: caps.unicode,
        roomy: frame.area().height >= ROOMY,
    };
    let area = frame.area();
    let settings = matches!(app.mode, Mode::Browse | Mode::Pick { .. });
    let gap = u16::from(look.roomy);

    // What just happened, or what went wrong: whole, above the Sync line. A
    // half-drawn "set it with `tas" is worse than no message.
    let (said, trouble) = match &app.mode {
        // An error that is about a field is said at the field.
        Mode::SyncForm(SyncForm {
            error: Some(e),
            error_at: None,
            ..
        }) => (e.as_str(), true),
        _ => (app.status.as_str(), app.trouble),
    };
    let mut said = wrap_body(&look.spell(said), (area.width as usize).saturating_sub(4));
    said.truncate(area.height as usize / 2);

    // The row above the keys says which part of a list is on screen, as the
    // approved design and `watch` have it. A window with room keeps it blank
    // when everything fits, so nothing moves; a short one gives it to the list.
    let areas = |range: u16| -> [Rect; 8] {
        Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(gap),
            Constraint::Min(1),
            Constraint::Length(gap),
            Constraint::Length(said.len() as u16),
            // The Sync line belongs to the settings list. Connecting and
            // disconnecting say how sync stands in their own words.
            Constraint::Length(u16::from(settings)),
            Constraint::Length(range),
            Constraint::Length(1),
        ])
        .areas(area)
    };
    let mut at = areas(gap);
    let mut page = page_of(app, &look, at[2]);
    if gap == 0 && page.range.is_some() {
        at = areas(1);
        page = page_of(app, &look, at[2]);
    }
    let [head, _, body, _, said_area, sync_area, range_area, strip] = at;

    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(" tasqx settings", sty("header")),
            Span::raw("   "),
            Span::styled(screen_fact(app), sty("accent")),
        ])),
        head,
    );

    let [top, list] = Layout::vertical([
        Constraint::Length(page.top.len() as u16),
        Constraint::Min(1),
    ])
    .areas(body);
    frame.render_widget(Paragraph::new(page.top), top);
    if app.is_asking() {
        let height = list.height as usize;
        let start = page.list.start(height);
        app.question.saw(start, height);
    }
    page.list.draw(frame, list, &look);
    if let Some(range) = page.range {
        draw_words(frame, range_area, vec![range], sty("muted"));
    }

    draw_words(
        frame,
        said_area,
        said,
        sty(if trouble { "warn" } else { "accent" }),
    );
    if settings {
        let room = (area.width as usize).saturating_sub(SYNC_LABEL.len() + 4);
        frame.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled(format!("   {SYNC_LABEL}"), sty("table.label")),
                Span::raw(sync_facts(&app.sync, room, look.mid(), caps.unicode)),
            ])),
            sync_area,
        );
    }
    // The strip: the table for the mode on screen, as every other screen
    // draws it (D62, D302). Chosen after the page is drawn, which is what
    // tells whether the question has been read.
    surface.paint_strip(frame, strip);
    frame.render_widget(
        Paragraph::new(Line::from(key_bar(
            keys_for(app),
            area.width,
            None,
            surface.key,
            surface.keys,
            caps.unicode,
        ))),
        strip,
    );
}

/// What the mode puts between the title and the footer: lines that stay, the
/// list that scrolls under them, and which part of it is on screen.
pub(super) struct Page {
    pub(super) top: Vec<Line<'static>>,
    pub(super) list: Listing,
    pub(super) range: Option<String>,
}

/// The mode's page, laid out for `area`.
fn page_of(app: &App, look: &Look, area: Rect) -> Page {
    let height = area.height as usize;
    let page = |list: Listing, top: Vec<Line<'static>>| Page {
        range: list.range(height.saturating_sub(top.len()).max(1), look.unicode),
        top,
        list,
    };
    match &app.mode {
        Mode::Browse | Mode::Pick { .. } => settings_page(app, look, area),
        Mode::SyncPick { names, cursor } => page(
            connector_list(&app.sync, names, *cursor, area.width, look),
            Vec::new(),
        ),
        Mode::SyncForm(form) => {
            let mut top = Vec::new();
            if look.roomy {
                let what = replaces(&app.sync, &form.connector)
                    .unwrap_or_else(|| connector_purpose(&form.connector).0);
                let room = (area.width as usize).saturating_sub(4);
                top = words(wrap_body(&what, room), (look.sty)("muted"));
                top.push(Line::raw(""));
            }
            page(form_list(form, area.width, look), top)
        }
        Mode::SyncConfirmDisconnect => {
            let mut list = question_list(&app.sync, area.width, height, look);
            app.question.laid_out(area.width, list.lines.len());
            list.from = Some(app.question.scroll.get());
            page(list, Vec::new())
        }
        Mode::SyncRenumbered(moved) => page(moved.list(area.width, height, look), Vec::new()),
    }
}

fn draw_words(frame: &mut Frame, area: Rect, lines: Vec<String>, style: Style) {
    frame.render_widget(Paragraph::new(words(lines, style)), area);
}

/// What the title line says after the screen's name: what is being done, and
/// for a theme being tried, which one the screen is drawn in.
fn screen_fact(app: &App) -> String {
    match &app.mode {
        Mode::Browse => String::new(),
        Mode::Pick { .. } => {
            let row = app.row();
            match app.preview_theme() {
                _ if app.problem.is_some() => {
                    format!("cannot use {}", app.candidate_theme().unwrap_or_default())
                }
                Some(name) if app.theme_row == Some(app.selected) && !held_by_flag(row) => {
                    format!("previewing {name}")
                }
                _ => format!("choosing {}", row.setting.key),
            }
        }
        Mode::SyncPick { .. } => "connect sync".to_string(),
        Mode::SyncForm(form) => format!("connect {}", form.connector),
        Mode::SyncConfirmDisconnect => "disconnect sync".to_string(),
        Mode::SyncRenumbered(_) => "renumbered tasks".to_string(),
    }
}

#[cfg(test)]
mod tests;
