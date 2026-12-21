//! What the browser remembers between two draws, and what it asks its loop for.

use jiff::Timestamp;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use serde_json::Value;
use tasqx_core::markdown::TimeFormat;

use super::row::{gone, Row};
use crate::render::{self, TaskRow};
use crate::theme::{Caps, Ctx, Theme};
use crate::tui;
use crate::tui::list::{KeyGate, ListState, Mode};

/// An intent for the caller to carry out. `App` performs nothing itself.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Action {
    /// Start this task and leave the screen: its UUID, and the number the
    /// screen showed for it (D320).
    Start { short_id: i64, id: String },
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
    pub(super) rows: Vec<Row>,
    /// `render::task_row` of each row, measured once: `list`'s cells.
    pub(super) table: Vec<TaskRow>,
    /// What each candidate's row draws, read at `now`; a running clock is
    /// measured again on every frame by [`App::retime`] (D312).
    pub(super) facts: Vec<tui::task_row::Facts>,
    /// The ID and right-edge widths, measured over every candidate rather
    /// than the matches, so a search does not move the titles sideways.
    pub(super) cols: tui::task_row::Columns,
    /// How many projects the candidates span: past one, the selected row's
    /// context names its project (D312).
    pub(super) projects: usize,
    /// Cursor, query, mode and scroll (the first card line the detail view
    /// shows); `matches` is in the store's `-urgency` order while there is no
    /// query.
    pub(super) ls: ListState,
    /// The UUID of the task the card shows, and its `task.get` answer or why
    /// it could not be read.
    pub(super) detail: Option<(String, Result<Value, String>)>,
    /// A sentence for the bottom row in place of the key bar, until the next
    /// key: why a key did nothing (`s` on a task that cannot start).
    pub(super) status: Option<String>,
    pub(super) theme: Theme,
    pub(super) caps: Caps,
    pub(super) time_format: TimeFormat,
    /// The filter the candidates were read with, echoed on the header (rule 8).
    pub(super) filter: String,
    /// The instant every date on this screen is measured against: the rows
    /// the caller read. Only a running clock moves past it, frame by frame
    /// through [`App::retime`].
    pub(super) now: Timestamp,
    /// `tasqx work`'s chooser (D245): Enter picks the task under the cursor
    /// rather than opening its card.
    pub(super) choose: bool,
    /// What a frame would otherwise rebuild on every draw (#36).
    pub(super) memo: Memo,
    /// The help screen `?` opens (D302).
    pub(super) help: tui::help::State,
    /// Whether an Enter is the reader's or the keyboard's: asked in the
    /// chooser only (D320).
    pub(super) enter: KeyGate,
}

/// The painted card for one width, and `list`'s summary line
/// for one width: each was rebuilt on every frame, the card up to four times
/// (the scroll limit, the key table, the position and the draw), and the
/// summary walks every candidate row. Rows, the theme and the screen's
/// instant never change during a session, so the width is the whole key for
/// the summary; `set_detail` empties the card, so another task and a re-read
/// always show. The rows' own facts
/// and columns (D312) do not depend on the width at all, so they are read
/// once in [`App::new`].
#[derive(Default)]
pub(super) struct Memo {
    pub(super) card: tui::memo::Memo<usize, Vec<String>>,
    pub(super) summary: tui::memo::Memo<usize, String>,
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
    /// listed (the UUID of `tasqx next`'s answer).
    pub fn choosing(mut self, preselect: Option<&str>) -> Self {
        self.choose = true;
        self.enter.arm();
        if let Some(i) = preselect.and_then(|id| self.rows.iter().position(|r| r.id == id)) {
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
    pub fn wanted(&self) -> Option<&Row> {
        if self.ls.mode != Mode::Detail {
            return None;
        }
        let row = self.selected()?;
        match &self.detail {
            Some((have, _)) if *have == row.id => None,
            _ => Some(row),
        }
    }

    /// The `task.get` answer for the task whose UUID is `id`, or the sentence saying why there is
    /// none (the task can be gone by the time the key arrives).
    pub fn set_detail(&mut self, id: &str, task: Result<Value, String>) {
        // The error sentence is built from a store message, and it is painted
        // through the same seam as everything else, so it is sanitised too.
        self.detail = Some((id.to_string(), task.map_err(|why| render::san(&why))));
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
}
