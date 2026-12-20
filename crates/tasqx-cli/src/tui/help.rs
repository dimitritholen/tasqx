//! The help screen `?` opens on every full-screen view (D302).
//!
//! It is drawn from the same [`Key`] tables the screen's key strip reads, so
//! the strip and the help cannot drift (D62): a binding the strip offers is
//! one this screen lists, in the same words the table holds. What the tables
//! cannot say, a screen adds as [`Help::notes`]: what the panels are, and what
//! a key means when it means different things in different places (`s` sorts
//! on the dashboard and starts a task in `pick`).
//!
//! The help takes the whole frame, so nothing behind it competes with it. It
//! is modal: any key closes it and does nothing else, so the screen comes back
//! with its focus, selection and filter as they were. The one exception is a
//! help taller than the window, where `j`/`k` (and the arrows) scroll it and
//! the strip says so; `ctrl-c` is each screen's own and still leaves.

use std::cell::Cell;

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind};
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use crate::render;
use crate::tui::{key_bar, Hint, Key};

/// One screen's help: the tables its strip draws from, and the notes the
/// tables cannot carry.
pub(crate) struct Help {
    /// The screen's name, drawn on the help's header.
    pub screen: &'static str,
    /// The key tables, each under a label. A binding already listed under an
    /// earlier label, in the same words, is not listed again, so the modes of
    /// one screen can share their movement keys without repeating them.
    pub sections: &'static [Section],
    /// `(topic, sentence)`: the things a binding's one line cannot say.
    pub notes: &'static [(&'static str, &'static str)],
}

/// One labelled table on the help screen.
pub(crate) struct Section {
    /// Drawn in capitals, as the screens draw their panel labels, so it
    /// names no key: `s` would read as `S`.
    pub title: &'static str,
    pub keys: &'static [Key],
    /// When not empty, only the bindings of `keys` whose `Key::keys` is one
    /// of these: another screen's table, cut to what means something else
    /// there (the dashboard shows `pick`'s Enter and `s`, not its movement).
    pub only: &'static [&'static str],
}

/// The `?` binding, the same in every table that offers it. Ranked right
/// after a screen's own first key: when a narrow strip has dropped hints, this
/// is the key that gets every one of them back.
pub(crate) const HELP_KEY: Key = Key {
    keys: "?",
    help: "all the keys, and what each does here",
    footer: Some(Hint {
        keys: "?",
        word: "keys",
        rank: 1,
    }),
};

/// The help's own strip when it fits the window: any key closes it.
pub(crate) const KEYS: &[Key] = &[Key {
    keys: "any key",
    help: "close the help and go back to the screen as it was",
    footer: Some(Hint {
        keys: "any key",
        word: "closes help",
        rank: 0,
    }),
}];

/// The help's strip when it is taller than the window.
pub(crate) const SCROLL_KEYS: &[Key] = &[
    Key {
        keys: "j / k",
        help: "scroll the help (the arrows too)",
        footer: Some(Hint {
            keys: "j/k",
            word: "scroll",
            rank: 0,
        }),
    },
    Key {
        keys: "q / any other key",
        help: "close the help and go back to the screen as it was",
        // `q` stands for every other key: a 40-column strip has room for the
        // scroll keys, where the reader is and one short way out.
        footer: Some(Hint {
            keys: "q",
            word: "close",
            rank: 0,
        }),
    },
];

/// Whether the help is open, and how far it is scrolled.
///
/// `max` is the last scroll the drawn frame allowed: the draw is the only
/// place that knows the window, and it writes the bound back so the next `j`
/// stops at the bottom instead of counting past it.
#[derive(Debug, Default)]
pub(crate) struct State {
    open: bool,
    scroll: usize,
    max: Cell<usize>,
}

impl State {
    pub(crate) fn is_open(&self) -> bool {
        self.open
    }

    /// Open the help at its top.
    pub(crate) fn open(&mut self) {
        self.open = true;
        self.scroll = 0;
    }

