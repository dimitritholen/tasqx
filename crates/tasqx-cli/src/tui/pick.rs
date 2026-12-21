//! The task browser: `tasqx pick` (DESIGN.md §10, D55, D124).
//!
//! The memory browser's shape (D121) over the working set. `j`/`k` move, `/`
//! opens a fuzzy search on the header line, Enter opens the task's `show` card
//! (D122), and `s` starts the task — the one key here with an effect on the
//! store. The key bar on the bottom row is generated from the table for the
//! mode the screen is in, so it cannot advertise a key the screen ignores.
//!
//! Every row is the dashboard's task row ([`tui::task_row`], D312): ID, title
//! and a right edge for the running clock, a blocker or the deadline, with the
//! selected task's whole title and a context line under it. The card is
//! `show`'s: the printed renderer paints, and [`tui::painted_line`] carries
//! what it painted into the frame. There is no second layout of a task here
//! to drift from the first.
//!
//! Same split as every screen on the `tui` foundation (D26): [`App`] folds one
//! key into state and answers with an [`Action`] the caller performs, and
//! [`render`] draws `&App` into a `Frame` and decides nothing. The one thing
//! the screen cannot do for itself is read a task from the store, so it asks:
//! [`App::wanted`] names the task whose card it needs and the caller answers
//! with [`App::set_detail`].
//!
//! # Why `s` starts, and why that ends the session
//!
//! D55's reasoning for starting rather than printing a ref stands: the screen
//! refuses a pipe, so a printed ref could only be retyped by hand. What moved
//! (D124) is the key. Enter used to start; it now reads, because on a browser
//! Enter is the key a reader presses to look, and a look that started a timer
//! is the most expensive mis-aimed keystroke this screen could have. `s` is
//! `tasqx start`'s word, and the one D80 plans for the dashboard's row actions
//! (the shipped dashboard still spends `s` on its sort order, D124 "Left
//! standing"). Starting still ends the session:
//! `pick` answers "which of these am I doing now", and beginning it is that
//! answer.

use std::rc::Rc;

use jiff::Timestamp;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;
use serde_json::Value;
use tasqx_core::markdown::TimeFormat;

use crate::render::{self, TaskRow};
use crate::theme::{Caps, Ctx, Theme};
use crate::tui::help::Section;
use crate::tui::list::{no_match, KeyGate, ListState, Mode};
use crate::tui::{self, first_visible, fuzzy, rt_style, Hint, Key};

/// One candidate task: the `task.list` row as the store sent it, for
/// `render::task_row` to lay out, plus what the search reads.
///
/// Constructed only through [`Row::new`], which is where the searchable
/// `fields` are derived FROM the sanitised text (D19), so a query cannot match
/// on bytes the screen never draws. The drawn text is sanitised where it is
/// drawn, by the same `render::task_row` and `render::task_detail` the printed
/// commands go through; [`painted_line`](tui::painted_line) then honours only
/// the painter's own escapes.
pub struct Row {
    /// What the screen shows, and what the reader and the agent call the task.
    pub short_id: i64,
    /// The task's UUID: what a read, a start or a launch acts on (D320). A
    /// short id can pass to another task while the screen is open.
    pub id: String,
    /// Sanitised: the scrollback line after `s` names the task by it.
    pub title: String,
    task: Value,
    /// The id, the title, the project and the tag list, lowercased and kept
    /// SEPARATE: a term matches this row when it is a subsequence of any ONE
    /// of them.
    ///
    /// One concatenated haystack was the first version and it was wrong in a
    /// way that only shows up on real data: a subsequence may take each letter
    /// from a different field, so with every task in `work.tasqx` the query
    /// `wac` matched "Publish API docs" — `w` from the project, `a` from
    /// `tasqx`, `c` from `docs`. Per field, the letters have to come from one
    /// thing the reader can see.
    ///
    /// Priority is deliberately absent: `H` is one letter that also appears in
    /// half the titles in any store.
    fields: [String; 4],
}

impl Row {
    pub fn new(task: Value) -> Self {
        let text = |key: &str| render::san(task.get(key).and_then(Value::as_str).unwrap_or(""));
        let short_id = task.get("short_id").and_then(Value::as_i64).unwrap_or(0);
        let title = text("title");
        let project = text("project");
        let tags = render::san(
            &task
                .get("tags")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join(" ")
                })
                .unwrap_or_default(),
        );
        let fields = [
            short_id.to_string(),
            title.to_lowercase(),
            project.to_lowercase(),
            tags.to_lowercase(),
        ];
        Row {
            short_id,
            id: text("id"),
            title,
            task,
            fields,
        }
    }

    /// How well this row matches every term of an already-lowercased query,
    /// or `None` when some term matches no field (D100, with D121's
    /// whole-term bonus, D124).
    fn score(&self, terms: &[&str]) -> Option<i64> {
        fuzzy::score_terms(&self.fields, &FIELD_WEIGHT, terms)
    }
}

