//! The notes browser (D241, task #929): `tasqx notes` on a terminal, and `N`
//! from the dashboard.
//!
//! One line per note, newest first, with the memory browser's keys (D121):
//! `/` filters as you type, Enter opens a note whole. The note under the
//! cursor shows one line more of itself and a line of facts, and Enter reads
//! it where it stands, its text verbatim (D322). On top of those, the writes a
//! note takes: `a` archives or brings one back, `t` and `m` promote it, `x`
//! removes it after a y/n, `l` keeps the notes holding a link.
//!
//! A removal cannot be undone, so its question holds the note it was asked
//! about by id, rev and text ([`Asked`]), never by row: whatever the list does
//! underneath, y removes that note as it was shown, or nothing. Its rows are
//! reserved before any neighbour's, and it takes an answer only once the
//! caller has seen it whole on a drawn frame ([`App::question_seen`]).
//!
//! Same shape as the memory browser: a pure [`App`] that folds keys into
//! state, and a [`render`] that decides nothing. A write is the one thing the
//! screen cannot do for itself, so [`App::on_key`] hands it back as an [`Op`]
//! carrying the `_rev` the screen read; the caller makes the call, reads the
//! list again into [`App::reload`] and says what happened through
//! [`App::said`].

mod draw;
mod keys;
mod removal;

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use serde_json::Value;
use std::rc::Rc;

use crate::render;
use crate::tui;
use crate::tui::browser::{fit_units, window, wrap_body, Cols, Unit};
use crate::tui::list::{ListState, Mode};
use crate::tui::task_row::{self, cells};
pub use draw::render;
use removal::Asked;

/// Which notes the list holds, as `--archived` and `--all` ask.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Show {
    #[default]
    Open,
    Archived,
    All,
}

/// What the screen opens on: `tasqx notes`' own flags.
#[derive(Clone, Debug, Default)]
pub struct Filter {
    pub show: Show,
    pub links: bool,
    /// `--search`, which becomes the query `/` edits, so Esc clears it.
    pub query: String,
    /// `--project`: the caller reads only that project's notes, and the
    /// header names it.
    pub project: Option<String>,
}

/// One note as the screen shows it, sanitised at construction (D19): a body
/// is text somebody pasted, and none of its bytes reach the terminal as
/// anything but text.
pub struct Note {
    pub id: String,
    pub short_id: i64,
    pub rev: i64,
    body: String,
    /// The body as it is stored, when sanitising it changed it.
    stored: Option<String>,
    first: String,
    /// The start of the next line that says anything, for the preview.
    second: String,
    lines: usize,
    lower: String,
    project: String,
    added: String,
    archived: bool,
    links: bool,
    /// Where a promotion sent it, spelled (`task #64`, `a memory doc`).
    promoted: Option<String>,
}

impl Note {
    fn handle(&self) -> String {
        format!("#{}", self.short_id)
    }