    /// A key while the help may be open. `true` when the help took it: then
    /// the screen must do nothing else with it. A closed help takes nothing,
    /// so the screen's own `?` is what opens it.
    pub(crate) fn on_key(&mut self, key: &KeyEvent) -> bool {
        if !self.open {
            return false;
        }
        if key.kind != KeyEventKind::Press {
            return true;
        }
        // The last frame's bound: a window enlarged since the last key left
        // `scroll` deeper than that frame could show, and stepping from there
        // moved nothing on screen.
        let max = self.max.get();
        self.scroll = self.scroll.min(max);
        match key.code {
            KeyCode::Char('j') | KeyCode::Down if max > 0 => {
                self.scroll = (self.scroll + 1).min(max);
            }
            KeyCode::Char('k') | KeyCode::Up if max > 0 => {
                self.scroll = self.scroll.saturating_sub(1);
            }
            _ => {
                self.open = false;
                self.scroll = 0;
            }
        }
        true
    }

    #[cfg(test)]
    pub(crate) fn scroll(&self) -> usize {
        self.scroll
    }
}

/// The help's body at `width`: each section's label and its bindings, then
/// the notes, the keys in a column measured from what is drawn in it.
pub(crate) fn lines(
    help: &Help,
    width: u16,
    sty: &dyn Fn(&str) -> Style,
    unicode: bool,
) -> Vec<Line<'static>> {
    // A binding is shown once: one whose sentence an earlier one already
    // gave, for every key it names (`q` after `q / esc`), is left out.
    let mut seen: Vec<(Vec<&str>, &str)> = Vec::new();
    let mut shown: Vec<(&'static str, Vec<&'static Key>)> = Vec::new();
    for s in help.sections {
        let keys: Vec<&Key> = s
            .keys
            .iter()
            .filter(|k| s.only.is_empty() || s.only.contains(&k.keys))
            .filter(|k| {
                let tokens: Vec<&str> = k.keys.split(" / ").collect();
                let new = !seen
                    .iter()
                    .any(|(had, help)| *help == k.help && tokens.iter().all(|t| had.contains(t)));
                if new {
                    seen.push((tokens, k.help));
                }
                new
            })
            .collect();
        if !keys.is_empty() {
            shown.push((s.title, keys));
        }
    }
    let col = shown
        .iter()
        .flat_map(|(_, ks)| ks.iter().map(|k| render::width(k.keys)))
        .chain(help.notes.iter().map(|(t, _)| render::width(t)))
        .max()
        .unwrap_or(0)
        + 3;
    // Two cells of margin, the key column, then the sentence. A window too
    // narrow for the column still gets a sentence of at least a few cells.
    let text_w = (width as usize).saturating_sub(2 + col).max(8);
    let row = |label: &str, label_style: Style, text: &str| -> Vec<Line<'static>> {
        let mut out = Vec::new();
        for (i, part) in wrap(text, text_w, unicode).into_iter().enumerate() {
            let left = if i == 0 { label } else { "" };
            out.push(Line::from(vec![
                Span::raw("  "),
                Span::styled(render::pad(left, col), label_style),
                Span::raw(part),
            ]));
        }
        out
    };

    let mut out = Vec::new();
    for (title, keys) in shown {
        if !out.is_empty() {
            out.push(Line::raw(""));
        }
        out.push(Line::from(vec![
            Span::raw("  "),
            Span::styled(title.to_uppercase(), sty("table.label")),
        ]));
        for k in keys {
            out.extend(row(k.keys, sty("accent"), k.help));
        }
    }
    if !help.notes.is_empty() {
        out.push(Line::raw(""));
        for (topic, text) in help.notes {
            out.extend(row(topic, sty("header"), text));
        }
    }
    out
}

/// Cut `text` into lines of at most `width` cells at spaces; a word wider than
/// a line is cut by cells, so nothing is drawn past the edge.
fn wrap(text: &str, width: usize, unicode: bool) -> Vec<String> {
    let mut lines = Vec::new();
    let mut cur = String::new();
    for word in text.split_whitespace() {
        let word = if render::width(word) > width {
            render::truncate(word, width, unicode)
        } else {
            word.to_string()
        };
        let extra = usize::from(!cur.is_empty());
        if !cur.is_empty() && render::width(&cur) + extra + render::width(&word) > width {
            lines.push(std::mem::take(&mut cur));
        }
        if !cur.is_empty() {
            cur.push(' ');
        }
        cur.push_str(&word);
    }
    if !cur.is_empty() || lines.is_empty() {
        lines.push(cur);
    }
    lines
}