/// Per-field bonus on top of a term's match score, in `fields`' order (id,
/// title, project, tags): the thing with a name outranks incidental metadata
/// (audit #203).
const FIELD_WEIGHT: [i64; 4] = [250, 250, 50, 50];

/// What is said when a task shown on this screen is no longer in the store:
/// `done` names what therefore did not happen.
pub(crate) fn gone(short_id: i64, done: &str) -> String {
    format!("#{short_id} no longer exists; nothing {done}")
}

/// An intent for the caller to carry out. `App` performs nothing itself.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    /// Start this task and leave the screen.
    Start { short_id: i64 },
    /// Leave having started nothing. An ordinary end to a session since D128:
    /// this screen is a browser, and closing one is not a failed run — the
    /// caller exits 0 and writes nothing to the scrollback. (Under D55, when
    /// `pick` was a chooser whose whole output was the start, this was exit
    /// 4.) A request that could not be SERVED is still non-zero, but that is
    /// decided before the screen opens.
    Cancel,
}

/// The state of the screen.
pub struct App {
    rows: Vec<Row>,
    /// `render::task_row` of each row, measured once: `list`'s cells.
    table: Vec<TaskRow>,
    /// What each candidate's row draws, read at `now`; a running clock is
    /// measured again on every frame by [`App::retime`] (D312).
    facts: Vec<tui::task_row::Facts>,
    /// The ID and right-edge widths, measured over every candidate rather
    /// than the matches, so a search does not move the titles sideways.
    cols: tui::task_row::Columns,
    /// How many projects the candidates span: past one, the selected row's
    /// context names its project (D312).
    projects: usize,
    /// Cursor, query, mode and scroll (the first card line the detail view
    /// shows); `matches` is in the store's `-urgency` order while there is no
    /// query.
    ls: ListState,
    /// The `task.get` answer for the card, or why it could not be read.
    detail: Option<(i64, Result<Value, String>)>,
    /// A sentence for the bottom row in place of the key bar, until the next
    /// key: why a key did nothing (`s` on a task that cannot start).
    status: Option<String>,
    theme: Theme,
    caps: Caps,
    time_format: TimeFormat,
    /// The filter the candidates were read with, echoed on the header (rule 8).
    filter: String,
    /// The instant every date on this screen is measured against: the rows
    /// the caller read. Only a running clock moves past it, frame by frame
    /// through [`App::retime`].
    now: Timestamp,
    /// `tasqx work`'s chooser (D245): Enter picks the task under the cursor
    /// rather than opening its card.
    choose: bool,
    /// What a frame would otherwise rebuild on every draw (#36).
    memo: Memo,
    /// The help screen `?` opens (D302).
    help: tui::help::State,
    /// Whether an Enter is the reader's or the keyboard's: asked in the
    /// chooser only (D320).
    enter: KeyGate,
}

/// The painted card for one (task id, rev, width), and `list`'s summary line
/// for one width: each was rebuilt on every frame, the card up to four times
/// (the scroll limit, the key table, the position and the draw), and the
/// summary walks every candidate row. Rows, the theme and the screen's
/// instant never change during a session, so the width is the whole key for
/// the summary; a card is keyed on the task's `_rev` as well, and
/// `set_detail` empties it, so a re-read always shows. The rows' own facts
/// and columns (D312) do not depend on the width at all, so they are read
/// once in [`App::new`].
#[derive(Default)]
struct Memo {
    card: tui::memo::Memo<(i64, i64, usize), Vec<String>>,
    summary: tui::memo::Memo<usize, String>,
}

impl App {
    pub fn new(rows: Vec<Row>, ctx: &Ctx, filter: &str, now: Timestamp) -> Self {
        let table = rows
            .iter()
            .map(|r| render::task_row(&r.task, now, ctx.caps.unicode))
            .collect();
        let facts: Vec<tui::task_row::Facts> = rows
            .iter()
            .map(|r| tui::task_row::Facts::from_json(&r.task, now))
            .collect();
        let cols = tui::task_row::Columns::of(&facts);
        let projects = rows
            .iter()
            .map(|r| r.fields[2].as_str())
            .collect::<std::collections::HashSet<_>>()
            .len();
        App {
            ls: ListState::new(rows.len()),
            rows,
            table,
            facts,
            cols,
            projects,
            detail: None,
            status: None,
            theme: ctx.theme.clone(),
            caps: ctx.caps,
            time_format: ctx.time_format,
            filter: render::san(filter),
            now,
            choose: false,
            memo: Memo::default(),
            help: tui::help::State::default(),
            enter: KeyGate::new(KeyCode::Enter),
        }
    }

    /// The chooser `tasqx work` opens (D245): Enter answers with the task
    /// under the cursor, and the cursor starts on `preselect` when it is
    /// listed (`tasqx next`'s answer).
    pub fn choosing(mut self, preselect: Option<i64>) -> Self {
        self.choose = true;
        self.enter.arm();
        if let Some(i) = preselect.and_then(|id| self.rows.iter().position(|r| r.short_id == id)) {
            self.ls.cursor = i;
        }
        self
    }

