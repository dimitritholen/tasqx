//! One frame: the header, the panels in their rectangles, the key strip.

use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use super::app::App;
use super::chrome::{draw_chrome, interior};
use super::keys::{HELP, KEYS};
use super::model::{self, PanelId, Placement, Screen};
use super::panels;
use crate::render;
use crate::theme::{Caps, Theme};
use crate::tui::reader::Paper;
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
    // The panels first: an open task says how much of the list is left around
    // it, and the closing rule and the strip count from that.
    for p in &screen.panels {
        draw_panel(p, app, theme, caps, frame);
    }
    draw_chrome(&screen, app, theme, caps, frame);
    draw_status(&screen, app, theme, caps, frame);
    draw_footer(&screen, app, theme, caps, frame);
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
    let cursor = panels::Cursor {
        row: app.cursor_of(id),
        // The rule already says which panel the keys act on; the glyph says
        // which ROW. Drawn in eight panels at once it would say neither.
        shown: id == app.focus,
    };
    let size = inner.as_size();
    let lines = match &app.detail {
        Some(reading) if id == PanelId::Tasks => {
            let paper = Paper {
                theme,
                caps,
                time_format: app.time_format,
                now: app.dash.now,
            };
            let before = reading.seen.get();
            let open = panels::Open {
                card: &reading.card,
                scroll: reading.scroll.get(),
                before: (before.lines, before.view),
                paper,
            };
            let (lines, seen) = panels::open_tasks(&app.dash, size, cursor, &open);
            // Where the frame put the reader is where they are: a text that
            // shrank does not keep an offset to come back to (review of #68).
            reading.scroll.set(seen.at);
            reading.seen.set(seen);
            lines
        }
        _ => panels::body(id, &app.dash, size, cursor, theme, caps, app.braille),
    };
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
    let row = Rect::new(0, screen.footer_y, width, 1);
    surface.paint_strip(frame, row);
    if !app.status.is_empty() {
        let said = render::truncate(&app.status, width as usize, caps.unicode);
        let at = Rect::new(1, screen.footer_y, width.saturating_sub(1), 1);
        let line = Line::from(Span::styled(said, surface.key));
        frame.render_widget(Paragraph::new(line), at);
        return;
    }
    let bar = |keys, position| {
        key_bar(
            keys,
            width,
            position,
            surface.key,
            surface.keys,
            caps.unicode,
        )
    };
    // The strip names the keys of what is in front: the open task's own while
    // one is, so it never offers a dashboard key that task swallows.
    let spans = match &app.detail {
        Some(open) => {
            let seen = open.seen.get();
            let at = open.scroll.get().min(open.max());
            bar(open.keys(), Some((at, seen.view, seen.lines)))
        }
        None => with_badge(bar(KEYS, None), screen, app, surface.keys),
    };
    frame.render_widget(Paragraph::new(Line::from(spans)), row);
}

/// The strip with auto-refresh's state at its right end, while no list is on
/// screen to carry it.
///
/// #228.10: the state is drawn every frame, in its own cell — never inside
/// `app.status`, the slot a digit's refusal also borrows. `R`'s confirmation
/// used to overwrite the whole legend and then nothing ever cleared it, because
/// nothing after the keypress happens to press another key. A badge that is
/// simply always current cannot go stale. It sits on the list's rule (D313,
/// `list_cues`), and here only without one.
///
/// The badge never competes with a key hint for room: the strip gets the FULL
/// width first and the badge only claims whatever is left over.
fn with_badge(
    mut spans: Vec<Span<'static>>,
    screen: &Screen,
    app: &App,
    muted: Style,
) -> Vec<Span<'static>> {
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
    let leftover = screen.status.w.saturating_sub(spans_width(&spans));
    if !list_shown && leftover >= badge_w + 2 {
        spans.push(Span::styled(
            " ".repeat((leftover - badge_w) as usize),
            muted,
        ));
        spans.push(Span::styled(badge, muted));
    }
    spans
}

/// Total display width of a row of spans, for the badge's right-alignment.
fn spans_width(spans: &[Span<'_>]) -> u16 {
    spans
        .iter()
        .map(|s| render::width(s.content.as_ref()) as u16)
        .sum()
}
