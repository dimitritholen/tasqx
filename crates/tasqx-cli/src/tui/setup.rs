//! The `tasqx setup` checklist (D159, D326).
//!
//! Rows are grouped by client. The focused one opens a context band under it,
//! as the task row does (D312), that says what Enter does with it, which
//! access it grants and where it goes; the line above the strip counts what is
//! checked. No state rests on colour: the cursor is a glyph, a check is `[x]`,
//! and an item that differs says `! differs`.
//!
//! Same split as every screen on the `tui` foundation (D26): [`App`] folds a
//! key into state and answers with an [`Action`]; [`render`] draws it and
//! decides nothing. Installing is the caller's, after the screen has closed,
//! so its result lines land on the normal screen where they can be read.

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use crate::render::{self, truncate, wrap_words};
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
        help: "check or uncheck the item under the cursor; nothing is written",
        footer: Some(Hint {
            keys: "space",
            word: "check",
            rank: 0,
        }),
    },
    Key {
        keys: "enter",
        help: "install every checked item; a checked item that differs is replaced",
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
    /// The file it is written to or registered in, as the band names it.
    pub target: String,
}

pub struct App {
    pub rows: Vec<Row>,
    pub cursor: usize,
    /// Where the items go, as the header names it (`~`).
    pub at: String,
    /// Why the last key did not do what it asks for: said over the count until
    /// the next one.
    say: Option<&'static str>,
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
        "installs every checked item at once and then leaves; nothing is \
         written before it. What is not installed starts checked.",
    )],
};