    /// Measure every running clock again at `now`, once per frame. The rows
    /// stay as they were read, and so does every date on the screen; only
    /// the clock moves, from the run's persisted `active_since` (D312).
    pub fn retime(&mut self, now: Timestamp) {
        for f in &mut self.facts {
            f.retime(now);
            self.cols.widen(f);
        }
    }

    /// The terminal's size, re-read before every frame so paging and the
    /// card's width and scroll limit follow a resize.
    pub fn observe(&mut self, width: u16, height: u16) {
        self.ls.size = (width, height);
        self.ls.scroll = self.ls.scroll.min(self.max_scroll());
    }

    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    #[cfg(test)]
    /// The indices of `rows` currently listed, in display order.
    pub fn matches(&self) -> &[usize] {
        &self.ls.matches
    }

    #[cfg(test)]
    pub fn cursor(&self) -> usize {
        self.ls.cursor
    }

    /// Whether the help screen is open.
    #[cfg(test)]
    pub fn help_open(&self) -> bool {
        self.help.is_open()
    }

    #[cfg(test)]
    pub fn mode(&self) -> Mode {
        self.ls.mode
    }

    /// The highlighted row, or `None` when nothing matches the query.
    pub fn selected(&self) -> Option<&Row> {
        self.ls.matches.get(self.ls.cursor).map(|i| &self.rows[*i])
    }

    /// The task whose card the screen needs and does not have: the one under
    /// the cursor, once the card is open.
    pub fn wanted(&self) -> Option<i64> {
        if self.ls.mode != Mode::Detail {
            return None;
        }
        let id = self.selected()?.short_id;
        match &self.detail {
            Some((have, _)) if *have == id => None,
            _ => Some(id),
        }
    }

    /// The `task.get` answer for `id`, or the sentence saying why there is
    /// none (the task can be gone by the time the key arrives).
    pub fn set_detail(&mut self, id: i64, task: Result<Value, String>) {
        // The error sentence is built from a store message, and it is painted
        // through the same seam as everything else, so it is sanitised too.
        self.detail = Some((id, task.map_err(|why| render::san(&why))));
        self.memo.card.clear();
        self.ls.scroll = self.ls.scroll.min(self.max_scroll());
    }

    /// Task `short_id` turned out to be gone when the screen went to act on
    /// it: back to the list, with a sentence saying so and what did not happen.
    pub fn gone(&mut self, short_id: i64) {
        let what = match (self.ls.mode, self.choose) {
            (_, true) => "launched",
            // `s` on an open card, unless the card itself never came.
            (Mode::Detail, false) if self.wanted().is_some() => "opened",
            _ => "started",
        };
        self.ls.mode = Mode::List;
        self.detail = None;
        self.status = Some(gone(short_id, what));
    }

    /// Hear a key event before anything acts on it, `waited` being how long
    /// the loop waited for it. Every event, also a release and a key the
    /// screen does not answer: [`KeyGate`] tells a held Enter by them.
    pub fn hear(&mut self, key: &KeyEvent, waited: std::time::Duration) {
        self.enter.hear(key, waited);
    }

    /// Fold one key into the state.
    ///
    /// Only presses count: Windows reports a release for every key, and
    /// folding both in typed every letter twice and moved twice per press.
    pub fn on_key(&mut self, key: KeyEvent) -> Option<Action> {
        if key.kind != KeyEventKind::Press {
            return None;
        }
        // Typing, AltGr's Ctrl+Alt is how a character arrives (task #168).
        let ctrl = if self.ls.mode == Mode::Search && !self.help.is_open() {
            tui::ctrl_chord(&key)
        } else {
            key.modifiers.contains(KeyModifiers::CONTROL)
        };
        self.status = None;
        // Ctrl-C leaves from any state, mid-query included: a modal screen that
        // traps the conventional interrupt is how a TUI ends up killed from
        // another window with the terminal still in raw mode. From the
        // dashboard it leaves the picker, not the dashboard (#229 item 10).
        if ctrl && key.code == KeyCode::Char('c') {
            return Some(Action::Cancel);
        }
        // Open, the help takes every other key and acts on nothing behind it.
        if self.help.on_key(&key) {
            return None;
        }
        match self.ls.mode {
            Mode::List => self.list_key(key, ctrl),
            Mode::Search => {
                let rows = &self.rows;
                self.ls
                    .search_key(key, ctrl, rows.len(), |i, terms| rows[i].score(terms));
                None
            }
            Mode::Detail => self.detail_key(key),
        }
    }

