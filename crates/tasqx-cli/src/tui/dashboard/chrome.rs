//! The rules, corners and tees, drawn in one pass for the whole screen.

use std::collections::HashMap;

use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use super::app::App;
use super::cues::{list_cues, narrow_cues};
use super::model::{self, PanelId, Placement, Screen};
use crate::render;
use crate::theme::{Caps, Theme};
use crate::tui::rt_style;

const UP: u8 = 1;

const DOWN: u8 = 2;

const LEFT: u8 = 4;

const RIGHT: u8 = 8;

/// The box-drawing character for a set of connections, or its ASCII stand-in.
///
/// The ASCII branch is not a nicety: box-drawing bytes on a legacy Windows
/// console are mojibake, and mojibake in a grid misaligns every column to its
/// right. Same signal source (`caps.unicode`) the rest of the CLI degrades on.
fn glyph(b: u8, unicode: bool) -> char {
    if !unicode {
        return match b {
            0 => ' ',
            b if b & (UP | DOWN) == 0 => '-',
            b if b & (LEFT | RIGHT) == 0 => '|',
            _ => '+',
        };
    }
    match b {
        0 => ' ',
        b if b == RIGHT | DOWN => '┌',
        b if b == LEFT | DOWN => '┐',
        b if b == RIGHT | UP => '└',
        b if b == LEFT | UP => '┘',
        b if b == UP | DOWN | RIGHT => '├',
        b if b == UP | DOWN | LEFT => '┤',
        b if b == LEFT | RIGHT | DOWN => '┬',
        b if b == LEFT | RIGHT | UP => '┴',
        b if b == LEFT | RIGHT | UP | DOWN => '┼',
        b if b & (UP | DOWN) == 0 => '─',
        _ => '│',
    }
}

/// The x of the rule cell left of a panel: the frame's left edge for a panel
/// at column 0, otherwise the seam the panel to its left ends on.
pub(super) fn left_chrome(p: &Placement) -> u16 {
    p.x.saturating_sub(1)
}

/// Where a panel may actually write: its body rect, inset past the chrome the
/// screen owns on either side.
///
/// A panel at column 0 loses two cells (the frame's left edge and its own
/// right seam); every other panel loses one, because its left seam belongs to
/// the panel before it.
pub(crate) fn interior(p: &Placement) -> Rect {
    let (x, y, w, h) = p.body();
    let left = u16::from(x == 0);
    Rect::new(x + left, y, w.saturating_sub(left + 1), h)
}

/// `──4─ BLOCKED ` — the label that sits in a panel's rule.
///
/// Focus is a glyph swap in a cell that exists either way, plus `accent` on the
/// label. Not a background: `theme::Style` has no `bg` field, so `rt_style` can
/// never produce one, and a focus ring drawn in colour alone would vanish under
/// `NO_COLOR`.
pub(super) fn rule_label(id: PanelId, focused: bool, unicode: bool) -> String {
    let dash = if unicode { '─' } else { '-' };
    let mark = if focused {
        if unicode {
            '▸'
        } else {
            '>'
        }
    } else {
        ' '
    };
    let n = id
        .digit()
        .map(|d| d.to_string())
        .unwrap_or_else(|| "*".to_string());
    format!("{dash}{dash}{n}{dash}{mark}{} ", id.title())
}