impl App {
    /// Ticked by default: whatever is not installed yet. A `differs` skill
    /// starts unticked, because ticking it is what replaces the user's file.
    pub fn new(found: Vec<(&'static Item, Status, String)>, at: String) -> Self {
        let rows = found
            .into_iter()
            .map(|(item, status, target)| Row {
                item,
                ticked: status == Status::NotInstalled,
                status,
                target,
            })
            .collect();
        App {
            rows,
            cursor: 0,
            at,
            say: None,
            help: help::State::default(),
        }
    }

    pub fn ticked(&self) -> impl Iterator<Item = &'static Item> + '_ {
        self.rows.iter().filter(|r| r.ticked).map(|r| r.item)
    }

    /// Whether every checked item still is what its row says, by `now`. When
    /// one is not, the rows take the states they have now, each that changed
    /// goes back to how it would start, the cursor goes to the first checked
    /// one that did, and the screen asks again.
    pub fn still_true(&mut self, now: impl Fn(&Item) -> Status) -> bool {
        let states: Vec<Status> = self.rows.iter().map(|r| now(r.item)).collect();
        let first = self
            .rows
            .iter()
            .zip(&states)
            .position(|(r, st)| r.ticked && r.status != *st);
        let Some(first) = first else {
            return true;
        };
        for (r, st) in self.rows.iter_mut().zip(states) {
            if r.status != st {
                r.ticked = st == Status::NotInstalled;
                r.status = st;
            }
        }
        self.cursor = first;
        self.say = Some("Changed on disk, nothing written. Check, then Enter.");
        false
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
        self.say = None;
        let last = self.rows.len().saturating_sub(1);
        match key.code {
            KeyCode::Char('?') => self.help.open(),
            KeyCode::Char('q') | KeyCode::Esc => return Some(Action::Quit),
            // Leaving on Enter with nothing checked read as an install.
            KeyCode::Enter if self.ticked().next().is_none() => {
                self.say = Some("Nothing is checked. Space checks an item.");
            }
            KeyCode::Enter => return Some(Action::Install),
            KeyCode::Char(' ') => {
                if let Some(r) = self.rows.get_mut(self.cursor) {
                    if matches!(r.status, Status::Unreadable(_)) {
                        self.say = Some("Config unreadable: fix it first.");
                    } else {
                        r.ticked = !r.ticked;
                    }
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
struct Look {
    accent: Style,
    chosen: Style,
    label: Style,
    muted: Style,
    warn: Style,
    /// On the context band.
    plain_on: Style,
    warn_on: Style,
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
enum Ground {
    Plain,
    Row(usize),
    Context,
}

struct BodyLine {
    line: Line<'static>,
    ground: Ground,
}

/// Cells before a name: the cursor, the checkbox and their spaces.
const INDENT: usize = 6;

fn starts_group(app: &App, i: usize) -> bool {
    i == 0 || app.rows[i - 1].item.tool.id != app.rows[i].item.tool.id
}

/// The words of a state on a row. What differs or cannot be read carries a mark
/// of its own, as an overdue task does.
fn state(status: &Status) -> String {
    match status {
        Status::Differs | Status::Unreadable(_) => format!("! {}", status.label()),
        _ => status.label().to_string(),
    }
}

/// The list's lines, and which of them are the focused row and its context.
fn body_lines(
    app: &App,
    width: usize,
    roomy: bool,
    room: usize,
    look: &Look,
    unicode: bool,
) -> (Vec<BodyLine>, std::ops::Range<usize>) {
    let widest = |f: &dyn Fn(&Row) -> usize| app.rows.iter().map(f).max().unwrap_or(0);
    // The heading says whose item it is, so a row leaves out the `codex:` that
    // `--only` needs.
    let name_w = widest(&|r| render::width(r.item.base));
    let what_w = widest(&|r| render::width(r.item.what));
    let state_w = render::width(Status::NotInstalled.label());
    // The state is never what gives way: the few words on what an item is go
    // first, and the context line says them in full.
    let gap = width.saturating_sub(INDENT + name_w + state_w).clamp(1, 2);
    let with_what = INDENT + name_w + 2 + what_w + 3 + state_w <= width;

    let plain = |line: Line<'static>| BodyLine {
        line,
        ground: Ground::Plain,
    };
    let mut out: Vec<BodyLine> = Vec::new();
    let mut focus = 0..0;
    for (i, r) in app.rows.iter().enumerate() {
        if starts_group(app, i) {
            if roomy && i > 0 {
                out.push(plain(Line::raw("")));
            }
            out.push(plain(Line::styled(
                format!("  {}", r.item.tool.label),
                look.label,
            )));
        }
        let here = i == app.cursor;
        let marker = match (here, unicode) {
            (false, _) => "  ",
            (true, true) => "▸ ",
            (true, false) => "> ",
        };
        let mut spans = vec![
            Span::styled(marker, look.accent),
            Span::raw(if r.ticked { "[x] " } else { "[ ] " }),
            Span::styled(
                render::pad(r.item.base, name_w + gap),
                if here { look.chosen } else { Style::default() },
            ),
        ];
        if with_what {
            spans.push(Span::styled(
                render::pad(r.item.what, what_w + 3),
                look.muted,
            ));
        }
        spans.push(Span::styled(
            state(&r.status),
            match r.status {
                Status::Differs | Status::Unreadable(_) => look.warn,
                Status::NotInstalled => Style::default(),
                Status::Installed | Status::Current => look.muted,
            },
        ));
        if here {
            focus.start = out.len();
        }
        out.push(BodyLine {
            line: Line::from(spans),
            ground: Ground::Row(i),
        });
        if here {
            let mut said = context(r, r.ticked, width, unicode);
            // Where it goes is what a short window leaves out.
            if said.len() > room {
                said.retain(|(part, _)| *part != Part::Target);
            }
            for (part, text) in said {
                let style = match part {
                    Part::Loud => look.warn_on,
                    _ => look.plain_on,
                };
                out.push(BodyLine {
                    line: Line::from(vec![
                        Span::raw(" ".repeat(INDENT)),
                        Span::styled(text, style),
                    ]),
                    ground: Ground::Context,
                });
            }
            focus.end = out.len();
        }
    }
    (out, focus)
}

/// One part of what the context band says.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Part {
    /// What Enter does with the item as it is checked now.
    Effect,
    /// The same, when that is losing what the user has there, or when
    /// something there is wrong.
    Loud,
    Access,
    Target,
}

/// What the item under the cursor does, grants and writes, wrapped to the
/// room beside it: the consequence next to the choice, before anything is
/// written (task #79).
fn context(r: &Row, ticked: bool, width: usize, unicode: bool) -> Vec<(Part, String)> {
    let tool = r.item.tool;
    let label = tool.label;
    let mcp = r.item.skill.is_none();
    let effect = match (&r.status, ticked, mcp) {
        (Status::Unreadable(_), ..) => {
            format!("{label}'s config cannot be read, so setup leaves it alone.")
        }
        (Status::NotInstalled, false, _) => "Not checked: Enter leaves it out.".to_string(),
        (Status::NotInstalled, true, true) => {
            format!("Enter registers the MCP server with {label}.")
        }
        (Status::NotInstalled, true, false) => format!("Enter adds this skill to {label}."),
        (Status::Installed | Status::Current, ..) => {
            "Already in place: Enter changes nothing.".to_string()
        }
        (Status::Differs, false, true) => {
            "Not checked: your own tasqx registration stays.".to_string()
        }
        (Status::Differs, false, false) => {
            "Not checked: your SKILL.md stays, an older copy or your edit.".to_string()
        }
        (Status::Differs, true, true) => {
            "Enter replaces your tasqx registration, which runs something else.".to_string()
        }
        (Status::Differs, true, false) => {
            "Enter overwrites your SKILL.md, an older copy or your edit. No backup.".to_string()
        }
    };
    let access = if mcp {
        // What is not checked, and not there yet, grants nothing: say `if`.
        let lead = match r.status {
            Status::Unreadable(_) => "If registered, write access to every project:",
            Status::Installed => "Write access to every project:",
            _ if ticked => "Write access to every project:",
            _ => "If checked, write access to every project:",
        };
        format!("{lead} {label} can add, change and delete tasks, notes and memory.")
    } else {
        format!(
            "Grants no access: a guide {label} reads on {}.",
            if r.item.base == "retro" {
                "a session's lessons"
            } else {
                "tracking work in tasqx"
            }
        )
    };
    // A cell stays free at the right edge.
    let room = width.saturating_sub(INDENT + 1).max(1);
    let part = match (&r.status, ticked) {
        (Status::Differs, true) | (Status::Unreadable(_), _) => Part::Loud,
        _ => Part::Effect,
    };
    let mut out = Vec::new();
    for (part, text) in [(part, effect), (Part::Access, access)] {
        for line in wrap_words(&text, room) {
            out.push((part, truncate(&line, room, unicode)));
        }
    }
    // A path is not wrapped: its end is what tells it from its siblings. What
    // goes with it follows on the same line where both fit.
    let (lead, tail) = match (&r.status, mcp) {
        (Status::Unreadable(_), _) => ("Fix", ", then run setup again.".to_string()),
        (_, true) => ("Goes to", format!(", through `{} mcp add`.", tool.bin)),
        (_, false) => ("Goes to", String::new()),
    };
    let one = format!("{lead} {}{tail}", r.target);
    if render::width(&one) <= room {
        out.push((Part::Target, one));
    } else {
        let left = room.saturating_sub(render::width(lead) + 1);
        let path = render::tail_fit(&r.target, left, unicode);
        out.push((Part::Target, format!("{lead} {path}")));
        if !tail.is_empty() {
            let tail = truncate(tail.trim_start_matches(", "), room, unicode);
            out.push((Part::Target, tail));
        }
    }
    out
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::setup::ITEMS;
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;

    fn app() -> App {
        App::new(
            vec![
                (&ITEMS[0], Status::NotInstalled, String::new()),
                (&ITEMS[1], Status::Differs, String::new()),
                (&ITEMS[2], Status::Current, String::new()),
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

    /// The seven items of a machine with all three clients.
    fn all(statuses: [Status; 7]) -> App {
        let row = |(i, st): (&'static Item, Status)| {
            let target = match i.skill {
                None => format!("~/{}.json", i.tool.id),
                Some(_) => format!("~/{}/skills/{}/SKILL.md", i.tool.dir, i.base),
            };
            (i, st, target)
        };
        App::new(ITEMS.iter().zip(statuses).map(row).collect(), "~".into())
    }

    fn mixed() -> App {
        use Status::*;
        all([
            NotInstalled,
            Differs,
            Current,
            Differs,
            NotInstalled,
            Installed,
            NotInstalled,
        ])
    }

    /// The screen with no colour, no emphasis and no Unicode: what is left
    /// when meaning may rest on words and markers alone.
    fn plain(a: &App, w: u16, h: u16) -> Vec<String> {
        let th = crate::theme::load("mono", None);
        let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
        term.draw(|f| render(a, &th, &Caps::PLAIN, f)).unwrap();
        let buf = term.backend().buffer().clone();
        (0..h)
            .map(|y| (0..w).map(|x| buf[(x, y)].symbol()).collect::<String>())
            .collect()
    }

    /// The text with its wrapping undone.
    fn prose(lines: &[String]) -> String {
        let words: Vec<&str> = lines.iter().flat_map(|l| l.split_whitespace()).collect();
        words.join(" ")
    }

    /// Task #79: the item under the cursor says what Enter does with it, which
    /// access it grants and where it goes, and says it anew when Space changes
    /// the answer.
    #[test]
    fn the_focused_item_says_its_effect_its_access_and_its_target() {
        let mut a = mixed();
        let says = |a: &App, wants: &[&str]| {
            let text = prose(&plain(a, 80, 24));
            for want in wants {
                assert!(text.contains(want), "no {want:?} in:\n{text}");
            }
        };
        says(
            &a,
            &[
                "Enter registers the MCP server with Claude Code.",
                "Write access to every project: Claude Code can add, change and delete tasks, \
                 notes and memory.",
                "Goes to ~/claude.json, through `claude mcp add`.",
            ],
        );
        a.on_key(press(KeyCode::Char(' ')));
        says(
            &a,
            &[
                "Not checked: Enter leaves it out.",
                "If checked, write access to every project",
            ],
        );
        a.on_key(press(KeyCode::Down));
        says(
            &a,
            &["your SKILL.md stays", "Grants no access", "tasqx-workflow"],
        );
        a.on_key(press(KeyCode::Char(' ')));
        says(&a, &["Enter overwrites your SKILL.md", "No backup."]);
        a.on_key(press(KeyCode::Down));
        says(&a, &["Already in place: Enter changes nothing."]);
        a.on_key(press(KeyCode::Down));
        says(
            &a,
            &["your own tasqx registration stays", "`codex mcp add`"],
        );
        a.on_key(press(KeyCode::Char(' ')));
        says(&a, &["Enter replaces your tasqx registration"]);
        a.on_key(press(KeyCode::Down));
        a.on_key(press(KeyCode::Down));
        says(&a, &[". Write access to every project: Gemini can"]);
    }

    /// Space changes the checks and the count, and nothing else.
    #[test]
    fn space_changes_only_the_check_and_the_count() {
        let mut a = mixed();
        let count = |a: &App| plain(a, 80, 24)[22].trim().to_string();
        assert_eq!(count(&a), "3 of 7 checked - 3 to install");
        a.on_key(press(KeyCode::Down));
        assert_eq!(a.on_key(press(KeyCode::Char(' '))), None);
        assert_eq!(count(&a), "4 of 7 checked - 1 to replace - 3 to install");
        a.on_key(press(KeyCode::Down));
        a.on_key(press(KeyCode::Char(' ')));
        assert_eq!(
            count(&a),
            "5 of 7 checked - 1 to replace - 3 to install - 1 already in place"
        );
        assert_eq!(a.cursor, 2);
        // The replacement is what a narrow window keeps.
        assert!(plain(&a, 40, 12)[10].contains("5 of 7 checked - 1 to replace"));
    }

    /// A config nobody could read is never an offer to install: it says so in
    /// words, starts unchecked, cannot be checked, and says what to do.
    #[test]
    fn an_unreadable_config_cannot_be_checked_and_says_what_to_do() {
        use Status::*;
        let mut a = all([
            Unreadable("why".into()),
            NotInstalled,
            Current,
            Installed,
            Current,
            Unreadable("why".into()),
            Current,
        ]);
        assert_eq!(names(&a), ["tasqx-workflow"]);
        for (w, h, rows) in [(56, 16, 1), (80, 24, 2)] {
            let text = prose(&plain(&a, w, h));
            assert_eq!(text.matches("! unreadable").count(), rows, "{text}");
            assert!(
                text.contains("Claude Code's config cannot be read, so setup leaves it alone."),
                "{text}"
            );
        }
        assert!(prose(&plain(&a, 80, 24)).contains("Fix ~/claude.json, then run setup again."));
        assert_eq!(a.on_key(press(KeyCode::Char(' '))), None);
        assert_eq!(names(&a), ["tasqx-workflow"]);
        assert!(plain(&a, 40, 12)[9].contains("Config unreadable: fix it first."));
    }

    /// What Enter would do is asked about again when it is no longer what the
    /// rows say; a change to a row that is not checked asks nothing.
    #[test]
    fn a_checked_row_that_changed_is_shown_and_asked_about_again() {
        use Status::*;
        let start = [
            NotInstalled,
            NotInstalled,
            Current,
            Installed,
            Current,
            Installed,
            Current,
        ];
        let now = |changed: usize, to: &Status| {
            let mut states = start.clone();
            states[changed] = to.clone();
            move |i: &Item| {
                let at = ITEMS.iter().position(|x| x.name == i.name).unwrap();
                states[at].clone()
            }
        };
        let mut a = all(start.clone());
        assert!(a.still_true(now(0, &NotInstalled)));
        assert!(a.still_true(now(3, &Differs)), "nobody checked that one");
        for to in [Differs, Unreadable("why".into()), Installed] {
            let mut a = all(start.clone());
            a.cursor = 6;
            assert!(!a.still_true(now(0, &to)));
            assert_eq!((a.cursor, names(&a)), (0, vec!["tasqx-workflow"]), "{to:?}");
            assert!(plain(&a, 40, 12)[9].contains("Changed on disk, nothing written."));
            assert!(plain(&a, 56, 16)[13].contains("Check, then Enter."));
        }
    }

    /// What the screen says about the last key never takes the count's place: at
    /// every size it still says how many are checked and which rows are out of
    /// sight, or Enter would install one nobody saw. The focused row keeps all
    /// it says as well.
    #[test]
    fn a_message_leaves_the_count_and_the_range_visible() {
        use Status::*;
        for to in [Differs, Unreadable("why".into()), Installed] {
            let mut a = all([const { NotInstalled }; 7]);
            let mcp = |i: &Item| (i.name == "mcp").then(|| to.clone());
            assert!(!a.still_true(|i| mcp(i).unwrap_or(NotInstalled)));
            for w in [40, 56, 80, 120] {
                for h in [12, 13, 14, 16, 18, 20, 22, 24, 30, 36] {
                    let lines = plain(&a, w, h);
                    let all = format!("{to:?} {w}x{h}\n{}", lines.join("\n"));
                    let h = h as usize;
                    assert!(lines[h - 3].contains("Changed on disk"), "{all}");
                    assert!(lines[h - 2].contains("6 of 7 checked"), "{all}");
                    let boxes = |l: &&String| l.contains("[x]") || l.contains("[ ]");
                    let shown = lines.iter().filter(boxes).count();
                    let range = [format!("1-{shown}/7"), format!("rows 1-{shown} of 7")];
                    let says = range.iter().any(|r| lines[h - 2].contains(r));
                    assert_eq!(says, shown < 7, "{all}");
                    let text = prose(&lines);
                    for (part, line) in context(&a.rows[0], false, w as usize, false) {
                        assert!(
                            part == Part::Target || text.contains(line.trim()),
                            "no {line:?}: {all}"
                        );
                    }
                }
            }
        }
    }

    /// Enter with nothing checked left the screen as if it had installed.
    #[test]
    fn enter_with_nothing_checked_stays_and_says_so() {
        let mut a = all([const { Status::Current }; 7]);
        assert_eq!(a.on_key(press(KeyCode::Enter)), None);
        assert!(prose(&plain(&a, 56, 16)).contains("Nothing is checked. Space checks an item."));
        a.on_key(press(KeyCode::Down));
        assert!(prose(&plain(&a, 56, 16)).contains("0 of 7 checked"));
    }

    /// At every size from the floor up, for every row and both answers: one
    /// cursor, the focused row with its box and its whole state, what Enter
    /// does and what it grants, the count and the way out.
    #[test]
    fn every_size_keeps_the_focused_row_its_state_and_its_consequence() {
        for w in [40, 48, 56, 60, 72, 80, 100, 120] {
            for h in [12, 13, 14, 16, 18, 20, 22, 24, 30, 36] {
                for cursor in 0..7 {
                    for ticked in [true, false] {
                        let mut a = mixed();
                        a.cursor = cursor;
                        a.rows[cursor].ticked = ticked;
                        let lines = plain(&a, w, h);
                        let all = format!("{w}x{h} row {cursor}\n{}", lines.join("\n"));
                        let at: Vec<&String> =
                            lines.iter().filter(|l| l.starts_with("> ")).collect();
                        assert_eq!(at.len(), 1, "{all}");
                        let r = &a.rows[cursor];
                        assert!(at[0].contains(r.item.base), "{all}");
                        assert!(at[0].contains(if ticked { "[x]" } else { "[ ]" }), "{all}");
                        assert!(at[0].trim_end().ends_with(&state(&r.status)), "{all}");
                        let text = prose(&lines);
                        for (part, line) in context(r, ticked, w as usize, false) {
                            assert!(
                                part == Part::Target || text.contains(line.trim()),
                                "no {line:?}: {all}"
                            );
                        }
                        let count = &lines[h as usize - 2];
                        assert!(count.contains("of 7 checked"), "{all}");
                        // Every choice is on screen, or the count says which.
                        let boxes = |l: &&String| l.contains("[x]") || l.contains("[ ]");
                        let hidden = lines.iter().filter(boxes).count() < 7;
                        let range = count.contains("/7") || count.contains("rows ");
                        assert_eq!(hidden, range, "{all}");
                        let lost = |r: &Row| r.ticked && r.status == Status::Differs;
                        let says = count.contains("to replace");
                        assert_eq!(says, a.rows.iter().any(lost), "{all}");
                        assert!(lines[h as usize - 1].contains("q quit"), "{all}");
                    }
                }
            }
        }
    }

    /// The groups stay where they are as the cursor moves above them, and a
    /// short window says which rows it shows.
    #[test]
    fn a_short_window_scrolls_and_says_which_rows_it_shows() {
        let mut a = mixed();
        assert!(!prose(&plain(&a, 80, 24)).contains("rows "));
        let short = plain(&a, 80, 12);
        assert!(short[10].contains("rows 1-"), "{}", short.join("\n"));
        for _ in 0..6 {
            assert!(plain(&a, 80, 24)[2].contains("Claude Code"));
            a.on_key(press(KeyCode::Down));
        }
        assert!(plain(&a, 80, 12)[10].contains("-7 of 7"));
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
            text.contains("tasqx keys") && text.contains("install every checked"),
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
