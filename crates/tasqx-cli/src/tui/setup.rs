//! The `tasqx setup` checklist (D159).
//!
//! Same split as every screen on the `tui` foundation (D26): [`App`] folds a
//! key into state and answers with an [`Action`]; [`render`] draws it and
//! decides nothing. Installing is the caller's, after the screen has closed,
//! so its result lines land on the normal screen where they can be read.

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::layout::{Constraint, Layout};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use crate::render;
use crate::setup::{Item, Status};
use crate::theme::{Caps, Theme};
use crate::tui::help::{self, Section};
use crate::tui::{key_bar, rt_style, Hint, Key};

pub const KEYS: &[Key] = &[
    Key {
        keys: "j / k / down / up",
        help: "move down / up",
        footer: Some(Hint {
            keys: "j/k",
            word: "move",
            rank: 2,
        }),
    },
    Key {
        keys: "space",
        help: "tick or untick the item under the cursor",
        footer: Some(Hint {
            keys: "space",
            word: "toggle",
            rank: 0,
        }),
    },
    Key {
        keys: "enter",
        help: "install every ticked item; a ticked item that differs is replaced",
        footer: Some(Hint {
            keys: "enter",
            word: "install",
            rank: 0,
        }),
    },
    help::HELP_KEY,
    Key {
        keys: "q / esc / ctrl-c",
        help: "leave without installing anything",
        footer: Some(Hint {
            keys: "q",
            word: "quit",
            rank: 0,
        }),
    },
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    Install,
    Quit,
}

pub struct Row {
    pub item: &'static Item,
    pub status: Status,
    pub ticked: bool,
}

pub struct App {
    pub rows: Vec<Row>,
    pub cursor: usize,
    /// Where the items go, as the header names it (`~`).
    pub at: String,
    /// The help screen `?` opens (D302).
    help: help::State,
}

/// What `?` shows on the setup screen (D302).
pub(crate) const HELP: help::Help = help::Help {
    screen: "setup",
    sections: &[Section {
        title: "Choosing what to install",
        keys: KEYS,
        only: &[],
    }],
    notes: &[(
        "enter",
        "installs every ticked item at once and then leaves; nothing is \
         written before it. What is not installed starts ticked.",
    )],
};

impl App {
    /// Ticked by default: whatever is not installed yet. A `differs` skill
    /// starts unticked, because ticking it is what replaces the user's file.
    pub fn new(found: Vec<(&'static Item, Status)>, at: String) -> Self {
        let rows = found
            .into_iter()
            .map(|(item, status)| Row {
                item,
                status,
                ticked: status == Status::NotInstalled,
            })
            .collect();
        App {
            rows,
            cursor: 0,
            at,
            help: help::State::default(),
        }
    }

    pub fn ticked(&self) -> impl Iterator<Item = &'static Item> + '_ {
        self.rows.iter().filter(|r| r.ticked).map(|r| r.item)
    }

    pub fn on_key(&mut self, key: KeyEvent) -> Option<Action> {
        // Windows reports a release for every press.
        if key.kind != KeyEventKind::Press {
            return None;
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            return Some(Action::Quit);
        }
        // Open, the help takes every other key and acts on nothing behind it.
        if self.help.on_key(&key) {
            return None;
        }
        let last = self.rows.len().saturating_sub(1);
        match key.code {
            KeyCode::Char('?') => self.help.open(),
            KeyCode::Char('q') | KeyCode::Esc => return Some(Action::Quit),
            KeyCode::Enter => return Some(Action::Install),
            KeyCode::Char(' ') => {
                if let Some(r) = self.rows.get_mut(self.cursor) {
                    r.ticked = !r.ticked;
                }
            }
            KeyCode::Down | KeyCode::Char('j') => self.cursor = (self.cursor + 1).min(last),
            KeyCode::Up | KeyCode::Char('k') => self.cursor = self.cursor.saturating_sub(1),
            _ => {}
        }
        None
    }
}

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
    let [head, body, foot] = Layout::vertical([
        Constraint::Length(2),
        Constraint::Min(1),
        Constraint::Length(1),
    ])
    .areas(area);