    /// The word the right edge says instead of the age: a note that is no
    /// longer open, said in a word because a quieter colour says nothing in
    /// monochrome.
    fn state(&self) -> Option<&'static str> {
        match (&self.promoted, self.archived) {
            (Some(_), _) => Some("promoted"),
            (None, true) => Some("archived"),
            (None, false) => None,
        }
    }

    fn edge(&self) -> &str {
        self.state().unwrap_or(&self.added)
    }

    /// The first two lines of the note's text, each at most `w` cells: its
    /// first line, wrapped, and when that takes one line the next one that
    /// says anything.
    fn preview(&self, w: usize, unicode: bool) -> Vec<String> {
        let mut out = task_row::title_lines(&self.first, w, 2, unicode);
        if out.len() < 2 && !self.second.is_empty() {
            out.extend(task_row::title_lines(&self.second, w, 1, unicode));
        }
        out
    }

    /// The facts under the preview, whole ones that fit `room` cells: where
    /// it was filed, that it holds a link, how much there is to read. A note
    /// whose edge says its state says when it was added here. In the reader
    /// the edge says the age, and the state comes first here.
    fn facts(&self, reading: bool, room: usize, unicode: bool) -> Vec<Unit> {
        let mut units = vec![self.project_fact()];
        let to = self.promoted.as_ref().map(|to| format!("promoted to {to}"));
        if reading {
            let state = to.unwrap_or_else(|| self.state().unwrap_or("open").to_string());
            units.insert(0, (state, "muted"));
        } else {
            units.extend(to.map(|to| (to, "muted")));
            if self.state().is_some() {
                units.push((format!("added {}", self.added), "muted"));
            }
        }
        if self.links {
            units.push(("holds a link".to_string(), "muted"));
        }
        if self.lines > 1 && !reading {
            units.push((format!("{} lines", self.lines), "muted"));
        }
        fit_units(units, room, unicode)
    }

    /// What the store held under this note when it was read.
    fn stored(&self) -> &str {
        self.stored.as_ref().unwrap_or(&self.body)
    }

    fn project_fact(&self) -> Unit {
        if self.project.is_empty() {
            ("no project".to_string(), "muted")
        } else {
            (self.project.clone(), "project")
        }
    }

    /// From one `note.list` row. `added` arrives spelled (`2d ago`): the
    /// screen has no clock of its own.
    pub fn new(v: &Value, added: String) -> Self {
        let stored = v["body"].as_str().unwrap_or("");
        let body = render::san_multiline(stored);
        let promoted = v["promoted_to"].as_str().map(|to| {
            match (
                to.starts_with("task:"),
                v["promoted_task_short_id"].as_i64(),
            ) {
                (true, Some(n)) => format!("task #{n}"),
                (true, None) => "a task".to_string(),
                (false, _) => "a memory doc".to_string(),
            }
        });
        // The preview cuts a line to the screen, so the start of one will do.
        let mut said = body.lines().filter(|l| !l.trim().is_empty());
        let second = said.nth(1).map_or_else(String::new, |l| {
            render::san(&l.trim_start().chars().take(1000).collect::<String>())
        });
        let lines = body.trim_end().lines().count();
        Note {
            second,
            lines,
            id: render::san(v["id"].as_str().unwrap_or("")),
            short_id: v["short_id"].as_i64().unwrap_or(0),
            rev: v["_rev"].as_i64().unwrap_or(0),
            first: render::san(render::note_first_line(&body)),
            lower: body.to_lowercase(),
            stored: (stored != body).then(|| stored.to_string()),
            body,
            project: render::san(v["project"].as_str().unwrap_or("")),
            added,
            archived: v["status"] == "archived",
            links: v["has_links"].as_bool().unwrap_or(false),
            promoted,
        }
    }
}

/// A write the screen asks for, with the rev it read, so a note changed in
/// between is the API's conflict rather than a lost write.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Op {
    /// `note.update {status}`: `archived`, or `open` to bring it back.
    Status {
        id: String,
        short_id: i64,
        rev: i64,
        to: &'static str,
    },
    /// `note.promote {to}`: `task` or `memory`.
    Promote {
        id: String,
        short_id: i64,
        rev: i64,
        to: &'static str,
    },
    /// `note.remove`, after the reader said y to a note that said `body`.
    Remove {
        id: String,
        short_id: i64,
        rev: i64,
        body: String,
    },
}

/// What the caller does after a key.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Outcome {
    Stay,
    Quit,
    Do(Op),
}

/// The state of the screen.
pub struct App {
    notes: Vec<Note>,
    filter: Filter,
    /// Cursor, query, mode and scroll; `matches` is newest first.
    ls: ListState,
    /// `x` was pressed on this note and the screen waits for y or n.
    confirm: Option<Asked>,
    /// A frame showed the whole question, and nothing typed before it is
    /// waiting: from here on a `y` is an answer.
    seen: bool,
    /// The note a declined removal left alone, said in the question's place
    /// until the next key.
    kept: Option<Asked>,
    /// The line above the key bar: what the last write did, or why not.
    echo: Option<(String, bool)>,
    /// The open note's text laid out, by (id, width, whether its first line is
    /// in its row): a frame asks for it several times, and a scroll again.
    wrapped: tui::memo::Memo<(String, usize, bool), Vec<String>>,
    unicode: bool,
    /// The help screen `?` opens (D302).
    help: tui::help::State,
}

