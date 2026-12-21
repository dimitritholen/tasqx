//! One frame of the checklist.

use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use super::app::{App, HELP, KEYS};
use super::body::{body_lines, starts_group};
use super::context::context;
use crate::render::{self, truncate};
use crate::setup::Status;
use crate::theme::{Caps, Theme};
use crate::tui::{help, key_bar, rt_style};

pub fn render(app: &App, theme: &Theme, caps: &Caps, frame: &mut Frame) {
    let sty = |role: &str| rt_style(theme.role(role), caps);
    let surface = crate::tui::Surface::of(theme, caps);
    surface.paint_canvas(frame);
    if crate::tui::too_small(
        frame,
        crate::tui::FLOOR,
        rt_style(theme.role("warn"), caps),
        caps.unicode,
    ) {
        return;
    }
    if app.help.is_open() {
        help::draw(frame, &HELP, &app.help, &sty, &surface, caps.unicode);
        return;
    }
    let area = frame.area();
    let (w, h) = (area.width as usize, area.height as usize);
    let row_of = |y: usize| Rect {
        y: area.y + y as u16,
        height: 1,
        ..area
    };

    // The roomy layout keeps a blank line between groups, under the header and
    // over the count. It is chosen by the tallest context any row can open, so
    // moving the cursor never changes it.
    let rows = app.rows.len();
    let groups = (0..rows).filter(|&i| starts_group(app, i)).count();
    let tallest = app
        .rows
        .iter()
        .flat_map(|r| [true, false].map(|t| context(r, t, w, caps.unicode).len()))
        .max()
        .unwrap_or(0);
    let roomy = 2 + rows + 2 * groups.max(1) - 1 + tallest + 3 <= h;
    // A message takes the blank line over the count, or a line of the list
    // where there is none: never the count, which says what Enter installs.
    let (top, bottom) = match (roomy, app.say) {
        (true, _) => (2, h - 3),
        (false, Some(_)) => (1, h - 3),
        (false, None) => (1, h - 2),
    };
    let height = bottom - top;

    let title = "tasqx setup";
    let at = render::tail_fit(
        &format!("under {}", app.at),
        w.saturating_sub(render::width(title) + 3),
        caps.unicode,
    );
    let gap = w.saturating_sub(render::width(title) + render::width(&at));
    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(title, sty("header")),
            Span::raw(" ".repeat(gap)),
            Span::styled(at, sty("muted")),
        ])),
        row_of(0),
    );

    let look = Look::of(theme, caps, &sty);
    let room = height.saturating_sub(rows + groups);
    let (lines, focus) = body_lines(app, w, roomy, room, &look, caps.unicode);
    // The focused row and its context stay in view, the row first, with the
    // client's name over a group's first row where there is room for it.
    let focus = if starts_group(app, app.cursor) && focus.len() < height {
        focus.start.saturating_sub(1)..focus.end
    } else {
        focus
    };
    let mut start = crate::tui::first_visible(focus.start, lines.len(), height);
    start = start.max(focus.end.saturating_sub(height)).min(focus.start);
    let mut seen: Option<(usize, usize)> = None;
    for (y, line) in lines.into_iter().skip(start).take(height).enumerate() {
        let at = row_of(top + y);
        frame.render_widget(Paragraph::new(line.line), at);
        match line.ground {
            Ground::Row(i) => {
                seen = Some((seen.map_or(i, |(first, _)| first), i));
                if i == app.cursor {
                    surface.paint_selected(frame, at);
                }
            }
            Ground::Context => surface.paint_context(frame, at),
            Ground::Plain => {}
        }
    }

    if let Some(text) = app.say {
        let text = truncate(text, w.saturating_sub(2), caps.unicode);
        frame.render_widget(
            Paragraph::new(Line::styled(format!(" {text}"), sty("warn"))),
            row_of(h - 3),
        );
    }
    frame.render_widget(
        Paragraph::new(count_line(app, seen, w, &sty, caps.unicode)),
        row_of(h - 2),
    );
    let foot = row_of(h - 1);
    surface.paint_strip(frame, foot);
    frame.render_widget(
        Paragraph::new(Line::from(key_bar(
            KEYS,
            area.width,
            None,
            surface.key,
            surface.keys,
            caps.unicode,
        ))),
        foot,
    );
}