    /// Start the task under the cursor — when `task.start` would.
    ///
    /// A filter can list closed and parked work (`pick project:web`, and the
    /// dashboard's `p` from PROJECTS), and `s` on a done row used to leave
    /// the screen to be refused by the engine: exit 5 from `pick`, and the
    /// whole dashboard gone when `pick` was opened from it. The row's status
    /// is in hand, so the refusal happens here, in words, and the reader
    /// stays where they were.
    fn start(&mut self) -> Option<Action> {
        let row = self.selected()?;
        let status = row
            .task
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or("pending");
        if matches!(status, "pending" | "active") {
            return Some(Action::Start {
                short_id: row.short_id,
            });
        }
        let dash = if self.caps.unicode { "—" } else { "-" };
        self.status = Some(format!(
            "#{} is {} {dash} only a pending or running task can start",
            row.short_id,
            render::san(status)
        ));
        None
    }

    fn list_key(&mut self, key: KeyEvent, ctrl: bool) -> Option<Action> {
        // A held Enter that applied the search must not go on to launch an
        // agent on the match: that takes a press of its own (D320). In `pick`
        // Enter only reads, so it is never refused.
        if self.choose && key.code == KeyCode::Enter && self.enter.repeated() {
            self.status = self.selected().map(|row| {
                let again = if self.enter.reports_releases() {
                    "Let go of enter, then press it again"
                } else {
                    "Wait a moment, then press enter again"
                };
                let full = format!("{again} to launch #{}", row.short_id);
                if full.len() + 2 <= self.ls.size.0 as usize {
                    full
                } else {
                    again.to_string()
                }
            });
            return None;
        }
        if self.choose && key.code == KeyCode::Enter {
            return self.start();
        }
        // A page starts from the screen's own bounds, not from a stride: the
        // next screen is centred on a selection whose height can differ, and
        // a stride measured on this one let the two screens miss each other.
        // PageDown selects the first task past the last one shown, PageUp the
        // first before the first one shown, so adjacent screens always meet.
        if !ctrl && matches!(key.code, KeyCode::PageDown | KeyCode::PageUp) {
            let len = self.ls.matches.len();
            if len > 0 {
                let (first, shown) = self.viewport();
                self.ls.cursor = if key.code == KeyCode::PageDown {
                    (first + shown).min(len - 1)
                } else {
                    first.saturating_sub(1)
                };
            }
            return None;
        }
        let rows = &self.rows;
        let score = |i: usize, terms: &[&str]| rows[i].score(terms);
        if self.ls.list_key(key, ctrl, self.page(), rows.len(), score) {
            return None;
        }
        match key.code {
            // The chooser launches on Enter alone: an `s` there did the same
            // as Enter, under a name its key table never gave it (D302).
            KeyCode::Char('s') if !self.choose => self.start(),
            KeyCode::Char('?') if !ctrl => {
                self.help.open();
                None
            }
            KeyCode::Esc | KeyCode::Char('q') => Some(Action::Cancel),
            _ => None,
        }
    }

    fn detail_key(&mut self, key: KeyEvent) -> Option<Action> {
        // Read, then start: the card is where the decision gets made.
        if key.code == KeyCode::Char('s') {
            return self.start();
        }
        if key.code == KeyCode::Char('?') {
            self.help.open();
            return None;
        }
        // The card is read again the next time it opens, so a failed read
        // is retried and a card does not outlive the list around it.
        if self
            .ls
            .detail_key(key, self.detail_rows(), self.max_scroll())
        {
            self.detail = None;
        }
        None
    }

    /// Rows the list gets: the frame less the header, the blank line under
    /// it, the column labels, the blank line above the key bar, and the bar.
    fn list_rows(&self) -> usize {
        (self.ls.size.1 as usize).saturating_sub(5).max(1)
    }

    /// How the rows are laid out at this size: one margin cell at each side,
    /// and a selected title that may take at most half the list.
    fn fit(&self) -> tui::task_row::Fit {
        let rows = self.list_rows();
        tui::task_row::Fit {
            width: (self.ls.size.0 as usize).saturating_sub(2),
            cols: self.cols,
            title_lines: (rows / 2).max(1),
            context: rows >= 3,
            project: self.projects > 1,
        }
    }

    /// The tasks the list shows beside the selection: its lines less the
    /// selected row's extra ones. Half of it is what ctrl-d and ctrl-u move.
    fn page(&self) -> usize {
        let extra = self.ls.matches.get(self.ls.cursor).map_or(0, |&i| {
            tui::task_row::height(&self.facts[i], true, &self.fit()) - 1
        });
        self.list_rows().saturating_sub(extra).max(1)
    }

    /// The list's viewport: the first task shown and how many are shown, all
    /// of them whole. What [`draw_list`] lays out and the page keys move from.
    fn viewport(&self) -> (usize, usize) {
        let len = self.ls.matches.len();
        let page = self.page();
        let first = first_visible(self.ls.cursor, len, page);
        (first, page.min(len - first))
    }

    /// Rows the card gets: the frame less the blank line and the key bar.
    fn detail_rows(&self) -> usize {
        (self.ls.size.1 as usize).saturating_sub(2).max(1)
    }

    /// A render context at `cols` cells, for the printed renderers.
    fn ctx_at(&self, cols: usize) -> Ctx {
        Ctx {
            theme: self.theme.clone(),
            caps: self.caps,
            cols,
            time_format: self.time_format,
        }
    }

