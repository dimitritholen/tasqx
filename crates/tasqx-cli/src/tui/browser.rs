//! What the notes and memory browsers share (D322): the row both lists draw,
//! the lines under it, the search line's keys, and text wrapped as it stands.

use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style as RtStyle};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;
use unicode_segmentation::UnicodeSegmentation;

use crate::render;
use crate::theme::{Caps, Theme};
use crate::tui::task_row::{self, cells};
use crate::tui::{self, first_visible, line_at, rt_style, Hint, Key};

/// The search line's keys: every other character is part of the query.
pub const SEARCH_KEYS: &[Key] = &[
    Key {
        keys: "enter / esc",
        help: "keep the filter and go back to moving",
        footer: Some(Hint {
            keys: "enter",
            word: "done",
            rank: 0,
        }),
    },
    Key {
        keys: "up / down",
        help: "move while typing",
        footer: Some(Hint {
            keys: "↑↓",
            word: "move",
            rank: 1,
        }),
    },
    Key {
        keys: "ctrl-p / ctrl-n",
        help: "move while typing",
        footer: None,
    },
    Key {
        keys: "ctrl-u",
        help: "clear the query",
        footer: Some(Hint {
            keys: "ctrl-u",
            word: "clear",
            rank: 2,
        }),
    },
    Key {
        keys: "backspace",
        help: "delete the last character",
        footer: None,
    },
    Key {
        keys: "ctrl-w",
        help: "delete the word behind the cursor",
        footer: None,
    },
    Key {
        keys: "ctrl-c",
        help: "leave",
        footer: None,
    },
];

/// The rows of `table` with something to act on, for the strip: no movement
/// where there is nowhere to go (`moves`), no `enter` without an item
/// (`some`), and no `esc clear` without a search. With one applied, opening an
/// item and clearing the search are named at every width, and `/` edits it
/// (D320).
pub(crate) fn usable_keys(table: &[Key], moves: bool, some: bool, query: &str) -> Vec<Key> {
    let filtered = !query.is_empty();
    table
        .iter()
        .filter(|k| match k.keys {
            "j / k / down / up"
            | "space / b / pgdn / pgup"
            | "g / G / home / end"
            | "up / down" => moves,
            "enter" => some,
            "esc" => filtered,
            _ => true,
        })
        .map(|k| {
            let hint = |h: &Hint| match k.keys {
                "esc" | "enter" if filtered => Hint { rank: 0, ..*h },
                "/" if filtered => Hint {
                    word: "edit",
                    rank: 2,
                    ..*h
                },
                _ => Hint { ..*h },
            };
            Key {
                footer: k.footer.as_ref().map(hint),
                ..*k
            }
        })
        .collect()
}

/// The key bar: always the bottom row of `area`, `position` measured first so
/// the hints give way to it.
pub(crate) fn key_strip(
    frame: &mut Frame,
    area: Rect,
    surface: &tui::Surface,
    keys: &[Key],
    position: Option<(usize, usize, usize)>,
    unicode: bool,
) {
    let foot = Rect {
        y: area.bottom() - 1,
        height: 1,
        ..area
    };
    surface.paint_strip(frame, foot);
    let spans = tui::key_bar(
        keys,
        area.width,
        position,
        surface.key,
        surface.keys,
        unicode,
    );
    frame.render_widget(Paragraph::new(Line::from(spans)), foot);
}

/// The columns of one list, laid out as the task row's are (D312): a margin,
/// the cursor cell, the ID when the list has one, the text, and the right
/// edge.
#[derive(Clone, Copy)]
pub(crate) struct Cols {
    pub width: usize,
    /// 0 for a list whose rows carry no ID.
    pub id_w: usize,
    pub edge_w: usize,
}

impl Cols {
    /// Where the text starts, and everything under it.
    pub(crate) fn indent(&self) -> usize {
        3 + if self.id_w > 0 { self.id_w + 3 } else { 0 }
    }

    /// The text's room: two cells before the edge, one of margin after it.
    pub(crate) fn text_w(&self) -> usize {
        self.width
            .saturating_sub(self.indent() + self.edge_w + 3)
            .max(1)
    }

    /// The room of a line under the row.
    pub(crate) fn under_w(&self) -> usize {
        self.width.saturating_sub(self.indent() + 1)
    }
}