impl App {
    pub fn new(notes: Vec<Note>, filter: Filter, unicode: bool) -> Self {
        let mut ls = ListState::new(0);
        ls.query = filter.query.clone();
        let mut app = App {
            notes,
            filter,
            ls,
            confirm: None,
            seen: false,
            kept: None,
            echo: None,
            wrapped: Default::default(),
            unicode,
            help: tui::help::State::default(),
        };
        app.refilter();
        app
    }

    pub fn observe(&mut self, width: u16, height: u16) {
        self.seen &= self.ls.size == (width, height);
        self.ls.size = (width, height);
        self.ls.scroll = self.ls.scroll.min(self.max_scroll());
    }

    pub fn selected(&self) -> Option<&Note> {
        self.ls.selected().map(|i| &self.notes[i])
    }

    /// The list read again after a write. The cursor stays on its note, or
    /// on the row that took its place when the write moved it out of view.
    pub fn reload(&mut self, notes: Vec<Note>) {
        let held = self.selected().map(|n| n.id.clone());
        let at = self.ls.cursor;
        let old = |i: usize| self.notes.get(i).map(|n| &n.id);
        self.ls.rows_replaced(notes.len(), |i| {
            notes.iter().position(|n| Some(&n.id) == old(i))
        });
        self.notes = notes;
        self.wrapped.clear();
        self.refilter();
        match held.and_then(|id| self.ls.matches.iter().position(|&i| self.notes[i].id == id)) {
            Some(pos) => self.ls.cursor = pos,
            None => {
                self.ls.cursor = at.min(self.ls.matches.len().saturating_sub(1));
                // The note it was reading is gone from the list, so the
                // detail view has nothing to show.
                if self.ls.mode == Mode::Detail {
                    self.ls.mode = Mode::List;
                }
            }
        }
        self.kept = None;
        self.seen = false;
        // A question outlives a reload only while the note it is about is
        // still under the cursor and still reads as it did.
        if let Some(asked) = self.confirm.take() {
            if self.selected().is_some_and(|n| asked.is(n)) {
                self.confirm = Some(asked);
            } else {
                self.refuse_removal(&asked);
            }
        }
    }

    /// What a write did (`Ok`), or the refusal (`Err`), for the echo line.
    pub fn said(&mut self, outcome: Result<String, String>) {
        self.echo = Some(match outcome {
            Ok(s) => (s, false),
            Err(s) => (render::san(&s), true),
        });
    }

    fn shown(&self, n: &Note) -> bool {
        let status = match self.filter.show {
            Show::Open => !n.archived,
            Show::Archived => n.archived,
            Show::All => true,
        };
        status && (!self.filter.links || n.links)
    }

    /// How many notes there are with no query.
    fn total(&self) -> usize {
        self.notes.iter().filter(|n| self.shown(n)).count()
    }

    /// The notes the filter and the query keep, newest first, the cursor on
    /// the note it was on. Every word of the query must occur in the body,
    /// ignoring case: `--search`'s plain match, not a ranking (D241).
    fn refilter(&mut self) {
        let anchor = self.ls.selected();
        let q = self.ls.query.to_lowercase();
        let terms: Vec<&str> = q.split_whitespace().collect();
        self.ls.matches = (0..self.notes.len())
            .filter(|&i| {
                let n = &self.notes[i];
                self.shown(n) && terms.iter().all(|t| n.lower.contains(t))
            })
            .collect();
        self.ls.cursor = anchor
            .and_then(|a| self.ls.matches.iter().position(|&i| i == a))
            .unwrap_or(0);
    }