    /// The card for the task under the cursor, painted, one entry per line:
    /// `show`'s own rendering (D122) at this screen's width, built once per
    /// (task, rev, width) rather than on every frame (#36).
    fn card(&self) -> Rc<Vec<String>> {
        let Some(sel) = self.selected() else {
            return Rc::default();
        };
        let cols = (self.ls.size.0 as usize).saturating_sub(2);
        match &self.detail {
            Some((id, Ok(task))) if *id == sel.short_id => {
                let rev = task.get("_rev").and_then(Value::as_i64).unwrap_or(0);
                self.memo.card.get((*id, rev, cols), || {
                    render::task_detail(&self.ctx_at(cols), task, self.now)
                        .lines()
                        .map(str::to_string)
                        .collect()
                })
            }
            Some((id, Err(why))) if *id == sel.short_id => {
                Rc::new(vec![self.theme.paint("warn", why, &self.caps)])
            }
            _ => Rc::default(),
        }
    }

    /// `list`'s summary line for the header, at `w` cells, once per width.
    fn summary_at(&self, w: usize) -> Rc<String> {
        self.memo.summary.get(w, || {
            let tasks: Vec<&Value> = self.rows.iter().map(|r| &r.task).collect();
            render::table_summary(
                &self.ctx_at(w),
                &render::Summary {
                    tasks: &tasks,
                    rows: &self.table,
                    count: self.rows.len() as i64,
                    total: self.rows.len() as i64,
                    label: Some(&self.filter),
                    now: self.now,
                    day_grouped: false,
                },
            )
        })
    }

    fn max_scroll(&self) -> usize {
        if self.ls.mode != Mode::Detail {
            return 0;
        }
        self.card().len().saturating_sub(self.detail_rows())
    }
}

// ============================================================================
// The key tables
// ============================================================================

