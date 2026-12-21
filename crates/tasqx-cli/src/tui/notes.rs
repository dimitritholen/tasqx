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

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style as RtStyle};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;
use serde_json::Value;
use std::rc::Rc;
use unicode_segmentation::UnicodeSegmentation;

use crate::render;
use crate::theme::{Caps, Theme};
use crate::tui::list::{ListState, Mode};
use crate::tui::task_row::{self, cells};
use crate::tui::{self, first_visible, line_at, rt_style, Hint, Key};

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

/// The note an open question is about, as it was shown when `x` was pressed.
#[derive(Clone, PartialEq, Eq, Debug)]
struct Asked {
    id: String,
    short_id: i64,
    rev: i64,
    /// An import can put other words under the same rev, so the rev alone
    /// does not say the note is still the one shown.
    body: String,
}

impl Asked {
    fn of(n: &Note) -> Self {
        Asked {
            id: n.id.clone(),
            short_id: n.short_id,
            rev: n.rev,
            body: n.stored().to_string(),
        }
    }

    fn is(&self, n: &Note) -> bool {
        self.id == n.id && self.rev == n.rev && self.body == n.stored()
    }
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

    /// The lines of a question no frame has shown yet, for the caller to look
    /// for on the frame it drew.
    pub(crate) fn unseen_question(&self) -> Option<Vec<String>> {
        (self.confirm.is_some() && !self.seen).then(|| self.answer().1)
    }

    /// The question was drawn whole and what was typed before that is gone.
    pub(crate) fn question_seen(&mut self) {
        self.seen = self.confirm.is_some();
    }

    pub fn selected(&self) -> Option<&Note> {
        self.ls.selected().map(|i| &self.notes[i])
    }

