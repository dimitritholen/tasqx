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
use crate::tui::memo::Memo;
use crate::tui::reader::{Card, Origin};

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
    /// Cursor, query, mode and scroll (the first line of its text the reader
    /// shows); `matches` is in the store's `-urgency` order while there is no
    /// query.
    pub(super) ls: ListState,
    /// The task the reader shows, once the caller has answered for it.
    pub(super) detail: Option<Card>,
    /// Where the reader put themselves in it: what a resize places
    /// `ls.scroll` from.
    pub(super) origin: Origin,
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
    /// rather than reading it.
    pub(super) choose: bool,
    /// `list`'s summary line for one width: it walks every candidate row, and
    /// nothing it is built from changes between two frames (#36).
    pub(super) summary: Memo<usize, String>,
    /// The help screen `?` opens (D302).
    pub(super) help: tui::help::State,
    /// Whether an Enter is the reader's or the keyboard's: asked in the
    /// chooser only (D320).
    pub(super) enter: KeyGate,
    /// Who `s` starts the task as (D236): another holder's claim refuses it.
    pub(super) me: String,
    /// The newest answer read for each task, by UUID: what the strip offers
    /// `s` on. A row's own answer is the list's, which is older.
    pub(super) fresh: std::collections::HashMap<String, Value>,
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
            origin: Origin::default(),
            status: None,
            theme: ctx.theme.clone(),
            caps: ctx.caps,
            time_format: ctx.time_format,
            filter: render::san(filter),
            now,
            choose: false,
            summary: Memo::default(),
            help: tui::help::State::default(),
            enter: KeyGate::new(KeyCode::Enter),
            me: tasqx_core::engine::task::SHELL_HOLDER.to_string(),
            fresh: std::collections::HashMap::new(),
        }
    }

    /// The chooser `tasqx work` opens (D245): Enter answers with the task
    /// under the cursor, and the cursor starts on `preselect` when it is
    /// listed (the UUID of `tasqx next`'s answer).
    pub fn choosing(mut self, preselect: Option<&str>) -> Self {
        self.choose = true;
        self.enter.arm();
        if let Some(id) = preselect {
            self.select(id);
        }
        self
    }

    /// Put the cursor on the task whose UUID is `id`, before any search; says
    /// whether it is listed.
    fn select(&mut self, id: &str) -> bool {
        let at = self.rows.iter().position(|r| r.id == id);
        self.ls.cursor = at.unwrap_or(self.ls.cursor);
        at.is_some()
    }

    /// Open on the task another screen had selected (its number and UUID), or
    /// on the first one when it is not among these, which `said` puts on the
    /// key bar until the next key.
    pub fn coming_from(mut self, (short_id, id): (i64, &str), said: bool) -> Self {
        if !self.select(id) && said && !self.rows.is_empty() {
            self.status = Some(format!("#{short_id} is not in this list"));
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
    /// reader's width and scroll limit follow a resize.
    pub fn observe(&mut self, width: u16, height: u16) {
        self.ls.size = (width, height);
        self.ls.scroll = self.origin.line_in(self.laid_out());
    }

    /// Start as `holder`, the chooser the rows were read for.
    pub fn held_by(mut self, holder: &str) -> Self {
        self.me = holder.to_string();
        self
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

    /// The task the reader needs and does not have: the one under the cursor,
    /// once the reader is open.
    pub fn wanted(&self) -> Option<&Row> {
        if self.ls.mode != Mode::Detail {
            return None;
        }
        let row = self.selected()?;
        self.card().is_none().then_some(row)
    }

    /// The answer the reader shows, when it is the selected task's.
    pub(super) fn card(&self) -> Option<&Card> {
        let id = &self.selected()?.id;
        self.detail.as_ref().filter(|c| c.id == *id)
    }

    /// The `task.get` answer for the task whose UUID is `id`, or the sentence
    /// saying why there is none.
    /// A text read again keeps the reader's share of it, and its end while
    /// they were at the end. Another text is one also when it has as many
    /// lines (task #262).
    pub fn set_detail(&mut self, id: &str, task: Result<Value, String>) {
        if let Ok(task) = &task {
            self.fresh.insert(id.to_string(), task.clone());
        }
        let before = self.laid_out_for(id);
        let card = Card::new(id, task);
        let same = self.detail.as_ref().is_some_and(|c| card.says_what(c));
        self.detail = Some(card);
        let now = self.laid_out();
        if before != now || !same {
            let shown = Origin {
                line: self.ls.scroll,
                laid: before,
            };
            self.origin = shown.moved_to(now);
            self.ls.scroll = self.origin.line;
        }
    }

    /// The selected task turned out to be gone when the screen went to act on
    /// it. It leaves the list, the row that took its place is selected, and a
    /// sentence says what did not happen, so the next key acts on a row the
    /// reader has seen marked.
    pub fn gone(&mut self) {
        let Some(at) = self.ls.selected() else {
            return;
        };
        let what = match (self.ls.mode, self.choose) {
            (_, true) => "launched",
            // `s` on an open task, unless its text itself never came.
            (Mode::Detail, false) if self.wanted().is_some() => "opened",
            _ => "started",
        };
        self.status = Some(gone(self.rows[at].short_id, what));
        self.ls.mode = Mode::List;
        self.detail = None;
        self.drop_row(at);
    }

    /// Take row `at` out of the list, the cursor staying where it is.
    fn drop_row(&mut self, at: usize) {
        self.rows.remove(at);
        self.table.remove(at);
        self.facts.remove(at);
        self.summary.clear();
        let cursor = self.ls.cursor;
        self.ls.rows_replaced(self.rows.len(), |_| None);
        self.ls.matches.clear();
        let rows = &self.rows;
        self.ls
            .refilter(rows.len(), |i, terms| rows[i].score(terms));
        self.ls.cursor = cursor.min(self.ls.matches.len().saturating_sub(1));
    }

    /// Hear a key event before anything acts on it, `waited` being how long
    /// the loop waited for it. Every event, also a release and a key the
    /// screen does not answer: [`KeyGate`] tells a held Enter by them.
    pub fn hear(&mut self, key: &KeyEvent, waited: std::time::Duration) {
        self.enter.hear(key, waited);
    }
}