/// The first row shown of `len`, one line each, when the one under the cursor
/// takes `extra` lines more: the whole of it is always inside `rows`.
pub(crate) fn window(cursor: usize, len: usize, rows: usize, extra: usize) -> usize {
    first_visible(cursor, len, rows.saturating_sub(extra).max(1))
}

/// A fact and the role it is drawn in.
pub(crate) type Unit = (String, &'static str);

/// Whole units, separated, dropped from the end until they fit `room`; the
/// first is cut rather than dropped.
pub(crate) fn fit_units(mut units: Vec<Unit>, room: usize, unicode: bool) -> Vec<Unit> {
    let used = |u: &[Unit]| -> usize {
        u.iter().map(|(t, _)| cells(t)).sum::<usize>() + 5 * u.len().saturating_sub(1)
    };
    while units.len() > 1 && used(&units) > room {
        units.pop();
    }
    if let Some((first, _)) = units.first_mut() {
        *first = task_row::cut(first, room, unicode);
    }
    units
}

/// What a list needs to draw its rows.
pub(crate) struct RowInk<'a> {
    pub theme: &'a Theme,
    pub caps: &'a Caps,
    pub surface: &'a tui::Surface,
}

/// One row: its ID (empty for none), the mark beside it, its lines of text
/// and the word at its right edge.
pub(crate) struct Row<'a> {
    pub id: &'a str,
    pub mark: &'a str,
    pub text: &'a [String],
    pub edge: &'a str,
    pub on: bool,
    /// Drawn quietly: a neighbour of the note being read, or a note that is
    /// no longer open. The words say which; the colour only recedes.
    pub quiet: bool,
}

impl RowInk<'_> {
    pub(crate) fn sty(&self, role: &str) -> RtStyle {
        rt_style(self.theme.role(role), self.caps)
    }

    /// `role` as it reads on the context band, or on the canvas under a
    /// theme that paints no band.
    fn on_band(&self, role: &str) -> RtStyle {
        const BAND: &str = "surface.context";
        rt_style(
            match self.theme.role(BAND).bg {
                None => self.theme.role(role),
                Some(_) if role == "muted" => self.theme.role(BAND),
                Some(_) => self.theme.role_on(role, BAND),
            },
            self.caps,
        )
    }

    /// The list's label line, as `pick` draws its own: what the rows are and
    /// their order.
    pub(crate) fn label(&self, frame: &mut Frame, area: Rect, y: u16, what: &str, order: &str) {
        let gap = (area.width as usize)
            .saturating_sub(2 + render::width(what) + render::width(order))
            .max(1);
        let spans = vec![
            Span::styled(format!(" {what}"), self.sty("table.label")),
            Span::raw(" ".repeat(gap)),
            Span::styled(order.to_string(), self.sty("table.label")),
        ];
        line_at(frame, area, y, area.x, spans);
    }

    /// Draws the row from `y` and returns the row under it. The selected one
    /// lies on the mint band, continuation lines and all.
    pub(crate) fn row(&self, frame: &mut Frame, area: Rect, y: u16, c: &Cols, row: &Row) -> u16 {
        let accent = self.sty("accent");
        let marker = match (row.on, self.caps.unicode) {
            (true, true) => " ▸ ",
            (true, false) => " > ",
            _ => "   ",
        };
        let words = match (row.on, row.quiet) {
            (true, _) => accent.add_modifier(Modifier::BOLD),
            (false, true) => self.sty("muted"),
            (false, false) => RtStyle::default(),
        };
        let quiet = if row.on { accent } else { self.sty("muted") };
        for (i, text) in row.text.iter().enumerate() {
            let mut spans = Vec::new();
            if i == 0 {
                spans.push(Span::styled(marker, accent));
                if c.id_w > 0 {
                    spans.push(Span::styled(
                        task_row::fill(row.id, c.id_w + 1, true),
                        quiet,
                    ));
                    spans.push(Span::styled(task_row::fill(row.mark, 2, true), accent));
                }
            } else {
                spans.push(Span::raw(" ".repeat(c.indent())));
            }
            spans.push(Span::styled(
                task_row::fill(text, c.text_w(), self.caps.unicode),
                words,
            ));
            if i == 0 {
                let pad = c.edge_w.saturating_sub(cells(row.edge));
                spans.push(Span::raw(" ".repeat(2 + pad)));
                spans.push(Span::styled(row.edge.to_string(), quiet));
            }
            let y = y + i as u16;
            line_at(frame, area, y, area.x, spans);
            if row.on {
                let band = Rect::new(area.x, y, area.width, 1);
                self.surface.paint_selected(frame, band);
            }
        }
        y + row.text.len() as u16
    }

    /// One quieter line under the selected row, on the context band.
    pub(crate) fn context(
        &self,
        frame: &mut Frame,
        area: Rect,
        y: u16,
        indent: usize,
        units: Vec<Unit>,
    ) {
        let sep = if self.caps.unicode { "  ·  " } else { "  -  " };
        let mut spans = vec![Span::raw(" ".repeat(indent))];
        for (n, (text, role)) in units.into_iter().enumerate() {
            if n > 0 {
                spans.push(Span::styled(sep, self.on_band("muted")));
            }
            spans.push(Span::styled(text, self.on_band(role)));
        }
        line_at(frame, area, y, area.x, spans);
        let band = Rect::new(area.x, y, area.width, 1);
        self.surface.paint_context(frame, band);
    }
}

