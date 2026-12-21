//! The frame every mode of the settings screen shares: title, list, messages,
//! Sync line, range and keys.

use std::ops::Range;

use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use super::keys::{keys_for, HELP};
use super::list_page::{held_by_flag, settings_page};
use super::sync::SyncForm;
use super::sync_page::{
    connector_list, connector_purpose, form_list, question_list, replaces, sync_facts, SYNC_LABEL,
};
use super::{App, Mode};
use crate::theme::{Caps, Theme};
use crate::tui::browser::wrap_body;
use crate::tui::help;
use crate::tui::task_row::Ground;
use crate::tui::{first_visible, key_bar, rt_style, Surface};

/// From this many rows the screen spends blank lines between its parts;
/// below it they go to the list.
pub(super) const ROOMY: u16 = 20;

/// The styles one frame draws in, resolved once.
pub(super) struct Look<'a> {
    pub(super) sty: &'a dyn Fn(&str) -> Style,
    surface: &'a Surface,
    /// The words under the selected line: the context band's own, or `muted`
    /// under a theme that paints no ground.
    context: Style,
    /// The selected line's words: accent and bold, so it is marked by more
    /// than the glyph where colour is gone.
    pub(super) chosen: Style,
    pub(super) unicode: bool,
    /// Whether the window has lines to spare ([`ROOMY`]).
    roomy: bool,
}

impl Look<'_> {
    pub(super) fn marker(&self, on: bool) -> &'static str {
        match (on, self.unicode) {
            (false, _) => "  ",
            (true, true) => "▸ ",
            (true, false) => "> ",
        }
    }

    pub(super) fn mid(&self) -> &'static str {
        if self.unicode {
            "  ·  "
        } else {
            "  -  "
        }
    }

    /// Our own sentences on a terminal that has no Unicode.
    fn spell(&self, text: &str) -> String {
        if self.unicode {
            text.to_string()
        } else {
            text.replace('…', "...").replace('—', "-")
        }
    }
}

/// A list as lines, each with the ground it takes, and where the reader is in
/// it. Tracked in LINES because the entries are not one line each: the
/// selected one says more under itself, and an open list of values stands
/// under its setting.
pub(super) struct Listing {
    pub(super) lines: Vec<(Line<'static>, Ground)>,
    /// The entry being read, from its first line to its last.
    pub(super) entry: Range<usize>,
    /// The line with the marker, inside `entry`.
    pub(super) mark: usize,
    /// The line each entry starts at.
    at: Vec<usize>,
    /// The first line to draw, where no marker decides it.
    from: Option<usize>,
}

impl Listing {
    pub(super) fn new() -> Self {
        Listing {
            lines: Vec::new(),
            entry: 0..0,
            mark: 0,
            at: Vec::new(),
            from: None,
        }
    }

    /// The next line pushed starts an entry.
    pub(super) fn begin(&mut self) -> usize {
        self.at.push(self.lines.len());
        self.lines.len()
    }

    /// Which entries `height` lines show, when that is not all of them.
    pub(super) fn range(&self, height: usize, unicode: bool) -> Option<String> {
        let start = self.start(height);
        let first = self.at.iter().filter(|&&l| l < start).count();
        let end = self.at.iter().filter(|&&l| l < start + height).count();
        let dash = if unicode { "–" } else { "-" };
        (end - first < self.at.len()).then(|| {
            let from = if first + 1 < end {
                format!("{}{dash}", first + 1)
            } else {
                String::new()
            };
            format!("{from}{end} of {}", self.at.len())
        })
    }

    pub(super) fn push(&mut self, spans: Vec<Span<'static>>, ground: Ground) {
        self.lines.push((Line::from(spans), ground));
    }

    /// `text` under the line just pushed, wrapped into `width` cells from
    /// `indent`.
    pub(super) fn explain(&mut self, text: &str, indent: usize, width: u16, look: &Look) {
        self.explain_in(look.context, text, indent, width, look);
    }

    pub(super) fn explain_in(
        &mut self,
        style: Style,
        text: &str,
        indent: usize,
        width: u16,
        look: &Look,
    ) {
        let room = (width as usize).saturating_sub(indent + 1);
        for line in wrap_body(&look.spell(text), room) {
            self.push(
                vec![Span::raw(" ".repeat(indent)), Span::styled(line, style)],
                Ground::Context,
            );
        }
    }

    /// The first line to draw in `height`: the marked line is always inside,
    /// and so is the whole of its entry when that fits.
    fn start(&self, height: usize) -> usize {
        if let Some(from) = self.from {
            return from.min(self.lines.len().saturating_sub(height));
        }
        let start = first_visible(self.mark, self.lines.len(), height)
            .max(self.entry.end.saturating_sub(height));
        if self.entry.len() <= height {
            start.min(self.entry.start)
        } else {
            start.min(self.mark)
        }
    }

    fn draw(self, frame: &mut Frame, area: Rect, look: &Look) {
        let start = self.start(area.height as usize);
        let shown = self.lines.into_iter().skip(start);
        for (y, (line, ground)) in (area.y..area.bottom()).zip(shown) {
            let row = Rect {
                y,
                height: 1,
                ..area
            };
            frame.render_widget(Paragraph::new(line), row);
            match ground {
                Ground::Selected => look.surface.paint_selected(frame, row),
                Ground::Context => look.surface.paint_context(frame, row),
                Ground::Plain => {}
            }
        }
    }
}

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
    }
}

/// Lines of plain words from the column the list's own words start in.
pub(super) fn words(lines: Vec<String>, style: Style) -> Vec<Line<'static>> {
    lines
        .into_iter()
        .map(|l| Line::from(vec![Span::raw("   "), Span::styled(l, style)]))
        .collect()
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
    }
}