/// Draw every rule, corner, tee and vertical in one pass.
pub(super) fn draw_chrome(
    screen: &Screen,
    app: &App,
    theme: &Theme,
    caps: &Caps,
    frame: &mut Frame,
) {
    let area = frame.area();
    let (w, h) = (area.width, area.height);
    let mut grid: HashMap<(u16, u16), u8> = HashMap::new();
    let mut mark = |x: u16, y: u16, bits: u8| {
        *grid.entry((x, y)).or_insert(0) |= bits;
    };

    // Horizontal: the top rule, every panel's title rule, the closing rule.
    let horiz = |y: u16, x0: u16, x1: u16, m: &mut dyn FnMut(u16, u16, u8)| {
        for x in x0..=x1 {
            let mut bits = 0;
            if x > x0 {
                bits |= LEFT;
            }
            if x < x1 {
                bits |= RIGHT;
            }
            m(x, y, bits);
        }
    };
    horiz(0, 0, w - 1, &mut mark);
    horiz(screen.rule_y, 0, w - 1, &mut mark);
    for p in &screen.panels {
        horiz(p.y, left_chrome(p), p.x + p.w - 1, &mut mark);
    }

    let vert = |x: u16, y0: u16, y1: u16, m: &mut dyn FnMut(u16, u16, u8)| {
        for y in y0..=y1 {
            let mut bits = 0;
            if y > y0 {
                bits |= UP;
            }
            if y < y1 {
                bits |= DOWN;
            }
            m(x, y, bits);
        }
    };
    // The frame's edges over the whole height; a seam from its panel's rule
    // down to the rule under it — the next band's, or the closing rule when
    // nothing starts there, so a seam never ends in the air.
    vert(0, 0, screen.rule_y, &mut mark);
    vert(w - 1, 0, screen.rule_y, &mut mark);
    for p in &screen.panels {
        let x = p.x + p.w - 1;
        if x >= w - 1 {
            continue;
        }
        let below = p.y + p.h;
        let y1 = if screen.panels.iter().any(|q| q.y == below) {
            below
        } else {
            screen.rule_y
        };
        vert(x, p.y, y1, &mut mark);
    }

    // The rules recede into the frame grey, so the titles in them read
    // (task #153); the cues on a rule stay in the muted words.
    let muted = rt_style(theme.role("muted"), caps);
    let frame_style = rt_style(theme.role("card.frame"), caps);
    for ((x, y), bits) in grid {
        if x >= w || y >= h {
            continue;
        }
        let ch = glyph(bits, caps.unicode);
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(ch.to_string(), frame_style))),
            Rect::new(x, y, 1, 1),
        );
    }

    // The labels go on top of the rules they interrupt.
    // Every title in the accent, so the panels read as named places; focus is
    // the `▸` and the bold, which survive NO_COLOR. The bold goes through the
    // theme, which drops it where a depth would draw it under 4.5:1.
    let accent = rt_style(theme.role("accent"), caps);
    let focus = rt_style(theme.role("accent").bold(), caps);
    for p in &screen.panels {
        let id = if p.id == PanelId::Slot {
            app.focus
        } else {
            p.id
        };
        let focused = id == app.focus;
        let label = rule_label(id, focused, caps.unicode);
        let x0 = left_chrome(p) + 1;
        let avail = (p.x + p.w).saturating_sub(x0 + 1);
        let cut = render::truncate(&label, avail as usize, caps.unicode);
        let used = render::width(&cut) as u16;
        let style = if focused { focus } else { accent };
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(cut, style))),
            Rect::new(x0, p.y, avail, 1),
        );
        if id == PanelId::Tasks {
            // Two cells of rule stay on either side of the cues.
            let room = avail.saturating_sub(used + 4);
            let cues = list_cues(app.sort, app.auto_refresh, room as usize, caps.unicode);
            let cw = render::width(&cues) as u16;
            if cw > 0 {
                frame.render_widget(
                    Paragraph::new(Line::from(Span::styled(cues, muted))),
                    Rect::new(x0 + avail - cw - 2, p.y, cw, 1),
                );
            }
        }
    }

    if screen.rung == model::Rung::Narrow {
        let list = screen
            .placement(PanelId::Slot)
            .map(|p| interior(p).as_size())
            .unwrap_or_default();
        let room = w.saturating_sub(2) as usize;
        let mut x = 1u16;
        for unit in narrow_cues(app, list, room, caps.unicode) {
            x += 2;
            let mut spans = Vec::new();
            // The number in the key colour, so the eye finds what to press.
            match unit.split_once("] ") {
                Some((key, rest)) if unit.starts_with('[') => {
                    spans.push(Span::styled(" [".to_string(), muted));
                    spans.push(Span::styled(key[1..].to_string(), accent));
                    spans.push(Span::styled(format!("] {rest} "), muted));
                }
                _ => spans.push(Span::styled(format!(" {unit} "), muted)),
            }
            let uw = render::width(&unit) as u16 + 2;
            frame.render_widget(
                Paragraph::new(Line::from(spans)),
                Rect::new(x, screen.rule_y, uw, 1),
            );
            x += uw;
        }
    }
}