    /// Fold one key into the state. Only presses count (the Windows release
    /// guard every screen carries).
    pub fn on_key(&mut self, key: KeyEvent) -> Outcome {
        if key.kind != KeyEventKind::Press {
            return Outcome::Stay;
        }
        // Typing, AltGr's Ctrl+Alt is how a character arrives (task #168).
        let ctrl = if self.ls.mode == Mode::Search {
            tui::ctrl_chord(&key)
        } else {
            key.modifiers.contains(KeyModifiers::CONTROL)
        };
        if ctrl && key.code == KeyCode::Char('c') {
            return Outcome::Quit;
        }
        // Shift is how a capital is typed; any other modifier makes a
        // chord, and a chord never writes (GNU screen's prefix is ctrl-a,
        // and tmux sends esc+key as alt).
        let plain = (key.modifiers - KeyModifiers::SHIFT).is_empty();
        self.echo = None;
        self.kept = None;
        if let Some(asked) = self.confirm.take() {
            // Not `plain`: a y typed with shift held is not the y the
            // question asked for either.
            let seen = std::mem::take(&mut self.seen);
            if !seen || key.code != KeyCode::Char('y') || !key.modifiers.is_empty() {
                self.kept = Some(asked);
            } else if self.selected().is_some_and(|n| asked.is(n)) {
                return Outcome::Do(Op::Remove {
                    id: asked.id,
                    short_id: asked.short_id,
                    rev: asked.rev,
                    body: asked.body,
                });
            } else {
                self.refuse_removal(&asked);
            }
            return Outcome::Stay;
        }
        // Open, the help takes every other key and acts on nothing behind it.
        if self.help.on_key(&key) {
            return Outcome::Stay;
        }
        if plain && key.code == KeyCode::Char('?') && self.ls.mode != Mode::Search {
            self.help.open();
            return Outcome::Stay;
        }
        if matches!(self.ls.mode, Mode::List | Mode::Detail) {
            if let Some(out) = self.note_key(key.code, plain) {
                return out;
            }
        }
        let len = self.notes.len();
        let notes = &self.notes;
        let score = |i: usize, terms: &[&str]| {
            terms
                .iter()
                .all(|t| notes[i].lower.contains(t))
                .then_some(0)
        };
        match self.ls.mode {
            Mode::List => {
                let page = self.page();
                if !self.ls.list_key(key, ctrl, page, len, score) {
                    return match key.code {
                        KeyCode::Esc | KeyCode::Char('q') => Outcome::Quit,
                        _ => Outcome::Stay,
                    };
                }
            }
            Mode::Search => self.ls.search_key(key, ctrl, len, score),
            Mode::Detail => {
                let (page, max) = (self.reader().body, self.max_scroll());
                self.ls.detail_key(key, page, max);
            }
        }
        // ListState ranks every note; the status and link filter is this
        // screen's, so it is applied again over whatever it kept.
        self.refilter();
        Outcome::Stay
    }

    /// The writes, and `l`. `None` leaves the key to the list.
    fn note_key(&mut self, code: KeyCode, plain: bool) -> Option<Outcome> {
        // A chord on a note key is swallowed, the list.rs rule: neither a
        // write nor anything else.
        if !plain && matches!(code, KeyCode::Char('a' | 't' | 'm' | 'x' | 'l')) {
            return Some(Outcome::Stay);
        }
        if code == KeyCode::Char('l') && self.ls.mode == Mode::List {
            self.filter.links = !self.filter.links;
            self.refilter();
            return Some(Outcome::Stay);
        }
        let to = match code {
            KeyCode::Char('t') => "task",
            KeyCode::Char('m') => "memory",
            KeyCode::Char('a' | 'x') => "",
            _ => return None,
        };
        let i = self.ls.selected()?;
        let n = &self.notes[i];
        let (id, short_id, rev) = (n.id.clone(), n.short_id, n.rev);
        Some(match code {
            KeyCode::Char('x') => {
                self.confirm = Some(Asked::of(n));
                self.seen = false;
                Outcome::Stay
            }
            // The key bar offers neither `a` nor a promote on a promoted
            // note, since the engine refuses both; pressed anyway, the screen
            // answers rather than asking the API.
            _ if n.promoted.is_some() => {
                let to = n.promoted.clone().unwrap_or_default();
                self.echo = Some((
                    format!(
                        "Note #{short_id} was already promoted to {to}, and stays archived as its record"
                    ),
                    true,
                ));
                Outcome::Stay
            }
            KeyCode::Char('a') => Outcome::Do(Op::Status {
                id,
                short_id,
                rev,
                to: if n.archived { "open" } else { "archived" },
            }),
            _ => Outcome::Do(Op::Promote {
                id,
                short_id,
                rev,
                to,
            }),
        })
    }