    let title = "tasqx setup";
    let at = format!("under {}", app.at);
    let gap = (area.width as usize).saturating_sub(render::width(title) + render::width(&at));
    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(title, sty("header")),
            Span::raw(" ".repeat(gap.max(3))),
            Span::styled(at, sty("muted")),
        ])),
        head,
    );

    let marker = if caps.unicode { "▸" } else { ">" };
    let name_w = app
        .rows
        .iter()
        .map(|r| render::width(r.item.name))
        .max()
        .unwrap_or(0)
        + 2;
    let what_w = app
        .rows
        .iter()
        .map(|r| render::width(r.item.what))
        .max()
        .unwrap_or(0)
        + 3;
    let mut lines: Vec<Line> = Vec::new();
    let mut group = "";
    for (i, r) in app.rows.iter().enumerate() {
        if r.item.tool.label != group {
            // A blank line ahead of every heading but the first (house rule 7).
            if !group.is_empty() {
                lines.push(Line::raw(""));
            }
            group = r.item.tool.label;
            lines.push(Line::styled(format!("  {group}"), sty("table.label")));
        }
        let here = i == app.cursor;
        let spans = vec![
            Span::styled(
                if here {
                    format!("{marker} ")
                } else {
                    "  ".into()
                },
                sty("accent"),
            ),
            Span::raw(if r.ticked { "[x] " } else { "[ ] " }),
            Span::raw(render::pad(r.item.name, name_w)),
            Span::styled(render::pad(r.item.what, what_w), sty("muted")),
            Span::styled(
                r.status.label(),
                if r.status.wants_attention() {
                    sty("warn")
                } else {
                    sty("muted")
                },
            ),
        ];
        lines.push(Line::from(if here {
            crate::tui::band(spans, surface.selected, body.width as usize)
        } else {
            spans
        }));
    }
    frame.render_widget(Paragraph::new(lines), body);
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::setup::ITEMS;
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;

    fn app() -> App {
        App::new(
            vec![
                (&ITEMS[0], Status::NotInstalled),
                (&ITEMS[1], Status::Differs),
                (&ITEMS[2], Status::Current),
            ],
            "~".into(),
        )
    }

    fn press(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn names(a: &App) -> Vec<&'static str> {
        a.ticked().map(|i| i.name).collect()
    }

    #[test]
    fn only_what_is_not_installed_starts_ticked() {
        assert_eq!(names(&app()), ["mcp"]);
    }

    #[test]
    fn space_toggles_the_row_under_the_cursor_and_the_cursor_clamps() {
        let mut a = app();
        assert_eq!(a.on_key(press(KeyCode::Char(' '))), None);
        assert!(names(&a).is_empty());
        a.on_key(press(KeyCode::Up));
        assert_eq!(a.cursor, 0);
        for _ in 0..5 {
            a.on_key(press(KeyCode::Char('j')));
        }
        assert_eq!(a.cursor, 2);
        a.on_key(press(KeyCode::Char(' ')));
        assert_eq!(names(&a), ["retro"]);
        let mut release = press(KeyCode::Char(' '));
        release.kind = KeyEventKind::Release;
        a.on_key(release);
        assert_eq!(names(&a), ["retro"], "a release is not a second press");
    }

    #[test]
    fn enter_installs_and_q_esc_ctrl_c_quit() {
        let mut a = app();
        assert_eq!(a.on_key(press(KeyCode::Enter)), Some(Action::Install));
        assert_eq!(a.on_key(press(KeyCode::Char('q'))), Some(Action::Quit));
        assert_eq!(a.on_key(press(KeyCode::Esc)), Some(Action::Quit));
        let ctrl_c = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
        assert_eq!(a.on_key(ctrl_c), Some(Action::Quit));
    }

    /// Under `tui::FLOOR` the screen draws the "window too small" lines and
    /// nothing else (owner ruling 2026-12-20).
    #[test]
    fn under_the_floor_the_screen_says_the_window_is_too_small() {
        let th = crate::theme::load("nord", None);
        let text = |w: u16, h: u16| {
            let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
            term.draw(|f| render(&app(), &th, &Caps::PLAIN, f)).unwrap();
            let buf = term.backend().buffer().clone();
            (0..h)
                .map(|y| (0..w).map(|x| buf[(x, y)].symbol()).collect::<String>())
                .collect::<Vec<_>>()
                .join("\n")
        };
        let small = text(39, 12);
        assert!(
            small.contains("window too small") && small.contains("39x12 · needs 40x12"),
            "{small}"
        );
        assert!(!text(40, 12).contains("too small"));
    }

    #[test]
    fn the_screen_draws_groups_ticks_and_statuses() {
        let caps = Caps {
            depth: crate::theme::ColorDepth::Truecolor,
            ansi: true,
            unicode: true,
        };
        let th = crate::theme::load("nord", None);
        let mut term = Terminal::new(TestBackend::new(72, 12)).unwrap();
        term.draw(|f| render(&app(), &th, &caps, f)).unwrap();
        let buf = term.backend().buffer();
        let text: Vec<String> = (0..buf.area().height)
            .map(|y| {
                (0..buf.area().width)
                    .map(|x| buf[(x, y)].symbol())
                    .collect::<String>()
            })
            .collect();
        let all = text.join("\n");
        assert!(
            text[0].starts_with("tasqx setup") && text[0].contains("under ~"),
            "{all}"
        );
        let line = |needle: &str| text.iter().find(|l| l.contains(needle)).unwrap();
        assert!(line("Claude Code").trim() == "Claude Code", "{all}");
        assert!(line("mcp").starts_with("▸ [x] mcp") && line("mcp").contains("not installed"));
        assert!(
            line("tasqx-workflow").contains("[ ]") && line("tasqx-workflow").contains("differs")
        );
        assert!(line("retro").contains("current"), "{all}");
        assert!(
            all.contains("enter install") && all.contains("q quit"),
            "{all}"
        );
    }

    /// D301: under slate the cursor row is the mint band and the key bar a
    /// strip.
    #[test]
    fn under_slate_the_cursor_row_is_the_band_and_the_keys_a_strip() {
        let caps = Caps {
            depth: crate::theme::ColorDepth::Truecolor,
            ansi: true,
            unicode: true,
        };
        let th = crate::theme::load("slate", None);
        let mut term = Terminal::new(TestBackend::new(72, 12)).unwrap();
        term.draw(|f| render(&app(), &th, &caps, f)).unwrap();
        let buf = term.backend().buffer().clone();
        let y = (0..12)
            .find(|&y| (0..72).any(|x| buf[(x, y)].symbol() == "\u{25b8}"))
            .expect("a cursor row");
        crate::tui::testing::assert_slate_ground(&buf, y, 0..72, 11);
    }

    /// D302, #35: the table and `on_key` agree both ways: every key it names
    /// does something, and every key it leaves out does nothing.
    #[test]
    fn the_key_table_and_the_handler_agree() {
        let make = || {
            let mut a = app();
            a.on_key(press(KeyCode::Char('j')));
            a
        };
        let state = |a: &App| (a.cursor, names(a), a.help.is_open());
        crate::tui::testing::assert_table_agrees(
            "setup",
            KEYS,
            crate::tui::testing::Input::Keys,
            &|ev| {
                let mut a = make();
                let before = state(&a);
                let action = a.on_key(ev);
                action.is_some() || state(&a) != before
            },
        );
    }

    /// `?` opens the help, and the key that closes it installs nothing and
    /// leaves the ticks and the cursor as they were.
    #[test]
    fn closing_the_help_restores_the_screen_behind_it() {
        let mut a = app();
        a.on_key(press(KeyCode::Char('j')));
        let before = (a.cursor, names(&a));
        assert_eq!(a.on_key(press(KeyCode::Char('?'))), None);
        let th = crate::theme::load("nord", None);
        let mut term = Terminal::new(TestBackend::new(60, 20)).unwrap();
        term.draw(|f| render(&a, &th, &Caps::PLAIN, f)).unwrap();
        let buf = term.backend().buffer().clone();
        let text: String = (0..20)
            .map(|y| (0..60).map(|x| buf[(x, y)].symbol()).collect::<String>() + "\n")
            .collect();
        assert!(
            text.contains("tasqx keys") && text.contains("install every ticked"),
            "{text}"
        );
        for (i, close) in [KeyCode::Enter, KeyCode::Char(' '), KeyCode::Char('q')]
            .into_iter()
            .enumerate()
        {
            if i > 0 {
                a.on_key(press(KeyCode::Char('?')));
            }
            assert!(a.help.is_open());
            assert_eq!(
                a.on_key(press(close)),
                None,
                "{close:?} acted behind the help"
            );
            assert_eq!((a.cursor, names(&a)), before, "{close:?}");
        }
    }
}