/// Draw `help` over the whole frame: a header naming the screen, the body
/// from `state`'s scroll, and the help's own strip on the bottom row.
pub(crate) fn draw(
    frame: &mut Frame,
    help: &Help,
    state: &State,
    sty: &dyn Fn(&str) -> Style,
    surface: &crate::tui::Surface,
    unicode: bool,
) {
    let area = frame.area();
    if area.width == 0 || area.height == 0 {
        return;
    }
    // A screen like the others (D301): the theme's canvas under it all, and
    // its strip under the keys.
    frame.render_widget(ratatui::widgets::Clear, area);
    surface.paint_canvas(frame);
    let title = "tasqx keys";
    let gap = (area.width as usize)
        .saturating_sub(2 + render::width(title) + render::width(help.screen) + 1)
        .max(3);
    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::raw(" "),
            Span::styled(title, sty("header")),
            Span::raw(" ".repeat(gap)),
            Span::styled(help.screen, sty("muted")),
        ])),
        Rect { height: 1, ..area },
    );

    // The header and the blank under it, the blank above the strip, and the
    // strip.
    let rows = (area.height as usize).saturating_sub(4);
    let body = lines(help, area.width, sty, unicode);
    let max = body.len().saturating_sub(rows);
    state.max.set(max);
    let scroll = state.scroll.min(max);
    if rows > 0 {
        let visible: Vec<Line> = body.into_iter().skip(scroll).take(rows).collect();
        frame.render_widget(
            Paragraph::new(visible),
            Rect {
                y: area.y + 2,
                height: rows as u16,
                ..area
            },
        );
    }
    let (table, position) = if max > 0 {
        (SCROLL_KEYS, Some((scroll, rows, rows + max)))
    } else {
        (KEYS, None)
    };
    let strip = Rect {
        y: area.bottom() - 1,
        height: 1,
        ..area
    };
    surface.paint_strip(frame, strip);
    frame.render_widget(
        Paragraph::new(Line::from(key_bar(
            table,
            area.width,
            position,
            surface.key,
            surface.keys,
            unicode,
        ))),
        strip,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::backend::TestBackend;
    use ratatui::crossterm::event::KeyModifiers;
    use ratatui::Terminal;

    const ONE: &[Key] = &[
        Key {
            keys: "j / k",
            help: "move down / up",
            footer: None,
        },
        Key {
            keys: "s",
            help: "sort the list",
            footer: None,
        },
        HELP_KEY,
    ];
    const TWO: &[Key] = &[
        Key {
            keys: "j / k",
            help: "move down / up",
            footer: None,
        },
        Key {
            keys: "j",
            help: "move down / up",
            footer: None,
        },
        Key {
            keys: "s",
            help: "start the task and leave",
            footer: None,
        },
    ];
    const HELP: Help = Help {
        screen: "sample",
        sections: &[
            Section {
                title: "On the list",
                keys: ONE,
                only: &[],
            },
            Section {
                title: "In the other place",
                keys: TWO,
                only: &[],
            },
        ],
        notes: &[(
            "Enter",
            "reads the row under the cursor; it never starts it",
        )],
    };

    fn press(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn text(state: &State, w: u16, h: u16, unicode: bool) -> Vec<String> {
        let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
        let sty = |_: &str| Style::default();
        let surface = crate::tui::Surface::of(
            &crate::theme::load("nord", None),
            &crate::theme::Caps::PLAIN,
        );
        term.draw(|f| draw(f, &HELP, state, &sty, &surface, unicode))
            .unwrap();
        let buf = term.backend().buffer().clone();
        (0..h)
            .map(|y| (0..w).map(|x| buf[(x, y)].symbol()).collect::<String>())
            .collect()
    }

    #[test]
    fn the_help_lists_every_binding_once_and_tells_the_two_meanings_apart() {
        let all = text(&State::default(), 80, 24, true).join("\n");
        assert_eq!(all.matches("move down / up").count(), 1, "{all}");
        assert!(all.contains("ON THE LIST") && all.contains("IN THE OTHER PLACE"));
        assert!(all.contains("sort the list") && all.contains("start the task and leave"));
        assert!(
            all.contains("Enter") && all.contains("never starts it"),
            "{all}"
        );
        assert!(all.lines().next().unwrap().contains("tasqx keys"));
        assert!(all.lines().next().unwrap().trim_end().ends_with("sample"));
        assert!(
            all.lines().last().unwrap().contains("any key closes help"),
            "{all}"
        );
    }

    /// Scrolled to the bottom of a small window, then enlarged: the first `k`
    /// moves up from what the bigger window shows, not from the deeper offset
    /// the small one allowed (which left the range stuck at its last line).
    #[test]
    fn a_resize_does_not_leave_the_scroll_stuck_past_the_new_bottom() {
        let mut st = State::default();
        st.open();
        text(&st, 40, 8, true);
        for _ in 0..50 {
            st.on_key(&press(KeyCode::Char('j')));
        }
        let small = st.scroll();
        let tall = text(&st, 40, 11, true);
        let bottom = st.max.get();
        assert!(bottom < small, "the taller window has less to scroll");
        assert!(tall[10].contains(&format!("of {}", bottom + 7)), "{tall:?}");
        st.on_key(&press(KeyCode::Char('k')));
        assert_eq!(
            st.scroll(),
            bottom - 1,
            "k moves up from the bottom on screen"
        );
        let after = text(&st, 40, 11, true);
        assert_ne!(after, tall, "the frame moved");
    }

    #[test]
    fn a_help_taller_than_the_window_scrolls_and_says_so() {
        let mut st = State::default();
        st.open();
        let first = text(&st, 40, 8, true);
        assert!(
            first[7].contains("j/k scroll") && first[7].contains("q close"),
            "{first:?}"
        );
        assert!(first[7].contains("of "), "{first:?}");
        assert!(st.on_key(&press(KeyCode::Char('j'))));
        assert!(st.is_open() && st.scroll() == 1, "j scrolls");
        for _ in 0..50 {
            st.on_key(&press(KeyCode::Down));
        }
        let bottom = text(&st, 40, 8, true);
        assert_eq!(st.scroll(), st.max.get(), "scrolling stops at the bottom");
        assert!(bottom.join("\n").contains("never starts it"), "{bottom:?}");
        assert!(st.on_key(&press(KeyCode::Char('k'))));
        assert!(st.is_open());
        assert!(
            st.on_key(&press(KeyCode::Char('x'))),
            "any other key closes"
        );
        assert!(!st.is_open());
    }

    #[test]
    fn a_help_that_fits_closes_on_any_key_and_a_closed_one_takes_nothing() {
        let mut st = State::default();
        assert!(
            !st.on_key(&press(KeyCode::Char('j'))),
            "closed: the screen's key"
        );
        st.open();
        text(&st, 80, 24, true);
        assert!(
            st.on_key(&press(KeyCode::Char('j'))),
            "open: the help's key"
        );
        assert!(!st.is_open(), "j closes a help with nothing to scroll");
        st.open();
        let mut release = press(KeyCode::Char('q'));
        release.kind = KeyEventKind::Release;
        assert!(
            st.on_key(&release) && st.is_open(),
            "a release is not a press"
        );
    }

    #[test]
    fn every_word_is_reachable_by_scrolling_down_to_the_floor() {
        for (w, h) in [(40u16, 12u16), (56, 16), (60, 20)] {
            for unicode in [true, false] {
                let mut st = State::default();
                st.open();
                let mut seen = String::new();
                for _ in 0..40 {
                    for line in text(&st, w, h, unicode) {
                        seen.push_str(&line);
                        seen.push('\n');
                    }
                    st.on_key(&press(KeyCode::Char('j')));
                }
                let words: String = seen.split_whitespace().collect::<Vec<_>>().join(" ");
                for s in [ONE, TWO].iter().flat_map(|t| t.iter()).map(|k| k.help) {
                    for word in s.split_whitespace() {
                        assert!(words.contains(word), "{w}x{h}: {word:?} of {s:?}");
                    }
                }
            }
        }
    }
}
