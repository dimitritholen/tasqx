//! The theme's grounds and styles, put into ratatui's terms.

use ratatui::style::{Color, Modifier};

use crate::theme::{Caps, ColorDepth};

/// The ground a full-screen view paints under its words, from the theme's
/// `surface.*` roles (D301), resolved once per frame for the terminal's
/// depth. Under a theme that paints no ground (`nord` and the other upstream
/// palettes) `canvas` and `selected` are empty styles, so every call below
/// draws nothing and the screen is what it was before slate.
pub(crate) struct Surface {
    /// The whole frame: body text on the theme's ground.
    pub canvas: ratatui::style::Style,
    /// The selected row's band. Its foreground replaces every colour on the
    /// row, so a state word stays readable on the mint.
    pub selected: ratatui::style::Style,
    /// The band under the selected task's context line (D312): quieter than
    /// `selected`, and like it, its foreground replaces the line's colours.
    pub context: ratatui::style::Style,
    /// The key strip and a hint's words.
    pub keys: ratatui::style::Style,
    /// A key in the strip.
    pub key: ratatui::style::Style,
}

impl Surface {
    pub(crate) fn of(theme: &crate::theme::Theme, caps: &Caps) -> Self {
        let role = |r: &str| rt_style(theme.role(r), caps);
        // A key is read on the strip: unless a theme file gave it a ground
        // of its own, it takes the strip's as the strip is drawn, the
        // terminal's own included when the strip's pair folds into one, so
        // the strip stays one bar.
        let keys = role("surface.keys");
        let mut key = role("surface.key");
        if theme.role("surface.key").bg.is_none() {
            key.bg = keys.bg;
        }
        Surface {
            canvas: role("surface.canvas"),
            selected: role("surface.selected"),
            context: role("surface.context"),
            keys,
            key,
        }
    }

    /// Paint the whole frame with the canvas: the first thing a screen draws,
    /// so every word drawn after it with a foreground alone lands on it.
    pub(crate) fn paint_canvas(&self, frame: &mut ratatui::Frame) {
        let area = frame.area();
        ground(frame, area, self.canvas);
    }

    /// Paint one row of the key strip before its hints are drawn over it:
    /// the strip's background across the whole width, so the hints, drawn in
    /// `key` and `keys`, sit on one bar.
    pub(crate) fn paint_strip(&self, frame: &mut ratatui::Frame, row: ratatui::layout::Rect) {
        ground(frame, row, self.keys);
    }

    /// Lay the selected band over a row already drawn: its background across
    /// `row`, and its foreground and bold over every word on it.
    pub(crate) fn paint_selected(&self, frame: &mut ratatui::Frame, row: ratatui::layout::Rect) {
        let row = row.intersection(frame.area());
        frame.buffer_mut().set_style(row, self.selected);
    }

    /// Lay the context band over the selected task's context line, the way
    /// [`Surface::paint_selected`] lays the band over its title. A theme
    /// that paints no ground leaves the line as drawn.
    ///
    /// Only the ground: the line's words are drawn in their own colours, read
    /// on the band ([`crate::theme::Theme::role_on`]), so its priority,
    /// urgency and tags keep them (task #153).
    pub(crate) fn paint_context(&self, frame: &mut ratatui::Frame, row: ratatui::layout::Rect) {
        ground(frame, row, context_ground(self.context));
    }
}

/// What `context` (the `surface.context` style as drawn) lays over a line whose
/// words carry their own colours: its background alone.
///
/// All of it when its two colours fold into one and [`rt_style`] fell back to
/// the terminal's own: the words' colours were picked for the background that
/// is not drawn, and could be the terminal's (task #160).
pub(crate) fn context_ground(context: ratatui::style::Style) -> ratatui::style::Style {
    if context.bg == Some(Color::Reset) {
        return context;
    }
    ratatui::style::Style {
        bg: context.bg,
        ..Default::default()
    }
}