    /// The frame less the header, the blank under it, the list's label, the
    /// echo line and the key bar.
    fn list_rows(&self) -> usize {
        (self.ls.size.1 as usize).saturating_sub(5).max(1)
    }

    /// The columns of this list, as wide as the widest note in the whole of
    /// it, so nothing moves sideways while the reader scrolls or searches.
    fn cols(&self) -> Cols {
        let (mut id_w, mut edge_w) = (0, 0);
        for n in self.notes.iter().filter(|n| self.shown(n)) {
            id_w = id_w.max(cells(&n.handle()));
            // The reader's edge says the age, whatever the row's says.
            edge_w = edge_w.max(cells(n.edge())).max(cells(&n.added));
        }
        Cols {
            width: self.ls.size.0 as usize,
            id_w,
            edge_w,
        }
    }

    /// The lines the selected note's preview takes over its first: one more
    /// of text at most, and the facts.
    fn preview_rows(&self) -> usize {
        self.selected()
            .map_or(0, |n| n.preview(self.cols().text_w(), self.unicode).len())
    }

    /// The first note shown, when the selected one takes `extra` lines more.
    fn first_with(&self, extra: usize) -> usize {
        window(
            self.ls.cursor,
            self.ls.matches.len(),
            self.list_rows(),
            extra,
        )
    }

    fn first(&self) -> usize {
        self.first_with(self.preview_rows() + self.answer_rows())
    }

    /// How far a page key moves: the notes shown beside the tallest
    /// selection, so no note is skipped between one page and the next.
    fn page(&self) -> usize {
        self.list_rows().saturating_sub(2).max(1)
    }

    /// Where the reader opens the note: on the row it has in the list, its
    /// first line and its facts over the rest of its text, moved up only as
    /// far as that text needs. A text longer than the list leaves
    /// one neighbour above it where there is room for one.
    fn reader(&self) -> Reader {
        let rows = self.list_rows();
        let row = self.ls.cursor - self.first_with(self.preview_rows());
        let body = self.body_lines().len();
        // A blank line between the text and the question under it. Both are
        // taken off first: the text can scroll and the neighbours can wait.
        let answer = match self.answer_rows() {
            0 => 0,
            n => n + 1,
        };
        let room = rows.saturating_sub(2 + answer).max(1);
        let above = row.min(
            room.saturating_sub(body)
                .max(usize::from(rows >= ROOM_FOR_A_NEIGHBOUR)),
        );
        Reader {
            above,
            body: body.min(room - above),
        }
    }

    fn detail_width(&self) -> usize {
        self.cols().under_w().max(8)
    }

    /// The open note's text under its first line. The row shows that line
    /// already, unless it is too long for it or not quite the same: then the
    /// text starts with it.
    fn body_lines(&self) -> Rc<Vec<String>> {
        let Some(n) = self.selected() else {
            return Rc::default();
        };
        let width = self.detail_width();
        let whole = cells(&n.first) <= self.cols().text_w();
        self.wrapped.get((n.id.clone(), width, whole), || {
            let rest = n.body.strip_prefix(&n.first).filter(|_| whole);
            let rest = rest.and_then(|r| match r.strip_prefix('\n') {
                None => r.is_empty().then_some(r),
                some => some,
            });
            wrap_body(rest.unwrap_or(&n.body), width)
        })
    }

    fn max_scroll(&self) -> usize {
        if self.ls.mode != Mode::Detail {
            return 0;
        }
        self.body_lines().len().saturating_sub(self.reader().body)
    }
}

/// The list height from which a note too long for it keeps one neighbour
/// above it.
const ROOM_FOR_A_NEIGHBOUR: usize = 14;

/// Where the open note stands in the list: the neighbours above its ID line
/// and the lines of text under it.
struct Reader {
    above: usize,
    body: usize,
}

#[cfg(test)]
mod tests;