/// The list's keys with no search kept. The footer is drawn from this, lowest
/// rank first, so the way out ranks first of all: at any width the bar says
/// how to leave. Esc leaves here, so it rides on `q`'s row rather than being
/// called `clear` with nothing to clear.
pub const LIST_KEYS: &[Key] = &[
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
        keys: "ctrl-n / ctrl-p",
        help: "move down / up",
        footer: None,
    },
    Key {
        keys: "/",
        help: "search ids, titles, projects and tags",
        footer: Some(Hint {
            keys: "/",
            word: "search",
            rank: 3,
        }),
    },
    Key {
        keys: "enter",
        help: "read the task under the cursor",
        footer: Some(Hint {
            keys: "enter",
            word: "read",
            rank: 2,
        }),
    },
    Key {
        keys: "s",
        help: "start the task under the cursor, and leave",
        footer: Some(Hint {
            keys: "s",
            word: "start",
            rank: 1,
        }),
    },
    Key {
        keys: "g / G / home / end",
        help: "first / last task",
        footer: Some(Hint {
            keys: "g/G",
            word: "ends",
            rank: 5,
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
    tui::help::HELP_KEY,
    Key {
        keys: "q / esc / ctrl-c",
        // "leave", not "quit": opened from the dashboard, `q` goes back to it.
        help: "leave, starting nothing (back to the dashboard, when opened from it)",
        footer: Some(Hint {
            keys: "q",
            word: "leave",
            rank: 0,
        }),
    },
];

/// The list's keys with a search kept: Esc clears it first, and the strip
/// says so down to the smallest window (D285), beside what acts and the way
/// out, ahead of how to move (D320).
pub const LIST_FILTERED_KEYS: &[Key] = &[
    Key {
        keys: "j / k / down / up",
        help: "move down / up",
        footer: Some(Hint {
            keys: "j/k",
            word: "move",
            rank: 3,
        }),
    },
    Key {
        keys: "ctrl-n / ctrl-p",
        help: "move down / up",
        footer: None,
    },
    Key {
        keys: "/",
        help: "edit the search",
        footer: Some(Hint {
            keys: "/",
            word: "edit",
            rank: 3,
        }),
    },
    Key {
        keys: "enter",
        help: "read the task under the cursor",
        footer: Some(Hint {
            keys: "enter",
            word: "read",
            rank: 2,
        }),
    },
    Key {
        keys: "s",
        help: "start the task under the cursor, and leave",
        footer: Some(Hint {
            keys: "s",
            word: "start",
            rank: 1,
        }),
    },
    Key {
        keys: "g / G / home / end",
        help: "first / last task",
        footer: Some(Hint {
            keys: "g/G",
            word: "ends",
            rank: 5,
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
        help: "clear the search",
        footer: Some(Hint {
            keys: "esc",
            word: "clear",
            rank: 1,
        }),
    },
    tui::help::HELP_KEY,
    Key {
        keys: "q / ctrl-c",
        help: "leave, starting nothing (back to the dashboard, when opened from it)",
        footer: Some(Hint {
            keys: "q",
            word: "leave",
            rank: 0,
        }),
    },
];

/// The list's keys when nothing is listed (a search that matched nothing):
/// only the ones that still do something, D62's rule for a bar.
pub const LIST_EMPTY_KEYS: &[Key] = &[
    Key {
        keys: "/",
        help: "edit the search",
        footer: Some(Hint {
            keys: "/",
            word: "edit",
            rank: 2,
        }),
    },
    Key {
        keys: "esc",
        help: "clear the search",
        footer: Some(Hint {
            keys: "esc",
            word: "clear",
            rank: 1,
        }),
    },
    tui::help::HELP_KEY,
    Key {
        keys: "q / ctrl-c",
        help: "leave, starting nothing",
        footer: Some(Hint {
            keys: "q",
            word: "leave",
            rank: 0,
        }),
    },
];

/// `tasqx work`'s chooser (D245): enter launches, and there is no card.
pub const CHOOSE_KEYS: &[Key] = &[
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
        keys: "ctrl-n / ctrl-p",
        help: "move down / up",
        footer: None,
    },
    Key {
        keys: "/",
        help: "search ids, titles, projects and tags",
        footer: Some(Hint {
            keys: "/",
            word: "search",
            rank: 2,
        }),
    },
    Key {
        keys: "enter",
        help: "launch the agent on the task under the cursor",
        footer: Some(Hint {
            keys: "enter",
            word: "launch",
            rank: 1,
        }),
    },
    Key {
        keys: "g / G / home / end",
        help: "first / last task",
        footer: Some(Hint {
            keys: "g/G",
            word: "ends",
            rank: 5,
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
    tui::help::HELP_KEY,
    Key {
        keys: "q / esc / ctrl-c",
        help: "leave, launching nothing",
        footer: Some(Hint {
            keys: "q",
            word: "leave",
            rank: 0,
        }),
    },
];

/// [`CHOOSE_KEYS`] with a search kept: Esc clears it first.
pub const CHOOSE_FILTERED_KEYS: &[Key] = &[
    Key {
        keys: "j / k / down / up",
        help: "move down / up",
        footer: Some(Hint {
            keys: "j/k",
            word: "move",
            rank: 3,
        }),
    },
    Key {
        keys: "ctrl-n / ctrl-p",
        help: "move down / up",
        footer: None,
    },
    Key {
        keys: "/",
        help: "edit the search",
        footer: Some(Hint {
            keys: "/",
            word: "edit",
            rank: 2,
        }),
    },
    Key {
        keys: "enter",
        help: "launch the agent on the task under the cursor",
        footer: Some(Hint {
            keys: "enter",
            word: "launch",
            rank: 1,
        }),
    },
    Key {
        keys: "esc",
        help: "clear the search",
        footer: Some(Hint {
            keys: "esc",
            word: "clear",
            rank: 1,
        }),
    },
    Key {
        keys: "g / G / home / end",
        help: "first / last task",
        footer: Some(Hint {
            keys: "g/G",
            word: "ends",
            rank: 5,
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
    tui::help::HELP_KEY,
    Key {
        keys: "q / ctrl-c",
        help: "leave, launching nothing",
        footer: Some(Hint {
            keys: "q",
            word: "leave",
            rank: 0,
        }),
    },
];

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
        help: "leave, starting nothing (back to the dashboard, when opened from it)",
        footer: None,
    },
];

/// The search line's keys when the query matches nothing: there is nothing
/// to move through.
pub const SEARCH_EMPTY_KEYS: &[Key] = &[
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
        keys: "ctrl-u",
        help: "clear the query",
        footer: Some(Hint {
            keys: "ctrl-u",
            word: "clear",
            rank: 1,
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
        help: "leave, starting nothing (back to the dashboard, when opened from it)",
        footer: None,
    },
];

/// The card's keys.
pub const DETAIL_KEYS: &[Key] = &[
    Key {
        keys: "j / k / down / up",
        help: "scroll down / up",
        footer: Some(Hint {
            keys: "j/k",
            word: "scroll",
            rank: 1,
        }),
    },
    Key {
        keys: "space / b / pgdn / pgup",
        help: "a page down / up",
        footer: Some(Hint {
            keys: "space",
            word: "page",
            rank: 3,
        }),
    },
    Key {
        keys: "g / G / home / end",
        help: "top / bottom",
        footer: Some(Hint {
            keys: "g/G",
            word: "ends",
            rank: 4,
        }),
    },
    Key {
        keys: "s",
        help: "start this task, and leave",
        footer: Some(Hint {
            keys: "s",
            word: "start",
            rank: 2,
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
        help: "leave, starting nothing (back to the dashboard, when opened from it)",
        footer: None,
    },
];

/// The card's keys when it fits the screen: nothing to scroll.
pub const DETAIL_FIT_KEYS: &[Key] = &[
    Key {
        keys: "s",
        help: "start this task, and leave",
        footer: Some(Hint {
            keys: "s",
            word: "start",
            rank: 1,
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
        help: "leave, starting nothing (back to the dashboard, when opened from it)",
        footer: None,
    },
];

/// The table for the state the screen is in. Each state that has keys with
/// nothing to act on — nothing listed, no search to clear, a card with
/// nothing to scroll — has a table of its own, so the bar only names live
/// keys (D62).
fn keys_for(app: &App) -> &'static [Key] {
    let empty = app.ls.matches.is_empty();
    match app.ls.mode {
        Mode::List if empty => LIST_EMPTY_KEYS,
        Mode::List if app.choose && !app.ls.query.is_empty() => CHOOSE_FILTERED_KEYS,
        Mode::List if app.choose => CHOOSE_KEYS,
        Mode::List if !app.ls.query.is_empty() => LIST_FILTERED_KEYS,
        Mode::List => LIST_KEYS,
        Mode::Search if empty => SEARCH_EMPTY_KEYS,
        Mode::Search => SEARCH_KEYS,
        Mode::Detail if app.card().len() > app.detail_rows() => DETAIL_KEYS,
        Mode::Detail => DETAIL_FIT_KEYS,
    }
}

/// What `?` shows in `pick` (D302).
pub(crate) const HELP: tui::help::Help = tui::help::Help {
    screen: "pick",
    sections: &[
        Section {
            title: "In the list",
            keys: LIST_KEYS,
            only: &[],
        },
        Section {
            title: "With a search kept",
            keys: LIST_FILTERED_KEYS,
            only: &[],
        },
        Section {
            title: "In the search",
            keys: SEARCH_KEYS,
            only: &[],
        },
        Section {
            title: "On a task's card",
            keys: DETAIL_KEYS,
            only: &[],
        },
    ],
    notes: &[
        (
            "enter",
            "reads the task under the cursor and never starts it; s starts it, \
             from the list or from its card.",
        ),
        (
            "search",
            "/ opens the search line, where every letter types. enter or esc \
             keeps the filter, and the header says it is applied; / then edits \
             it and esc clears it.",
        ),
    ],
};

/// What `?` shows in `tasqx work`'s chooser (D245, D302).
pub(crate) const CHOOSE_HELP: tui::help::Help = tui::help::Help {
    screen: "work",
    sections: &[
        Section {
            title: "Choosing a task",
            keys: CHOOSE_KEYS,
            only: &[],
        },
        Section {
            title: "With a search kept",
            keys: CHOOSE_FILTERED_KEYS,
            only: &[],
        },
        Section {
            title: "In the search",
            keys: SEARCH_KEYS,
            only: &[],
        },
    ],
    notes: &[(
        "enter",
        "launches the agent on the task under the cursor; nothing is read or \
         started before that. While a search is typed, enter only ends the \
         typing.",
    )],
};

// ============================================================================
// Rendering
// ============================================================================

/// Draw the screen. Decides nothing: `App` made every choice, and every colour
/// comes from the theme at the terminal's real depth, through the printed
/// renderers wherever a task is drawn.
pub fn render(app: &App, frame: &mut Frame) {
    let area = frame.area();
    if area.height == 0 || area.width == 0 {
        return;
    }
    let sty = |role: &str| rt_style(app.theme.role(role), &app.caps);
    let surface = tui::Surface::of(&app.theme, &app.caps);
    surface.paint_canvas(frame);
    if tui::too_small(frame, tui::FLOOR, sty("warn"), app.caps.unicode) {
        return;
    }
    if app.help.is_open() {
        let help = if app.choose { &CHOOSE_HELP } else { &HELP };
        tui::help::draw(frame, help, &app.help, &sty, &surface, app.caps.unicode);
        return;
    }
    match app.ls.mode {
        Mode::Detail => draw_detail(app, frame, area),
        Mode::List | Mode::Search => draw_list(app, &sty, &surface, frame, area),
    }

    // The key bar: always the bottom row, always the table for the mode on
    // screen. A bar that said `j/k move` while j was typing into the query
    // would be describing a different screen.
    let foot = Rect {
        y: area.bottom() - 1,
        height: 1,
        ..area
    };
    let mut spans = vec![Span::raw(" ")];
    if let Some(why) = &app.status {
        // Why the last key did nothing, in place of the bar until the next key.
        spans.push(Span::styled(
            render::truncate(
                why,
                (area.width as usize).saturating_sub(1),
                app.caps.unicode,
            ),
            sty("warn"),
        ));
        frame.render_widget(Paragraph::new(Line::from(spans)), foot);
        return;
    }
    // Where the card is, when it is longer than the screen: `tui::key_bar`
    // measures that number first, so the hints give way to it.
    let position = (app.ls.mode == Mode::Detail).then(|| {
        let card = app.card().len();
        (app.ls.scroll, app.detail_rows(), card)
    });
    surface.paint_strip(frame, foot);
    let spans = tui::key_bar(
        keys_for(app),
        area.width,
        position,
        surface.key,
        surface.keys,
        app.caps.unicode,
    );
    frame.render_widget(Paragraph::new(Line::from(spans)), foot);
}

fn draw_list(
    app: &App,
    sty: &dyn Fn(&str) -> ratatui::style::Style,
    surface: &tui::Surface,
    frame: &mut Frame,
    area: Rect,
) {
    let w = area.width as usize;
    let unicode = app.caps.unicode;

    // One line: the name of the screen, the question that was asked (the
    // filter), and then either what the answer holds — `list`'s own summary,
    // non-zero facts only, fitted by dropping from the right (rules 8 and 9)
    // — or the query and how much of the list it kept. The query lives here
    // rather than on a line of its own, so the list does not move when a
    // search opens (the memory browser's lesson).
    let name = if app.choose { "work" } else { "pick" };
    let mut head = vec![
        Span::raw(" "),
        Span::styled(name, sty("header")),
        Span::raw("   "),
    ];
    let lead_w = 1 + name.len() + 3;
    if app.ls.mode == Mode::Search || !app.ls.query.is_empty() {
        // The memory browser's search line too: one function fits both.
        head.extend(tui::search_spans(
            &tui::SearchLine {
                filter: &app.filter,
                query: &app.ls.query,
                searching: app.ls.mode == Mode::Search,
                kept: app.ls.matches.len(),
                total: app.rows.len(),
            },
            w.saturating_sub(lead_w + 1),
            sty("accent"),
            sty("muted"),
            unicode,
        ));
    } else {
        let summary = app.summary_at(w.saturating_sub(lead_w + 1));
        head.extend(tui::painted_line(&summary).spans);
    }
    tui::line_at(frame, area, area.y, area.x, head);

    if app.ls.matches.is_empty() {
        let lines = if app.rows.is_empty() {
            let msg = render::truncate("Nothing to pick.", w.saturating_sub(3), unicode);
            vec![vec![Span::raw("   "), Span::styled(msg, sty("muted"))]]
        } else {
            let n = app.rows.len();
            no_match(
                &app.ls.query,
                app.ls.mode == Mode::Search,
                &format!("{n} {}", if n == 1 { "task" } else { "tasks" }),
                w,
                sty("accent"),
                sty("muted"),
                unicode,
            )
        };
        for (y, line) in (area.y + 2..).zip(lines) {
            tui::line_at(frame, area, y, area.x, line);
        }
        return;
    }

    // A quiet label where `list`'s column headings were: the rows carry no
    // columns to name any more (D312), and the order is the one thing about
    // them the header does not already say. The chooser's label is not
    // quiet: Enter launches an agent there, and the same rows only read in
    // `pick`, so it says so before the key is pressed (D320).
    let (label, label_style) = if app.choose {
        ("CHOOSE A TASK TO LAUNCH", sty("header"))
    } else {
        ("TASKS", sty("table.label"))
    };
    let label = render::truncate(label, w.saturating_sub(2), unicode);
    // A query ranks by how well each task matches, not by urgency.
    let order = if app.ls.query.is_empty() {
        "by urgency"
    } else {
        "by match"
    };
    let gap = w.saturating_sub(2 + render::width(&label) + render::width(order));
    let mut spans = vec![Span::raw(" "), Span::styled(label, label_style)];
    if gap >= 3 {
        spans.push(Span::raw(" ".repeat(gap)));
        spans.push(Span::styled(order, sty("table.label")));
    }
    tui::line_at(frame, area, area.y + 2, area.x, spans);

    // One margin cell at each side, then the shared row. The selected row's
    // extra lines come out of the viewport before it is placed, so a
    // selection at the bottom scrolls far enough to show all of itself.
    let rows = app.list_rows();
    let fit = tui::task_row::Fit {
        width: w.saturating_sub(2),
        ..app.fit()
    };
    let look = tui::task_row::Look::of(&app.theme, &app.caps);
    let top = area.y + 3;
    let bottom = top + rows as u16;
    let (first, _) = app.viewport();
    let mut y = top;
    for (n, &i) in app.ls.matches.iter().enumerate().skip(first) {
        if y >= bottom {
            break;
        }
        let on = n == app.ls.cursor;
        for (line, ground) in tui::task_row::lines(&app.facts[i], on, on, &fit, &look, unicode) {
            if y >= bottom {
                break;
            }
            tui::line_at(frame, area, y, area.x + 1, line.spans);
            let band = Rect {
                y,
                height: 1,
                ..area
            };
            match ground {
                tui::task_row::Ground::Selected => surface.paint_selected(frame, band),
                tui::task_row::Ground::Context => surface.paint_context(frame, band),
                tui::task_row::Ground::Plain => {}
            }
            y += 1;
        }
    }
}

fn draw_detail(app: &App, frame: &mut Frame, area: Rect) {
    let rows = app.detail_rows();
    for (r, line) in app.card().iter().skip(app.ls.scroll).take(rows).enumerate() {
        let mut spans = vec![Span::raw(" ")];
        spans.extend(tui::painted_line(line).spans);
        tui::line_at(frame, area, area.y + r as u16, area.x, spans);
    }
}

#[cfg(test)]
mod tests;