/// Paint `rect` with `style` when it carries a background, and leave it alone
/// when it does not: a theme that paints no ground must not leave a
/// foreground or a dim on cells that hold nothing, or its captures change
/// for no visible reason.
fn ground(frame: &mut ratatui::Frame, rect: ratatui::layout::Rect, style: ratatui::style::Style) {
    if style.bg.is_none() {
        return;
    }
    let rect = rect.intersection(frame.area());
    frame.buffer_mut().set_style(rect, style);
}

/// `spans` as the selected band in a list that hands back lines rather than
/// drawing them (the dashboard's panels): each span takes the band's colours
/// and bold, and the line is padded to `width` cells so the band runs the
/// width of its panel. A band with no background (a theme that paints no
/// ground) changes nothing and pads nothing.
pub(crate) fn band(
    spans: Vec<ratatui::text::Span<'static>>,
    style: ratatui::style::Style,
    width: usize,
) -> Vec<ratatui::text::Span<'static>> {
    if style.bg.is_none() {
        return spans;
    }
    let used: usize = spans.iter().map(|s| crate::render::width(&s.content)).sum();
    let mut out: Vec<_> = spans
        .into_iter()
        .map(|s| {
            let st = s.style.patch(style);
            s.style(st)
        })
        .collect();
    if used < width {
        out.push(ratatui::text::Span::styled(" ".repeat(width - used), style));
    }
    out
}

pub fn rt_style(s: crate::theme::Style, caps: &Caps) -> ratatui::style::Style {
    let mut out = ratatui::style::Style::default();
    if !caps.ansi {
        return out;
    }
    // The same indices `Style::paint` sends: a role's words judged on the
    // ground they are read on (D301). NO_COLOR: emphasis survives, colour
    // does not.
    let (fg, bg) = match caps.depth {
        ColorDepth::Truecolor => {
            let rgb = |c: crate::theme::Rgb| Color::Rgb(c.r, c.g, c.b);
            (s.fg.map(rgb), s.bg.map(rgb))
        }
        ColorDepth::Ansi256 | ColorDepth::Ansi16 => (
            s.fg_index(caps.depth).map(Color::Indexed),
            s.bg.and_then(|c| c.index(caps.depth)).map(Color::Indexed),
        ),
        ColorDepth::None => (None, None),
    };
    // A pair the terminal's palette folds into one colour is drawn in the
    // terminal's own colours, bold, as `Style::paint` prints it (D301). The
    // reset is explicit, so a band laid over a painted row clears the
    // canvas's colours rather than keeping them under its bold.
    let collapsed = s.collapses(caps.depth);
    if collapsed {
        out = out.fg(Color::Reset).bg(Color::Reset);
    } else {
        if let Some(c) = fg {
            out = out.fg(c);
        }
        if let Some(c) = bg {
            out = out.bg(c);
        }
    }
    if s.bold_at(caps.depth) || collapsed {
        out = out.add_modifier(Modifier::BOLD);
    } else if s.bold {
        // A bold this depth drops is taken off whatever the style is laid
        // over too: the selected band patched over a bold title at 16
        // colours drew it bold black, dark grey on the light grey band
        // (task #153).
        out = out.remove_modifier(Modifier::BOLD);
    }
    // Dim is a colour substitute, so `NO_COLOR` drops it with the colour, as
    // `Style::paint` does (§8's degradation table, #234 item 7). It used to
    // survive here, so under `NO_COLOR` a `mono` screen dimmed what `list`
    // printed plain (D124).
    if s.dim && caps.depth != ColorDepth::None {
        out = out.add_modifier(Modifier::DIM);
    } else {
        // Taken off what the style is laid over as well: a word drawn on
        // `mono`'s faint rule kept the rule's faint (task #153).
        out = out.remove_modifier(Modifier::DIM);
    }
    if s.underline {
        out = out.add_modifier(Modifier::UNDERLINED);
    }
    out
}

#[cfg(test)]
mod tests;
