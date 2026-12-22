//! A list on the settings screen: its lines, the styles they take, and which of
//! them are drawn.

use std::ops::Range;

use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use crate::tui::browser::wrap_body;
use crate::tui::task_row::Ground;
use crate::tui::{first_visible, Surface};

/// The styles one frame draws in, resolved once.
pub(super) struct Look<'a> {
    pub(super) sty: &'a dyn Fn(&str) -> Style,
    pub(super) surface: &'a Surface,
    /// The words under the selected line: the context band's own, or `muted`
    /// under a theme that paints no ground.
    pub(super) context: Style,
    /// The selected line's words: accent and bold, so it is marked by more
    /// than the glyph where colour is gone.
    pub(super) chosen: Style,
    pub(super) unicode: bool,
    /// Whether the window has lines to spare (`screen::ROOMY`).
    pub(super) roomy: bool,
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
    pub(super) fn spell(&self, text: &str) -> String {
        if self.unicode {
            text.to_string()
        } else {
            text.replace('…', "...").replace('—', "-")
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
    pub(super) from: Option<usize>,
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

    /// Which entries `height` lines show, when that is not all of them. Where
    /// the reader scrolls by the line, an entry counts while any of it shows.
    pub(super) fn range(&self, height: usize, unicode: bool) -> Option<String> {
        let start = self.start(height);
        let by_line = self.from.is_some();
        // The entry that starts on the first line drawn, or runs on into it.
        let first = match self.at.iter().filter(|&&l| l <= start).count() {
            begun if by_line => begun.saturating_sub(1),
            _ => self.at.iter().filter(|&&l| l < start).count(),
        };
        let end = self.at.iter().filter(|&&l| l < start + height).count();
        let dash = if unicode { "–" } else { "-" };
        let cut = by_line && self.at.len() > 1 && self.lines.len() > height;
        (cut || end - first < self.at.len()).then(|| {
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
    pub(super) fn start(&self, height: usize) -> usize {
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

    pub(super) fn draw(self, frame: &mut Frame, area: Rect, look: &Look) {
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