/// `1–8 of 14`, or nothing while the whole list is on screen.
pub(crate) fn range(first: usize, shown: usize, len: usize, unicode: bool) -> Option<String> {
    let dash = if unicode { "–" } else { "-" };
    (shown < len).then(|| format!("{}{dash}{} of {len}", first + 1, first + shown))
}

/// `line` with each tab as the spaces to its next stop, four cells apart: the
/// frame drops control characters, so a tab-indented line read flush left.
pub(crate) fn expand_tabs(line: &str) -> std::borrow::Cow<'_, str> {
    if !line.contains('\t') {
        return line.into();
    }
    let mut out = String::with_capacity(line.len() + 8);
    let mut at = 0;
    for (i, part) in line.split('\t').enumerate() {
        if i > 0 {
            let to_stop = 4 - at % 4;
            out.push_str(&"    "[..to_stop]);
            at += to_stop;
        }
        out.push_str(part);
        at += cells(part);
    }
    out.into()
}

/// A body in lines of at most `width` cells, verbatim (D241): its own line
/// breaks, its blank lines, its indentation, its runs of spaces and the
/// spaces at the end of a line are kept, and only the white space a wrap
/// breaks at is spent. A word wider than the line, which is a URL more often
/// than not, is broken across as many lines as it needs and never cut: the
/// detail view exists to show a note whole.
///
/// Broken between grapheme clusters and measured in the cells the frame draws
/// ([`cells`], D312): a space that carries a combining mark is a character
/// like any other, and a joined emoji stays one.
pub fn wrap_body(body: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let mut out = Vec::new();
    for raw in body.lines() {
        wrap_line(&expand_tabs(raw), width, &mut out);
    }
    out
}

fn wrap_line(line: &str, width: usize, out: &mut Vec<String>) {
    if cells(line) <= width {
        out.push(line.to_string());
        return;
    }
    let blank = |g: &str| g.chars().all(char::is_whitespace);
    let (mut now, mut used) = (String::new(), 0);
    // `text` after what `now` holds, on as many lines as it takes.
    let spill = |now: &mut String, used: &mut usize, text: &str, out: &mut Vec<String>| {
        for g in text.graphemes(true) {
            let w = cells(g);
            if *used + w > width && *used > 0 {
                out.push(std::mem::take(now));
                *used = 0;
            }
            now.push_str(g);
            *used += w;
        }
    };
    // White space waits here until the word after it is placed: kept when the
    // word fits behind it, spent when the word wraps.
    let mut gap = "";
    // No word yet, so what there is is indentation.
    let mut indented = true;
    let mut rest = line;
    while let Some(first) = rest.graphemes(true).next() {
        let ws = blank(first);
        let end = rest
            .grapheme_indices(true)
            .find(|(_, g)| blank(g) != ws)
            .map_or(rest.len(), |(i, _)| i);
        let (run, tail) = rest.split_at(end);
        rest = tail;
        if ws && indented {
            // Indentation is text: it takes the cells it takes.
            spill(&mut now, &mut used, run, out);
            continue;
        }
        if ws {
            gap = run;
            continue;
        }
        let (gw, w) = (cells(gap), cells(run));
        if used + gw + w <= width {
            now.push_str(gap);
            now.push_str(run);
            used += gw + w;
        } else {
            // A word too long for the line starts right behind its
            // indentation; any other wraps.
            if used > 0 && !indented {
                out.push(std::mem::take(&mut now));
                used = 0;
            }
            spill(&mut now, &mut used, run, out);
        }
        gap = "";
        indented = false;
    }
    // Spaces at the end, up to the edge: past it there is nothing to see.
    now.push_str(task_row::head(gap, width.saturating_sub(used)).0);
    out.push(now);
}

