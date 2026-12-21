//! One frame: the header, the panels in their rectangles, the key strip.

use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use super::app::App;
use super::chrome::{draw_chrome, interior};
use super::detail::draw_detail;
use super::keys::{DETAIL_KEYS, HELP, KEYS};
use super::model::{self, PanelId, Placement, Screen};
use super::panels;
use crate::render;
use crate::theme::{Caps, Theme};
use crate::tui::{help, key_bar, rt_style};

/// The message drawn instead of a blank frame when a resize lands below
/// [`model::MIN_WIDTH`]/[`model::MIN_HEIGHT`] (#201).
///
/// Says the same three things `dashboard_screen::dashboard_refusal`'s startup
/// sentence does — this terminal, the floor it needs, what fixes it — kept to
/// the short lines every screen draws under `tui::FLOOR` rather than that
/// sentence's full prose: unlike the startup
/// refusal, which owns a whole (wide enough) terminal before anything is
/// drawn, this can be reached at any width down to the smallest a resize can
/// produce, and "press q to close" replaces "run `tasqx list`" — there is no
/// shell to run a command from inside the alternate screen, but there is a
/// key that leaves it.
fn draw_too_small(theme: &Theme, caps: &Caps, frame: &mut Frame) {
    use model::{MIN_HEIGHT, MIN_WIDTH};
    let warn = rt_style(theme.role("warn"), caps);
    crate::tui::draw_too_small(frame, (MIN_WIDTH, MIN_HEIGHT), warn, caps.unicode);
}

/// Draw the whole screen.
pub fn render(app: &App, theme: &Theme, caps: &Caps, frame: &mut Frame) {
    let area = frame.area();
    crate::tui::Surface::of(theme, caps).paint_canvas(frame);
    let Some(screen) = app.screen(area.width, area.height) else {
        // NOT unreachable (#201): the caller only refuses a terminal this
        // small on the FIRST frame. A SIGWINCH below the floor after the
        // alternate screen is already entered lands here on every later one,
        // and an empty frame with the keyboard still live reads as a hang —
        // `q`/`esc`/`ctrl-c` are the only keys `run_dashboard`'s event loop
        // answers to at this size, which is what the message says.
        draw_too_small(theme, caps, frame);
        return;
    };
    // The help takes the whole frame, so nothing behind it competes (D302).
    if app.help.is_open() {
        let sty = |role: &str| rt_style(theme.role(role), caps);
        help::draw(
            frame,
            &HELP,
            &app.help,
            &sty,
            &crate::tui::Surface::of(theme, caps),
            caps.unicode,
        );
        return;
    }
    draw_chrome(&screen, app, theme, caps, frame);
    for p in &screen.panels {
        draw_panel(p, app, theme, caps, frame);
    }
    draw_status(&screen, app, theme, caps, frame);
    draw_footer(&screen, app, theme, caps, frame);
    if let Some(card) = &app.detail {
        // Everything above the strip: the card's keys live on the strip
        // (`DETAIL_KEYS`), so a tall card must never draw over it (D302).
        let above = Rect {
            height: screen.footer_y.min(area.height),
            ..area
        };
        let max = draw_detail(card, app.detail_scroll, above, theme, caps, frame);
        app.detail_max.set(max);
    }
}

/// Draw one panel's body, and nothing else.
///
/// `pub(crate)` and separate from the loop on purpose: the containment test
/// draws a single panel into a blank buffer and asserts nothing landed outside
/// its interior, which is impossible if this is inlined.
pub(crate) fn draw_panel(p: &Placement, app: &App, theme: &Theme, caps: &Caps, frame: &mut Frame) {
    let id = if p.id == PanelId::Slot {
        app.focus
    } else {
        p.id
    };
    let inner = interior(p);
    if inner.width == 0 || inner.height == 0 {
        return;
    }
    let lines = panels::body(
        id,
        &app.dash,
        inner.as_size(),
        panels::Cursor {
            row: app.cursor_of(id),
            // The rule already says which panel the keys act on; the glyph says
            // which ROW. Drawn in eight panels at once it would say neither.
            shown: id == app.focus,
        },
        theme,
        caps,
        app.braille,
    );
    frame.render_widget(Paragraph::new(lines), inner);
}

fn draw_status(screen: &Screen, app: &App, theme: &Theme, caps: &Caps, frame: &mut Frame) {
    let width = screen.status.w;
    if width < 4 {
        return;
    }
    let spans = panels::status_line(&app.dash, width - 2, theme, caps);
    frame.render_widget(
        Paragraph::new(Line::from(spans)),
        Rect::new(1, 0, width - 2, 1),
    );
}

fn draw_footer(screen: &Screen, app: &App, theme: &Theme, caps: &Caps, frame: &mut Frame) {
    let width = screen.status.w;
    let surface = crate::tui::Surface::of(theme, caps);
    surface.paint_strip(frame, Rect::new(0, screen.footer_y, width, 1));
    let (muted, accent) = (surface.keys, surface.key);
    let text = if app.status.is_empty() {
        None
    } else {
        Some(app.status.as_str())
    };
    // #228.10: auto-refresh's state is drawn every frame, in its own cell —
    // never inside `app.status`, the slot a stale detail-card or
    // digit-refusal message also borrows. `R`'s confirmation used to
    // overwrite the whole legend and then nothing ever cleared it, because
    // nothing after the keypress happens to press another key. A badge that
    // is simply always current cannot go stale. It sits on the list's rule
    // (D313, `list_cues`), and here only while no list is on screen.
    let list_shown = screen
        .panels
        .iter()
        .any(|p| p.id == PanelId::Tasks || (p.id == PanelId::Slot && app.focus == PanelId::Tasks));
    let badge = if app.auto_refresh() {
        "auto-refresh on"
    } else {
        "auto-refresh off"
    };
    let badge_w = render::width(badge) as u16;
    if let Some(t) = text {
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                render::truncate(t, width as usize, caps.unicode),
                accent,
            ))),
            Rect::new(1, screen.footer_y, width.saturating_sub(1), 1),
        );
        return;
    }
    // The strip names the keys of what is in front: the card's own while a
    // card is open, so it never offers a dashboard key the card swallows.
    let table = if app.detail.is_some() {
        DETAIL_KEYS
    } else {
        KEYS
    };
    // The badge never competes with a key hint for room: the strip gets the
    // FULL width first and the badge only claims whatever is left over. A
    // narrow strip keeps every hint it already fit and simply goes without
    // the badge, rather than the badge silently displacing one.
    let mut spans = key_bar(table, width, None, accent, muted, caps.unicode);
    if app.detail.is_none() && !list_shown {
        let leftover = width.saturating_sub(spans_width(&spans));
        if leftover >= badge_w + 2 {
            let pad = leftover - badge_w;
            spans.push(Span::styled(" ".repeat(pad as usize), muted));
            spans.push(Span::styled(badge, muted));
        }
    }
    frame.render_widget(
        Paragraph::new(Line::from(spans)),
        Rect::new(0, screen.footer_y, width, 1),
    );
}

/// Total display width of a row of spans, for the badge's right-alignment.
fn spans_width(spans: &[Span<'_>]) -> u16 {
    spans
        .iter()
        .map(|s| render::width(s.content.as_ref()) as u16)
        .sum()
}