/// The styles the rows and the context band are drawn in.
pub(super) struct Look {
    pub(super) accent: Style,
    pub(super) chosen: Style,
    pub(super) label: Style,
    pub(super) muted: Style,
    pub(super) warn: Style,
    /// On the context band.
    pub(super) plain_on: Style,
    pub(super) warn_on: Style,
}

impl Look {
    fn of(theme: &Theme, caps: &Caps, sty: &dyn Fn(&str) -> Style) -> Self {
        let band = |role: &str| rt_style(theme.role_on(role, "surface.context"), caps);
        let accent = sty("accent");
        Look {
            accent,
            // Bold where colour is gone, as the task row's title is (D312).
            chosen: if caps.ansi {
                accent.add_modifier(Modifier::BOLD)
            } else {
                accent
            },
            label: sty("table.label"),
            muted: sty("muted"),
            warn: sty("warn"),
            plain_on: if theme.role("surface.context").bg.is_some() {
                sty("surface.context")
            } else {
                sty("muted")
            },
            warn_on: band("warn"),
        }
    }
}

/// What a line of the list is, for the band laid over it.
pub(super) enum Ground {
    Plain,
    Row(usize),
    Context,
}

/// The line above the strip: how many are checked and what Enter will do with
/// them, and which rows are on screen when some are not.
fn count_line(
    app: &App,
    seen: Option<(usize, usize)>,
    width: usize,
    sty: &dyn Fn(&str) -> Style,
    unicode: bool,
) -> Line<'static> {
    let room = width.saturating_sub(2);
    let total = app.rows.len();
    let of = |s: &[Status]| {
        app.rows
            .iter()
            .filter(|r| r.ticked && s.contains(&r.status))
            .count()
    };
    let checked = app.ticked().count();
    let mut units = vec![(format!("{checked} of {total} checked"), sty("accent"))];
    // What is lost comes first, so a narrow window keeps it.
    for (n, words, role) in [
        (of(&[Status::Differs]), "to replace", "warn"),
        (of(&[Status::NotInstalled]), "to install", "muted"),
        (
            of(&[Status::Installed, Status::Current]),
            "already in place",
            "muted",
        ),
    ] {
        if n > 0 {
            units.push((format!("{n} {words}"), sty(role)));
        }
    }
    let sep = if unicode { " · " } else { " - " };
    // Which rows are out of sight is never what gives way: a short form keeps
    // its place, and is spelled out where the counts leave room.
    let dash = if unicode { "–" } else { "-" };
    let range = seen
        .filter(|&(a, b)| b + 1 - a < total)
        .map(|(a, b)| format!("{}{dash}{}", a + 1, b + 1));
    let kept = range
        .as_ref()
        .map_or(0, |r| render::width(&format!("{r}/{total}")) + 2);
    let mut spans = vec![Span::raw(" ")];
    let mut used = 0;
    for (i, (text, style)) in units.into_iter().enumerate() {
        let need = render::width(&text) + if i > 0 { 3 } else { 0 };
        if used + need + kept > room {
            break;
        }
        if i > 0 {
            spans.push(Span::styled(sep, sty("muted")));
        }
        spans.push(Span::styled(text, style));
        used += need;
    }
    if let Some(range) = range {
        let mut text = format!("rows {range} of {total}");
        if used + 3 + render::width(&text) > room {
            text = format!("{range}/{total}");
        }
        let gap = room.saturating_sub(used + render::width(&text));
        spans.push(Span::raw(" ".repeat(gap)));
        spans.push(Span::styled(text, sty("muted")));
    }
    Line::from(spans)
}