    /// The list read again after a write. The cursor stays on its note, or
    /// on the row that took its place when the write moved it out of view.
    pub fn reload(&mut self, notes: Vec<Note>) {
        let held = self.selected().map(|n| n.id.clone());
        let at = self.ls.cursor;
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

    fn refuse_removal(&mut self, asked: &Asked) {
        let id = asked.short_id;
        self.echo = Some((
            format!("Note #{id} changed or left the list; nothing was removed"),
            true,
        ));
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
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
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

    /// What stands under the note while a removal is asked or declined, and
    /// the column it starts in: the text's own where it fits there, else
    /// nearer the edge, wrapped when a long number still leaves it too wide.
    /// It is never cut, whatever the columns above it are.
    fn answer(&self) -> (usize, Vec<String>) {
        let said = match (&self.confirm, &self.kept) {
            (Some(a), _) => vec![
                format!("Remove note #{} for good?", a.short_id),
                "This cannot be undone.".to_string(),
            ],
            (None, Some(k)) => vec![format!("Kept note #{}.", k.short_id)],
            (None, None) => Vec::new(),
        };
        let room = |indent: usize| (self.ls.size.0 as usize).saturating_sub(indent + 1);
        let indent = self.cols().indent();
        if said.iter().all(|s| cells(s) <= room(indent)) {
            return (indent, said);
        }
        let wrap = |s: &String| task_row::title_lines(s, room(3), 3, self.unicode);
        (3, said.iter().flat_map(wrap).collect())
    }

    fn answer_rows(&self) -> usize {
        self.answer().1.len()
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

    /// The key table for what is on screen, less `a` and the promote keys on
    /// a promoted note, and less every key with nothing to act on: the bar
    /// never offers a key that would do nothing.
    fn keys(&self) -> Vec<&'static Key> {
        let table = match (self.confirm.is_some(), self.ls.mode) {
            (true, _) => CONFIRM_KEYS,
            (_, Mode::List) => LIST_KEYS,
            (_, Mode::Search) => tui::memory::SEARCH_KEYS,
            (_, Mode::Detail) => DETAIL_KEYS,
        };
        let promoted = self.selected().is_some_and(|n| n.promoted.is_some());
        let some = self.selected().is_some();
        let moves = match self.ls.mode {
            Mode::Detail => self.max_scroll() > 0,
            _ => self.ls.matches.len() > 1,
        };
        table
            .iter()
            .filter(|k| match k.keys {
                "j / k / down / up"
                | "space / b / pgdn / pgup"
                | "g / G / home / end"
                | "up / down" => moves,
                "a" | "t" | "m" => some && !promoted,
                "x" => some,
                "enter" => some,
                "esc" => !self.ls.query.is_empty(),
                _ => true,
            })
            .collect()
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

// ============================================================================
// The key tables
// ============================================================================

/// The list's keys. The footer is drawn from this, lowest rank first.
pub const LIST_KEYS: &[Key] = &[
    Key {
        keys: "j / k / down / up",
        help: "move down / up",
        footer: Some(Hint {
            keys: "j/k",
            word: "move",
            rank: 5,
        }),
    },
    Key {
        keys: "ctrl-n / ctrl-p",
        help: "move down / up",
        footer: None,
    },
    Key {
        keys: "/",
        help: "search the notes' text",
        footer: Some(Hint {
            keys: "/",
            word: "search",
            rank: 2,
        }),
    },
    Key {
        keys: "enter",
        help: "read the note under the cursor whole",
        footer: Some(Hint {
            keys: "enter",
            word: "open",
            rank: 1,
        }),
    },
    Key {
        keys: "a",
        help: "archive the note, or bring an archived one back",
        footer: Some(Hint {
            keys: "a",
            word: "archive",
            rank: 3,
        }),
    },
    Key {
        keys: "t",
        help: "promote the note to a task, and archive it",
        footer: Some(Hint {
            keys: "t",
            word: "task",
            rank: 4,
        }),
    },
    Key {
        keys: "m",
        help: "promote the note to a memory doc, and archive it",
        footer: Some(Hint {
            keys: "m",
            word: "memory",
            rank: 6,
        }),
    },
    Key {
        keys: "x",
        help: "remove the note for good, after a y/n",
        footer: Some(Hint {
            keys: "x",
            word: "remove",
            rank: 7,
        }),
    },
    Key {
        keys: "l",
        help: "only the notes holding a link, or all of them again",
        footer: Some(Hint {
            keys: "l",
            word: "links",
            rank: 8,
        }),
    },
    Key {
        keys: "g / G / home / end",
        help: "first / last note",
        footer: Some(Hint {
            keys: "g/G",
            word: "ends",
            rank: 10,
        }),
    },
    Key {
        keys: "pgdn / pgup",
        help: "a page down / up",
        footer: None,
    },
    Key {
        keys: "ctrl-d / ctrl-u",
        help: "half a page down / up",
        footer: None,
    },
    Key {
        keys: "esc",
        help: "clear the search; with none, leave",
        footer: Some(Hint {
            keys: "esc",
            word: "clear",
            rank: 9,
        }),
    },
    tui::help::HELP_KEY,
    Key {
        keys: "q / ctrl-c",
        help: "leave",
        footer: Some(Hint {
            keys: "q",
            word: "quit",
            rank: 0,
        }),
    },
];

/// The detail view's keys: scrolling, the writes, and the way back.
pub const DETAIL_KEYS: &[Key] = &[
    Key {
        keys: "j / k / down / up",
        help: "scroll down / up",
        footer: Some(Hint {
            keys: "j/k",
            word: "scroll",
            rank: 5,
        }),
    },
    Key {
        keys: "space / b / pgdn / pgup",
        help: "a page down / up",
        footer: Some(Hint {
            keys: "space",
            word: "page",
            rank: 8,
        }),
    },
    Key {
        keys: "g / G / home / end",
        help: "top / bottom",
        footer: Some(Hint {
            keys: "g/G",
            word: "ends",
            rank: 9,
        }),
    },
    Key {
        keys: "a",
        help: "archive the note, or bring an archived one back",
        footer: Some(Hint {
            keys: "a",
            word: "archive",
            rank: 1,
        }),
    },
    Key {
        keys: "t",
        help: "promote the note to a task, and archive it",
        footer: Some(Hint {
            keys: "t",
            word: "task",
            rank: 2,
        }),
    },
    Key {
        keys: "m",
        help: "promote the note to a memory doc, and archive it",
        footer: Some(Hint {
            keys: "m",
            word: "memory",
            rank: 3,
        }),
    },
    Key {
        keys: "x",
        help: "remove the note for good, after a y/n",
        footer: Some(Hint {
            keys: "x",
            word: "remove",
            rank: 4,
        }),
    },
    tui::help::HELP_KEY,
    Key {
        keys: "esc / q / backspace / left",
        help: "back to the list",
        footer: Some(Hint {
            keys: "esc",
            word: "back",
            rank: 0,
        }),
    },
    Key {
        keys: "ctrl-c",
        help: "leave",
        footer: None,
    },
];

/// What `?` shows in the notes browser (D302).
pub(crate) const HELP: tui::help::Help = tui::help::Help {
    screen: "notes",
    sections: &[
        tui::help::Section {
            title: "In the list",
            keys: LIST_KEYS,
            only: &[],
        },
        tui::help::Section {
            title: "In the search",
            keys: tui::memory::SEARCH_KEYS,
            only: &[],
        },
        tui::help::Section {
            title: "On a note",
            keys: DETAIL_KEYS,
            only: &[],
        },
        tui::help::Section {
            title: "Removing a note",
            keys: CONFIRM_KEYS,
            only: &[],
        },
    ],
    notes: &[
        (
            "enter",
            "reads the note under the cursor; it never changes it.",
        ),
        (
            "writes",
            "a, t, m and x act on the note under the cursor, from the list or \
             from the note. x asks first, and only y removes.",
        ),
    ],
};

/// While `x` waits for an answer.
pub const CONFIRM_KEYS: &[Key] = &[
    Key {
        keys: "y",
        help: "remove the note for good",
        footer: Some(Hint {
            keys: "y",
            word: "remove permanently",
            rank: 0,
        }),
    },
    Key {
        keys: "n / esc",
        help: "keep it, as any other key does",
        footer: Some(Hint {
            keys: "n/esc",
            word: "keep",
            rank: 1,
        }),
    },
];

// ============================================================================
// The row the notes and memory lists draw
// ============================================================================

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

// ============================================================================
// Rendering
// ============================================================================

/// Draw the screen. Decides nothing: `App` made every choice.
pub fn render(app: &App, theme: &Theme, caps: &Caps, frame: &mut Frame) {
    let sty = |role: &str| rt_style(theme.role(role), caps);
    let area = frame.area();
    let surface = tui::Surface::of(theme, caps);
    surface.paint_canvas(frame);
    if tui::too_small(
        frame,
        tui::FLOOR,
        rt_style(theme.role("warn"), caps),
        caps.unicode,
    ) {
        return;
    }
    if area.height < 2 || area.width == 0 {
        return;
    }
    if app.help.is_open() {
        tui::help::draw(frame, &HELP, &app.help, &sty, &surface, caps.unicode);
        return;
    }
    let ink = RowInk {
        theme,
        caps,
        surface: &surface,
    };
    draw_head(app, &sty, frame, area);
    let shown = draw_list(app, &ink, frame, area);

    // Over the key bar: what a write did, or why not, else which notes these
    // are when the list goes on.
    let line = match &app.echo {
        Some((text, true)) => Some((text.clone(), sty("danger"))),
        Some((text, false)) => Some((
            text.clone(),
            RtStyle::default().add_modifier(Modifier::BOLD),
        )),
        None => shown.map(|s| (s, sty("table.label"))),
    };
    if let Some((text, style)) = line {
        let room = (area.width as usize).saturating_sub(2);
        let text = render::truncate(&text, room, app.unicode);
        let spans = vec![Span::raw(" "), Span::styled(text, style)];
        line_at(frame, area, area.bottom() - 2, area.x, spans);
    }

    let foot = Rect {
        y: area.bottom() - 1,
        height: 1,
        ..area
    };
    let position = (app.ls.mode == Mode::Detail && app.confirm.is_none())
        .then(|| (app.ls.scroll, app.reader().body, app.body_lines().len()));
    // `a` is named for what it will do to the note under the cursor.
    let unarchive = app.selected().is_some_and(|n| n.archived);
    let keys: Vec<Key> = app
        .keys()
        .into_iter()
        .map(|k| Key {
            keys: k.keys,
            help: k.help,
            footer: k.footer.as_ref().map(|h| Hint {
                word: if k.keys == "a" && unarchive {
                    "unarchive"
                } else {
                    h.word
                },
                ..*h
            }),
        })
        .collect();
    surface.paint_strip(frame, foot);
    let spans = tui::key_bar(
        &keys,
        area.width,
        position,
        surface.key,
        surface.keys,
        app.unicode,
    );
    frame.render_widget(Paragraph::new(Line::from(spans)), foot);
}

/// What the list holds, in words: the question asked (rule 8), and only the
/// parts of it that narrow anything.
fn question(app: &App) -> String {
    let mid = if app.unicode { " · " } else { " - " };
    let n = app.ls.matches.len();
    let what = match app.filter.show {
        Show::Open => "open ",
        Show::Archived => "archived ",
        Show::All => "",
    };
    let mut parts = vec![format!(
        "{n} {what}{}",
        if n == 1 { "note" } else { "notes" }
    )];
    if app.filter.links {
        parts.push("with a link".to_string());
    }
    if let Some(p) = &app.filter.project {
        parts.push(format!("project {}", render::san(p)));
    }
    parts.join(mid)
}

fn draw_head(app: &App, sty: &dyn Fn(&str) -> RtStyle, frame: &mut Frame, area: Rect) {
    let mut head = vec![
        Span::raw(" "),
        Span::styled("notes".to_string(), sty("header")),
        Span::raw("   "),
    ];
    if app.ls.mode == Mode::Search || !app.ls.query.is_empty() {
        let total = app.notes.iter().filter(|n| app.shown(n)).count();
        let project = app.filter.project.as_ref();
        let project = project.map_or_else(String::new, |p| format!("project {}", render::san(p)));
        head.extend(tui::search_spans(
            &tui::SearchLine {
                filter: &project,
                query: &app.ls.query,
                searching: app.ls.mode == Mode::Search,
                kept: app.ls.matches.len(),
                total,
            },
            (area.width as usize).saturating_sub(1 + 5 + 3),
            sty("accent"),
            sty("muted"),
            app.unicode,
        ));
    } else {
        head.push(Span::styled(question(app), sty("table.label")));
    }
    line_at(frame, area, area.y, area.x, head);
}

/// The notes, the one under the cursor opened by a preview or, in the
/// reader, by its whole text. Returns which notes are shown, when the list
/// goes on past them.
fn draw_list(app: &App, ink: &RowInk, frame: &mut Frame, area: Rect) -> Option<String> {
    let unicode = app.unicode;
    let top = area.y + 2;
    if app.ls.matches.is_empty() {
        let msg = if app.ls.mode == Mode::Search && !app.ls.query.is_empty() {
            format!(
                "Nothing matches {:?}. Backspace or ctrl-u edits the search.",
                app.ls.query
            )
        } else if !app.ls.query.is_empty() {
            format!("Nothing matches {:?}. Esc clears the search.", app.ls.query)
        } else if app.filter.links {
            "No notes here hold a link. l shows them all.".to_string()
        } else {
            "No notes here. `tasqx note <text…>` captures one.".to_string()
        };
        let msg = render::truncate(&msg, (area.width as usize).saturating_sub(4), unicode);
        let spans = vec![Span::raw("   "), Span::styled(msg, ink.sty("muted"))];
        line_at(frame, area, top, area.x, spans);
        return None;
    }

    ink.label(frame, area, top, "NOTES", "newest first");
    let c = app.cols();
    let reading = app.ls.mode == Mode::Detail;
    let first = if reading {
        app.ls.cursor - app.reader().above
    } else {
        app.first()
    };
    let bottom = top + 1 + app.list_rows() as u16;
    let mut y = top + 1;
    let mut shown = 0;
    let mark = if unicode { "↗" } else { "L" };
    for (n, &i) in app.ls.matches.iter().enumerate().skip(first) {
        if y >= bottom {
            break;
        }
        let note = &app.notes[i];
        let on = n == app.ls.cursor;
        shown += 1;
        let text = if on && !reading {
            note.preview(c.text_w(), unicode)
        } else {
            vec![task_row::cut(&note.first, c.text_w(), unicode)]
        };
        let row = Row {
            id: &note.handle(),
            mark: if note.links { mark } else { "" },
            text: &text,
            edge: if on && reading {
                &note.added
            } else {
                note.edge()
            },
            on,
            quiet: note.archived || reading,
        };
        y = ink.row(frame, area, y, &c, &row);
        if !on {
            continue;
        }
        let facts = note.facts(reading, c.under_w(), unicode);
        ink.context(frame, area, y, c.indent(), facts);
        y += 1;
        if reading {
            y = draw_body(app, frame, area, y, c.indent());
        }
        if app.answer_rows() > 0 {
            // Under the text being read, a blank line sets the answer apart.
            y = draw_answer(app, ink, frame, area, y + u16::from(reading));
        }
        // And one before the next neighbour of a note being read.
        y += u16::from(reading);
    }
    range(first, shown, app.ls.matches.len(), unicode).filter(|_| !reading)
}

/// The note's text as it was written, from the line it is scrolled to.
fn draw_body(app: &App, frame: &mut Frame, area: Rect, y: u16, indent: usize) -> u16 {
    let lines = app.body_lines();
    let shown = lines.iter().skip(app.ls.scroll).take(app.reader().body);
    let mut y = y;
    for line in shown {
        let spans = vec![Span::raw(" ".repeat(indent)), Span::raw(line.clone())];
        line_at(frame, area, y, area.x, spans);
        y += 1;
    }
    y
}

/// The question a removal asks, under the note it is about, or that the note
/// was kept. Returns the row under it.
fn draw_answer(app: &App, ink: &RowInk, frame: &mut Frame, area: Rect, y: u16) -> u16 {
    let style = if app.confirm.is_some() {
        ink.sty("danger")
    } else {
        RtStyle::default().add_modifier(Modifier::BOLD)
    };
    let (indent, lines) = app.answer();
    let mut y = y;
    for line in lines {
        let spans = vec![Span::raw(" ".repeat(indent)), Span::styled(line, style)];
        line_at(frame, area, y, area.x, spans);
        y += 1;
    }
    y
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::buffer::Buffer;
    use serde_json::json;

    fn note(short: i64, body: &str, status: &str, promoted: Option<&str>) -> Note {
        Note::new(
            &json!({
                "id": format!("uuid-{short}"),
                "short_id": short,
                "_rev": short * 10,
                "body": body,
                "project": if short % 2 == 0 { Value::Null } else { json!("api") },
                "status": status,
                "has_links": body.contains("https://"),
                "promoted_to": promoted,
                "promoted_task_short_id": promoted.map(|_| 64),
            }),
            "2d ago".to_string(),
        )
    }

    fn notes() -> Vec<Note> {
        vec![
            note(4, "idea: a dark-mode toggle", "open", None),
            note(
                3,
                "read https://www.rfc-editor.org/rfc/rfc9457 first",
                "open",
                None,
            ),
            note(2, "try the tracing exporter", "open", None),
            note(1, "filed already", "archived", Some("task:abc")),
        ]
    }

    fn app_with(filter: Filter) -> App {
        let mut a = App::new(notes(), filter, true);
        a.observe(100, 24);
        a
    }

    fn app() -> App {
        app_with(Filter::default())
    }

    fn press(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn ch(c: char) -> KeyEvent {
        press(KeyCode::Char(c))
    }

    fn ids(a: &App) -> Vec<i64> {
        a.ls.matches.iter().map(|&i| a.notes[i].short_id).collect()
    }

    fn draw(a: &App, w: u16, h: u16) -> Buffer {
        crate::tui::list::draw(w, h, |th, caps, f| render(a, th, caps, f))
    }

    fn row(buf: &Buffer, y: u16) -> String {
        (0..buf.area().width)
            .map(|x| buf[(x, y)].symbol())
            .collect()
    }

    fn all(buf: &Buffer) -> String {
        (0..buf.area().height)
            .map(|y| row(buf, y))
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Under `tui::FLOOR` the screen draws the "window too small" lines and
    /// nothing else (owner ruling 2026-12-20).
    #[test]
    fn under_the_floor_the_screen_says_the_window_is_too_small() {
        let mut a = app();
        a.observe(30, 20);
        let text = all(&draw(&a, 30, 20));
        assert!(
            text.contains("window too small") && text.contains("30x20 · needs 40x12"),
            "{text}"
        );
        assert!(!all(&draw(&a, 40, 12)).contains("too small"));
    }

    /// `tasqx notes`' flags are where the screen opens: open notes by
    /// default, `--archived`, `--all`, `--links`, and `--search` as the
    /// query Esc clears.
    #[test]
    fn the_flags_set_the_initial_filter() {
        assert_eq!(ids(&app()), [4, 3, 2]);
        let archived = app_with(Filter {
            show: Show::Archived,
            ..Filter::default()
        });
        assert_eq!(ids(&archived), [1]);
        let every = app_with(Filter {
            show: Show::All,
            ..Filter::default()
        });
        assert_eq!(ids(&every), [4, 3, 2, 1]);
        let links = app_with(Filter {
            links: true,
            ..Filter::default()
        });
        assert_eq!(ids(&links), [3]);
        let mut searched = app_with(Filter {
            query: "EXPORTER".to_string(),
            ..Filter::default()
        });
        assert_eq!(ids(&searched), [2], "the search ignores case");
        assert_eq!(searched.on_key(press(KeyCode::Esc)), Outcome::Stay);
        assert_eq!(ids(&searched), [4, 3, 2], "esc clears --search's query");
    }

    #[test]
    fn l_toggles_the_links_only_view() {
        let mut a = app();
        a.on_key(ch('l'));
        assert_eq!(ids(&a), [3]);
        a.on_key(ch('l'));
        assert_eq!(ids(&a), [4, 3, 2]);
    }

    /// A search keeps the status filter: typing over the open notes never
    /// brings an archived one in.
    #[test]
    fn a_search_never_widens_the_filter() {
        let mut a = app();
        a.on_key(ch('/'));
        for c in "file".chars() {
            a.on_key(ch(c));
        }
        assert!(ids(&a).is_empty(), "{:?}", ids(&a));
        for _ in 0..4 {
            a.on_key(press(KeyCode::Backspace));
        }
        assert_eq!(ids(&a), [4, 3, 2], "an empty query showed archived notes");
    }

    /// Every write carries the rev the screen read.
    #[test]
    fn the_writes_carry_the_rev_they_read() {
        let mut a = app();
        a.on_key(ch('j'));
        assert_eq!(
            a.on_key(ch('a')),
            Outcome::Do(Op::Status {
                id: "uuid-3".into(),
                short_id: 3,
                rev: 30,
                to: "archived"
            })
        );
        assert_eq!(
            a.on_key(ch('t')),
            Outcome::Do(Op::Promote {
                id: "uuid-3".into(),
                short_id: 3,
                rev: 30,
                to: "task"
            })
        );
        assert_eq!(
            a.on_key(ch('m')),
            Outcome::Do(Op::Promote {
                id: "uuid-3".into(),
                short_id: 3,
                rev: 30,
                to: "memory"
            })
        );
    }

    /// `a` on an archived note brings it back.
    #[test]
    fn a_on_an_archived_note_unarchives_it() {
        let mut a = App::new(
            vec![note(5, "set aside", "archived", None)],
            Filter {
                show: Show::Archived,
                ..Filter::default()
            },
            true,
        );
        assert!(matches!(
            a.on_key(ch('a')),
            Outcome::Do(Op::Status { to: "open", .. })
        ));
    }

    /// The bar says what `a` will do to the note under the cursor.
    #[test]
    fn the_a_label_follows_the_note_under_the_cursor() {
        let mut a = App::new(
            vec![
                note(6, "still open", "open", None),
                note(5, "set aside", "archived", None),
            ],
            Filter {
                show: Show::All,
                ..Filter::default()
            },
            true,
        );
        a.observe(140, 24);
        let bar = row(&draw(&a, 140, 24), 23);
        assert!(
            bar.contains("a archive") && !bar.contains("unarchive"),
            "{bar}"
        );
        a.on_key(ch('j'));
        let bar = row(&draw(&a, 140, 24), 23);
        assert!(bar.contains("a unarchive"), "{bar}");
    }

    /// A note key acts only when pressed plain. Ctrl-a is GNU screen's
    /// prefix and tmux sends Esc+key as Alt, so a chord that archived,
    /// promoted or removed a note would write on a keystroke meant for
    /// something else.
    #[test]
    fn a_chord_on_a_note_key_never_writes() {
        let chord = |c: char, m: KeyModifiers| KeyEvent::new(KeyCode::Char(c), m);
        for detail in [false, true] {
            for key in [
                chord('a', KeyModifiers::CONTROL),
                chord('t', KeyModifiers::ALT),
                chord('m', KeyModifiers::ALT),
                chord('x', KeyModifiers::CONTROL),
                chord('l', KeyModifiers::ALT),
            ] {
                let mut a = app();
                if detail {
                    a.on_key(press(KeyCode::Enter));
                }
                let before = (a.confirm.clone(), a.filter.links);
                assert_eq!(a.on_key(key), Outcome::Stay, "{key:?} acted");
                assert_eq!((a.confirm.clone(), a.filter.links), before, "{key:?} acted");
            }
        }
        let mut a = app();
        a.on_key(ch('x'));
        assert_eq!(
            a.on_key(chord('y', KeyModifiers::CONTROL)),
            Outcome::Stay,
            "ctrl-y removed the note"
        );
    }

    /// `x` asks first; only y removes, and anything else keeps the note.
    #[test]
    fn x_removes_only_after_a_y() {
        let mut a = app();
        assert_eq!(a.on_key(ch('x')), Outcome::Stay);
        assert!(all(&draw(&a, 100, 24)).contains("Remove note #4 for good?"));
        assert_eq!(a.on_key(ch('y')), Outcome::Stay, "nobody had seen it yet");
        a.on_key(ch('x'));
        a.question_seen();
        assert_eq!(
            a.on_key(ch('y')),
            Outcome::Do(Op::Remove {
                id: "uuid-4".into(),
                short_id: 4,
                rev: 40,
                body: "idea: a dark-mode toggle".into(),
            })
        );
        for no in [ch('n'), press(KeyCode::Esc), ch('q')] {
            a.on_key(ch('x'));
            a.question_seen();
            assert_eq!(a.on_key(no), Outcome::Stay, "{no:?} removed the note");
            assert!(all(&draw(&a, 100, 24)).contains("Kept note #4"));
        }
    }

    /// A promoted note is offered no promote key, and a promote key pressed
    /// anyway is answered on the screen, not sent.
    #[test]
    fn a_promoted_note_offers_no_promote_keys() {
        let mut a = app_with(Filter {
            show: Show::Archived,
            ..Filter::default()
        });
        let bar = row(&draw(&a, 140, 24), 23);
        assert!(!bar.contains("task") && !bar.contains("memory"), "{bar}");
        assert_eq!(a.on_key(ch('t')), Outcome::Stay);
        let screen = all(&draw(&a, 140, 24));
        assert!(
            screen.contains("Note #1 was already promoted to task #64"),
            "{screen}"
        );
        let open = app();
        let bar = row(&draw(&open, 140, 24), 23);
        assert!(bar.contains("task") && bar.contains("memory"), "{bar}");
    }

    /// The engine refuses to unarchive a promoted note, so the bar does not
    /// offer `a` on one, and `a` pressed anyway is answered on screen.
    #[test]
    fn a_promoted_note_offers_no_archive_key() {
        let mut a = app_with(Filter {
            show: Show::Archived,
            ..Filter::default()
        });
        let bar = row(&draw(&a, 140, 24), 23);
        assert!(!bar.contains("archive"), "{bar}");
        assert_eq!(a.on_key(ch('a')), Outcome::Stay, "a promoted note was sent");
        let screen = all(&draw(&a, 140, 24));
        assert!(screen.contains("Note #1 was already promoted"), "{screen}");
    }

    /// A refusal from the API is a line on the screen, never the end of it.
    #[test]
    fn a_refusal_is_shown_inline() {
        let mut a = app();
        a.said(Err("note #4 changed since it was read".into()));
        let screen = all(&draw(&a, 100, 24));
        assert!(
            row(&draw(&a, 100, 24), 22).contains("changed since it was read"),
            "{screen}"
        );
        a.on_key(ch('j'));
        assert!(!all(&draw(&a, 100, 24)).contains("changed since"));
    }

    /// After a write the list is read again: an archived note leaves the open
    /// view and the cursor takes the row that replaced it.
    #[test]
    fn a_reload_keeps_the_cursor_in_place() {
        let mut a = app();
        a.on_key(ch('j'));
        let mut fresh = notes();
        fresh[1] = note(3, "read https://example.com", "archived", None);
        a.reload(fresh);
        assert_eq!(ids(&a), [4, 2]);
        assert_eq!(a.selected().unwrap().short_id, 2);
        a.on_key(press(KeyCode::Enter));
        a.reload(vec![note(9, "new", "open", None)]);
        assert_eq!(a.ls.mode, Mode::List, "the detail outlived its note");
    }

    /// The detail view shows the body whole: a URL longer than the line is
    /// broken across lines, never cut with an ellipsis.
    #[test]
    fn the_detail_shows_a_long_url_whole() {
        let url = format!("https://example.com/{}", "a".repeat(150));
        let mut a = App::new(
            vec![note(5, &format!("see {url} soon"), "open", None)],
            Filter::default(),
            true,
        );
        a.observe(60, 24);
        a.on_key(press(KeyCode::Enter));
        let buf = draw(&a, 60, 24);
        let joined: String = (3..10).map(|y| row(&buf, y).trim().to_string()).collect();
        assert!(joined.contains(&url), "{}", all(&buf));
        // Its row is one line; the text under it is the note.
        assert!(!row(&buf, 3).contains(&url));
        assert!(
            (4..23).all(|y| !row(&buf, y).contains('…')),
            "{}",
            all(&buf)
        );
    }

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

    /// Clusters are kept whole and measured as the frame draws them: a space
    /// that carries an accent is a character, a joined emoji is not cut in
    /// two, and Arabic pairs do not push the end of a word off the screen.
    #[test]
    fn wrap_body_measures_clusters_as_the_frame_draws_them() {
        let accent = format!("{} \u{301}CAFE", "x".repeat(8));
        assert_eq!(wrap_body(&accent, 8), ["xxxxxxxx", " \u{301}CAFE"]);
        let coder = "\u{1f469}\u{200d}\u{1f4bb}";
        assert_eq!(
            wrap_body(&coder.repeat(3), 5),
            [coder.repeat(2), coder.into()]
        );
        let arabic = format!("{}SUFFIX", "\u{644}\u{627}".repeat(34));
        for w in [12, 47] {
            let lines = wrap_body(&arabic, w);
            assert_eq!(lines.concat(), arabic);
            assert!(lines.iter().all(|l| task_row::cells(l) <= w), "{lines:?}");
        }
        let a = App::new(
            vec![note(4, &arabic, "open", None)],
            Filter::default(),
            true,
        );
        let (_, text) = at(a, 56, 16, &[KeyCode::Enter]);
        assert!(text.contains("SUFFIX"), "{text}");
        assert!(text.contains("2d ago"), "the edge was pushed off:\n{text}");
    }

    /// The open note keeps its own first line in its row, says its state with
    /// the other facts, and does not say that line twice.
    #[test]
    fn an_open_note_keeps_its_first_line_in_its_row() {
        let (_, text) = at(inbox(), 80, 24, &[J, J, J, KeyCode::Enter]);
        let y = y_of(&text, "\u{25b8} #11");
        let line = |n: usize| text.lines().nth(n).unwrap();
        assert!(line(y).contains("Packing list"), "{text}");
        assert!(line(y + 1).contains("open  \u{b7}  api"), "{text}");
        assert!(line(y + 2).contains("- charger"), "{text}");
        assert_eq!(text.matches("Packing list").count(), 1, "{text}");
        // A first line its row cannot show whole is read under it.
        let (_, text) = at(inbox(), 80, 24, &[J, J, J, J, KeyCode::Enter]);
        assert!(text.matches("The East Pier").count() > 4, "{text}");
    }

    /// The strip names no movement where there is nowhere to move, and both
    /// keys that keep a note.
    #[test]
    fn the_strip_names_only_keys_that_do_something() {
        let one = || {
            App::new(
                vec![note(4, "short", "open", None)],
                Filter::default(),
                true,
            )
        };
        for keys in [&[][..], &[KeyCode::Enter]] {
            let (_, text) = at(one(), 160, 24, keys);
            let bar = text.lines().last().unwrap();
            assert!(!bar.contains("j/k") && !bar.contains("ends"), "{bar}");
            assert!(!bar.contains("page"), "{bar}");
        }
        let (_, text) = at(inbox(), 160, 24, &[]);
        assert!(text.lines().last().unwrap().contains("j/k move"), "{text}");
        let (_, text) = at(inbox(), 40, 12, &[X]);
        let bar = text.lines().last().unwrap();
        assert!(bar.contains("y remove permanently   n/esc keep"), "{bar}");
    }

    /// A search inside one project still says which project.
    #[test]
    fn the_project_stays_in_the_header_while_searching() {
        let filter = Filter {
            project: Some("api".into()),
            query: "note".into(),
            ..Filter::default()
        };
        let v = vec![note(3, "note 3", "open", None)];
        let (_, text) = at(App::new(v, filter, true), 80, 24, &[]);
        assert!(
            text.lines().next().unwrap().contains("project api"),
            "{text}"
        );
    }

    /// Every key each table advertises changes something or asks for a
    /// write, so the bar cannot promise a key the screen ignores (D121(c)).
    #[test]
    fn every_key_in_the_tables_does_something() {
        let long: String = (0..60).map(|n| format!("line {n}\n")).collect();
        let setup = |table: &str| {
            let mut v = notes();
            v[1] = note(3, &long, "open", None);
            let mut a = App::new(v, Filter::default(), true);
            a.observe(80, 20);
            a.on_key(ch('j'));
            match table {
                "search" => {
                    a.on_key(ch('/'));
                    a.on_key(ch('e'));
                }
                "detail" => {
                    a.on_key(press(KeyCode::Enter));
                    for _ in 0..10 {
                        a.on_key(ch('j'));
                    }
                }
                "confirm" => {
                    a.on_key(ch('x'));
                    a.question_seen();
                }
                _ => {}
            }
            a
        };
        let state = |a: &App| {
            (
                a.ls.mode,
                a.ls.cursor,
                a.ls.query.clone(),
                a.ls.scroll,
                a.filter.links,
                a.confirm.clone(),
                a.kept.clone(),
                a.echo.clone(),
                a.help.is_open(),
            )
        };
        for (name, table) in [
            ("list", LIST_KEYS),
            ("search", tui::memory::SEARCH_KEYS),
            ("detail", DETAIL_KEYS),
            ("confirm", CONFIRM_KEYS),
        ] {
            // Confirming answers every key (any but y keeps the note); the
            // search types the printable ones, and only those.
            let input = match name {
                "search" => tui::testing::Input::Text,
                "confirm" => tui::testing::Input::Any,
                _ => tui::testing::Input::Keys,
            };
            tui::testing::assert_table_agrees(name, table, input, &|ev| {
                let mut a = setup(name);
                let before = state(&a);
                let out = a.on_key(ev);
                out != Outcome::Stay || state(&a) != before
            });
        }
    }

    #[test]
    fn the_list_names_the_question_and_draws_the_rows() {
        let a = app();
        let buf = draw(&a, 100, 24);
        assert!(row(&buf, 0).contains("3 open notes"), "{}", row(&buf, 0));
        assert!(row(&buf, 3).contains("▸ #4"), "{}", all(&buf));
        assert!(row(&buf, 5).contains('↗'), "{}", all(&buf));
        assert!(row(&buf, 23).contains("quit"), "{}", row(&buf, 23));
    }

    /// A body is sanitised on the way in (D19), asserted on what the screen
    /// keeps, since ratatui's buffer drops control characters by itself.
    #[test]
    fn a_body_is_sanitised_on_the_way_in() {
        let n = note(7, "before\x1b]0;owned\x07after", "open", None);
        assert!(!n.body.contains('\x1b') && !n.body.contains('\x07'));
        assert!(n.body.contains("before") && n.body.contains("after"));
    }

    /// The row the cursor glyph is on.
    fn marked(buf: &Buffer) -> u16 {
        (0..buf.area().height)
            .find(|&y| (0..buf.area().width).any(|x| buf[(x, y)].symbol() == "\u{25b8}"))
            .expect("a cursor row")
    }

    /// D301: under slate the list sits on the canvas, the cursor row on the
    /// mint band, and the key bar on its strip.
    #[test]
    fn under_slate_the_cursor_row_is_the_band_and_the_keys_a_strip() {
        let a = app();
        let th = crate::theme::load("slate", None);
        let caps = crate::theme::Caps {
            depth: crate::theme::ColorDepth::Truecolor,
            ansi: true,
            unicode: true,
        };
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 24)).unwrap();
        term.draw(|f| render(&a, &th, &caps, f)).unwrap();
        let buf = term.backend().buffer().clone();
        crate::tui::testing::assert_slate_ground(&buf, marked(&buf), 0..40, 23);
    }

    /// The packing list the study's reader is checked with: indentation, runs
    /// of spaces, a blank line and a link longer than any line.
    const PACKING: &str = "Packing list\n  - charger\n      Sunday    08:10   10:40\n\n\
        https://docs.example.org/harbor/field-tests/2026-12/airplane-mode-protocol?section=before\
        -departure&revision=14#checklist\nAsk Noor.";

    /// Fourteen open notes, #14 first; #11 is the packing list and #10 has a
    /// first line no width here shows whole.
    fn inbox() -> App {
        let v = (1..=14)
            .rev()
            .map(|n| match n {
                11 => note(11, PACKING, "open", None),
                10 => note(
                    10,
                    &"The East Pier display is wrong ".repeat(8),
                    "open",
                    None,
                ),
                _ => note(n, &format!("short note {n}"), "open", None),
            })
            .collect();
        App::new(v, Filter::default(), true)
    }

    fn at(mut a: App, w: u16, h: u16, keys: &[KeyCode]) -> (App, String) {
        a.observe(w, h);
        for k in keys {
            a.on_key(press(*k));
            a.observe(w, h);
        }
        let text = all(&draw(&a, w, h));
        (a, text)
    }

    /// The screen row that shows `what`.
    fn y_of(text: &str, what: &str) -> usize {
        text.lines()
            .position(|l| l.contains(what))
            .unwrap_or_else(|| panic!("no {what:?} in\n{text}"))
    }

    const J: KeyCode = KeyCode::Char('j');
    const X: KeyCode = KeyCode::Char('x');
    const N: KeyCode = KeyCode::Char('n');

    /// Task #74: the note under the cursor shows more of itself, its
    /// neighbours keep one line each, and its ID and the count stay.
    #[test]
    fn only_the_selected_note_is_previewed() {
        for (w, h) in [(56, 16), (80, 24), (120, 36)] {
            let (_, text) = at(inbox(), w, h, &[J, J, J]);
            assert!(text.contains("14 open notes"), "{text}");
            let y = y_of(&text, "\u{25b8} #11");
            assert!(
                text.lines().nth(y).unwrap().contains("Packing list"),
                "{text}"
            );
            assert!(
                text.lines().nth(y + 1).unwrap().contains("- charger"),
                "{text}"
            );
            assert_eq!(y_of(&text, "#12"), y - 1, "{text}");
            let long = text.lines().filter(|l| l.contains("East Pier")).count();
            assert_eq!(long, 1, "a neighbour took a second line:\n{text}");
            assert!(
                text.contains("6 lines") && text.contains("holds a link"),
                "{text}"
            );
        }
    }

    /// A selected note at the end of a list longer than the screen shows all
    /// of its preview, and the row over the keys says which notes are shown.
    #[test]
    fn the_last_note_shows_its_whole_preview_and_the_range() {
        let (_, text) = at(inbox(), 56, 16, &[KeyCode::Char('G')]);
        let y = y_of(&text, "\u{25b8} #1 ");
        assert!(text.lines().nth(y + 1).unwrap().contains("api"), "{text}");
        assert!(text.lines().nth(14).unwrap().contains("of 14"), "{text}");
    }

    /// Enter opens the note where it stands: the ID line keeps its row and
    /// the count its place, and the body under it is the note's own text.
    #[test]
    fn enter_reads_the_note_in_its_place_and_esc_puts_the_list_back() {
        for (w, h) in [(80, 24), (120, 36)] {
            let mut a = inbox();
            for c in ['/', 'a'] {
                a.on_key(ch(c));
            }
            a.on_key(press(KeyCode::Enter));
            let (a, before) = at(a, w, h, &[J, J, J]);
            let (a, text) = at(a, w, h, &[KeyCode::Enter]);
            assert!(text.contains("of 14 match"), "{text}");
            let (_, after) = at(a, w, h, &[KeyCode::Esc]);
            assert_eq!(before, after);
        }
        let (_, list) = at(inbox(), 80, 24, &[J, J, J]);
        let (_, text) = at(inbox(), 80, 24, &[J, J, J, KeyCode::Enter]);
        assert_eq!(y_of(&list, "\u{25b8} #11"), y_of(&text, "\u{25b8} #11"));
        let col = |s: &str| {
            let l = text.lines().nth(y_of(&text, s)).unwrap();
            l[..l.find(s).unwrap()].chars().count()
        };
        assert_eq!(col("- charger"), col("Packing list") + 2, "{text}");
        assert!(text.contains("    Sunday    08:10   10:40"), "{text}");
        let y = y_of(&text, "\u{25b8} #11");
        let head = text.lines().nth(y).unwrap();
        assert!(
            head.contains("Packing list") && head.contains("2d ago"),
            "{text}"
        );
    }

    /// The whole note can be read at the smallest reviewed size.
    #[test]
    fn a_long_note_scrolls_to_its_last_line_at_56_columns() {
        let (_, top) = at(inbox(), 56, 16, &[J, J, J, KeyCode::Enter]);
        let (_, end) = at(
            inbox(),
            56,
            16,
            &[J, J, J, KeyCode::Enter, KeyCode::Char('G')],
        );
        assert!(top.contains("Packing list"), "{top}");
        assert!(end.contains("Ask Noor."), "{end}");
        assert!(end.contains("#11"), "the ID scrolled away:\n{end}");
    }

    /// A tab is indentation too. The frame drops control characters, so a
    /// tab-indented snippet read as flush left.
    #[test]
    fn a_tab_keeps_its_indentation() {
        assert_eq!(wrap_body("if x:\n\tgo\tnow", 40), ["if x:", "    go  now"]);
    }

    /// Task #75: the question names the note and what cannot be undone,
    /// under the note's own text, and the strip carries the two answers.
    #[test]
    fn the_question_stands_beside_the_note_it_is_about() {
        for (w, h) in [(40, 12), (56, 16), (80, 24), (120, 36)] {
            for keys in [
                &[J, J, J, X][..],
                &[KeyCode::Char('G'), X],
                &[J, J, J, KeyCode::Enter, X],
                &[J, J, J, KeyCode::Enter, KeyCode::Char('G'), X],
            ] {
                let (a, text) = at(inbox(), w, h, keys);
                let id = a.selected().unwrap().short_id;
                let y = y_of(&text, &format!("\u{25b8} #{id}"));
                let q = y_of(&text, &format!("Remove note #{id} for good?"));
                assert!(q > y, "{text}");
                assert!(
                    text.lines()
                        .nth(q + 1)
                        .unwrap()
                        .contains("This cannot be undone."),
                    "{text}"
                );
                let bar = text.lines().last().unwrap();
                assert!(
                    bar.contains("y remove permanently") && bar.contains("n/esc keep"),
                    "{text}"
                );
                assert!(!bar.contains("archive"), "{text}");
            }
        }
    }

    /// The whole question, or the whole receipt, is on screen wherever the
    /// note stands and however long its number is: its rows come before the
    /// neighbours', and its width does not depend on the columns above it. In
    /// a window of 16 rows the reader used to keep the neighbours and let the
    /// key strip cover the question, with `y` still armed under it.
    #[test]
    fn the_question_and_the_receipt_are_whole_at_every_size() {
        let wide = 9_007_199_254_740_993_i64;
        for id in [0, wide] {
            for (w, h) in [(40, 12), (40, 13), (56, 16), (60, 20), (80, 24)] {
                for last in [true, false] {
                    for open in [true, false] {
                        for long in [false, true] {
                            let body = |n: i64| {
                                if long {
                                    PACKING.repeat(3)
                                } else {
                                    format!("note {n}")
                                }
                            };
                            let v = (1..=14)
                                .rev()
                                .map(|n| note(id + n, &body(n), "open", None))
                                .collect();
                            let mut keys = vec![KeyCode::Char(if last { 'G' } else { 'j' })];
                            keys.extend(open.then_some(KeyCode::Enter));
                            keys.push(X);
                            let a = App::new(v, Filter::default(), true);
                            let (a, text) = at(a, w, h, &keys);
                            let n = a.selected().unwrap().short_id;
                            let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
                            let q = format!("Remove note #{n} for good? This cannot be undone.");
                            assert!(flat.contains(&q), "{w}x{h}\n{text}");
                            let (_, text) = at(a, w, h, &[N]);
                            assert!(
                                text.contains(&format!("Kept note #{n}.")),
                                "{w}x{h}\n{text}"
                            );
                        }
                    }
                }
            }
        }
    }

    /// Only a plain lowercase y removes. Every other key keeps the note, says
    /// so in the question's place, and does nothing else.
    #[test]
    fn every_key_but_a_plain_y_keeps_the_note_and_goes_no_further() {
        let none = KeyModifiers::NONE;
        for open in [false, true] {
            for (code, m) in [
                (KeyCode::Char('n'), none),
                (KeyCode::Esc, none),
                (KeyCode::Char('Y'), KeyModifiers::SHIFT),
                (KeyCode::Char('Y'), none),
                (KeyCode::Char('y'), KeyModifiers::SHIFT),
                (KeyCode::Char('y'), KeyModifiers::ALT),
                (KeyCode::Char('y'), KeyModifiers::CONTROL),
                (KeyCode::Char('q'), none),
                (KeyCode::Char('j'), none),
                (KeyCode::Char('a'), none),
                (KeyCode::Char('x'), none),
                (KeyCode::Char('?'), none),
                (KeyCode::Enter, none),
            ] {
                let mut keys = vec![J, J, J];
                keys.extend(open.then_some(KeyCode::Enter));
                let (mut a, _) = at(inbox(), 80, 24, &keys);
                let mode = a.ls.mode;
                a.on_key(ch('x'));
                a.question_seen();
                assert_eq!(a.on_key(KeyEvent::new(code, m)), Outcome::Stay, "{code:?}");
                assert_eq!((a.ls.mode, a.ls.scroll), (mode, 0), "{code:?} went through");
                assert_eq!(a.selected().unwrap().short_id, 11, "{code:?} moved");
                assert!(!a.help.is_open(), "{code:?} went through");
                let text = all(&draw(&a, 80, 24));
                assert!(text.contains("Kept note #11."), "{code:?}\n{text}");
                assert!(!text.contains("for good?"), "{code:?}\n{text}");
                assert!(text.lines().last().unwrap().contains("archive"), "{text}");
                // A y after the receipt answers no question.
                assert_eq!(a.on_key(ch('y')), Outcome::Stay, "{code:?} left it open");
            }
        }
    }

    /// Esc in the reader after a cancelled removal goes back to the row.
    #[test]
    fn a_cancelled_removal_in_the_reader_returns_to_the_same_row() {
        let (_, before) = at(inbox(), 80, 24, &[J, J, J]);
        let (_, after) = at(
            inbox(),
            80,
            24,
            &[J, J, J, KeyCode::Enter, X, N, KeyCode::Esc],
        );
        assert_eq!(before, after);
    }

    /// Task #75, the one that must never fail: rows that change under an open
    /// question cannot turn the y on another note. Whatever arrives, y
    /// removes the note that was asked about, as it was shown, or nothing.
    #[test]
    fn a_refresh_under_the_question_never_removes_another_note() {
        let asked = Outcome::Do(Op::Remove {
            id: "uuid-3".into(),
            short_id: 3,
            rev: 30,
            body: "note 3".into(),
        });
        let open = |s: &[i64]| -> Vec<Note> {
            s.iter()
                .map(|&n| note(n, &format!("note {n}"), "open", None))
                .collect()
        };
        let mut edited = open(&[4, 3, 2]);
        edited[1].rev = 31;
        let mut imported = open(&[4, 3, 2]);
        imported[1] = note(3, "other words, same rev", "open", None);
        let mut filed = open(&[4, 3, 2]);
        filed[1].archived = true;
        for (name, fresh, y) in [
            ("rows above it", open(&[9, 8, 7, 4, 3, 2]), asked.clone()),
            ("another order", open(&[2, 3, 4]), asked.clone()),
            ("its neighbours gone", open(&[3]), asked.clone()),
            ("the note gone", open(&[4, 2, 1]), Outcome::Stay),
            ("every note gone", open(&[]), Outcome::Stay),
            ("the note edited", edited, Outcome::Stay),
            ("other words under its rev", imported, Outcome::Stay),
            ("the note archived out of view", filed, Outcome::Stay),
        ] {
            for reader in [false, true] {
                let mut a = App::new(open(&[4, 3, 2]), Filter::default(), true);
                a.observe(80, 24);
                a.on_key(ch('j'));
                if reader {
                    a.on_key(press(KeyCode::Enter));
                }
                a.on_key(ch('x'));
                let again = fresh
                    .iter()
                    .map(|n| {
                        let mut c = note(n.short_id, &n.body, "open", None);
                        (c.rev, c.archived) = (n.rev, n.archived);
                        c
                    })
                    .collect();
                a.reload(again);
                let text = all(&draw(&a, 80, 24));
                assert_eq!(
                    text.contains("Remove note #3 for good?"),
                    y != Outcome::Stay,
                    "{name}: the question and the answer disagree\n{text}"
                );
                if y == Outcome::Stay {
                    assert!(text.contains("nothing was removed"), "{name}\n{text}");
                }
                a.question_seen();
                assert_eq!(a.on_key(ch('y')), y, "{name}, reader {reader}");
            }
        }
    }

    /// An archived note says so in a word, not only by a quieter colour.
    #[test]
    fn an_archived_note_says_so_on_its_row() {
        let a = app_with(Filter {
            show: Show::All,
            ..Filter::default()
        });
        let (_, text) = at(a, 80, 24, &[]);
        let row = text.lines().nth(y_of(&text, "#1 ")).unwrap();
        assert!(row.contains("promoted"), "{text}");
    }

    /// With nothing on screen to act on, the strip offers no key that acts.
    #[test]
    fn an_empty_list_offers_no_action() {
        let (_, text) = at(
            inbox(),
            120,
            36,
            &[KeyCode::Char('/'), KeyCode::Char('%'), KeyCode::Enter],
        );
        let bar = text.lines().last().unwrap();
        for word in ["open", "archive", "task", "memory", "remove"] {
            assert!(!bar.contains(word), "{bar}");
        }
        assert!(bar.contains("clear") && bar.contains("quit"), "{bar}");
    }
}