/// What the tests of both browsers press and read.
#[cfg(test)]
pub(crate) mod testing {
    use crate::theme::{Caps, Theme};
    use ratatui::buffer::Buffer;
    use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use ratatui::Frame;

    pub(crate) fn press(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    /// `c` as Windows reports it when the layout needs AltGr for it.
    pub(crate) fn altgr(c: char) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL | KeyModifiers::ALT)
    }

    pub(crate) fn ctrl(c: char) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL)
    }

    pub(crate) fn row(buf: &Buffer, y: u16) -> String {
        (0..buf.area().width)
            .map(|x| buf[(x, y)].symbol())
            .collect()
    }

    pub(crate) fn all(buf: &Buffer) -> String {
        (0..buf.area().height)
            .map(|y| row(buf, y))
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// The row the cursor glyph is on.
    fn marked(buf: &Buffer) -> u16 {
        (0..buf.area().height)
            .find(|&y| (0..buf.area().width).any(|x| buf[(x, y)].symbol() == "\u{25b8}"))
            .expect("a cursor row")
    }

    /// D301: under slate the list sits on the canvas, the cursor row on the
    /// mint band, and the key bar on its strip.
    pub(crate) fn assert_slate(render: impl FnOnce(&Theme, &Caps, &mut Frame)) {
        let th = crate::theme::load("slate", None);
        let caps = Caps {
            depth: crate::theme::ColorDepth::Truecolor,
            ansi: true,
            unicode: true,
        };
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 24)).unwrap();
        term.draw(|f| render(&th, &caps, f)).unwrap();
        let buf = term.backend().buffer().clone();
        crate::tui::testing::assert_slate_ground(&buf, marked(&buf), 0..40, 23);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrap_body_keeps_breaks_and_splits_only_what_cannot_fit() {
        assert_eq!(
            wrap_body("one two three\n\nfour", 9),
            ["one two", "three", "", "four"]
        );
        assert_eq!(wrap_body("ab abcdefgh", 4), ["ab", "abcd", "efgh"]);
    }

    /// A note is shown verbatim (D241): an indented snippet keeps its
    /// indentation and its runs of spaces. Only the space a wrap breaks at
    /// is spent, and a wide character still counts two cells.
    #[test]
    fn wrap_body_keeps_indentation_and_runs_of_spaces() {
        let snippet = "fn main() {\n    let a  =  1;\n}";
        assert_eq!(
            wrap_body(snippet, 40),
            ["fn main() {", "    let a  =  1;", "}"]
        );
        assert_eq!(wrap_body("  ab  cd  ef", 8), ["  ab  cd", "ef"]);
        assert_eq!(wrap_body("日本語 x", 6), ["日本語", "x"]);
        let url = format!("    https://example.com/{}", "a".repeat(30));
        assert_eq!(wrap_body(&url, 20).concat(), url, "the url was cut");
    }

    /// A note is what was typed: its trailing spaces, its blank lines at the
    /// end and an indentation as wide as the screen are part of it (#74).
    #[test]
    fn wrap_body_keeps_trailing_spaces_blank_lines_and_a_wide_indent() {
        assert_eq!(
            wrap_body("a  \n   \nb\n\n\n", 8),
            ["a  ", "   ", "b", "", ""]
        );
        let deep = format!("{}x", " ".repeat(10));
        assert_eq!(wrap_body(&deep, 8), ["        ", "  x"]);
        assert_eq!(wrap_body("one two ", 8), ["one two "]);
        assert_eq!(wrap_body("one two   ", 8), ["one two "]);
    }

    /// A tab is indentation too. The frame drops control characters, so a
    /// tab-indented snippet read as flush left.
    #[test]
    fn a_tab_keeps_its_indentation() {
        assert_eq!(wrap_body("if x:\n\tgo\tnow", 40), ["if x:", "    go  now"]);
    }
}
