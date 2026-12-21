//! The dashboard screen (D58) — what a bare, interactive `tasqx` opens.
//!
//! Split the way `pick` and `settings` are: [`model`] holds the data and the
//! geometry, both pure, and everything here draws or reacts to a key. The
//! terminal stays owned by the parent [`crate::tui`] module — no second
//! lifecycle, which is the invariant that keeps the existing panic hook and
//! `Restore` guard sufficient.
//!
//! **Chrome is composited at screen level, not by the panels.** Each panel
//! writes body text into its own rectangle and nothing else; every rule,
//! corner, tee and vertical is drawn in one pass before any panel runs. That is
//! not an aesthetic preference — it is forced. [`model::layout`] partitions the
//! width with no cells left over, so a column boundary has to be *stolen* from
//! the column on its left, and the glyph at a boundary is a function of BOTH
//! neighbours: the same cell must be `┬` where two panels start, `┤` where only
//! the left column starts one, and `┼` where all three do. A panel holding only
//! its own rectangle cannot know that. Panels drawing their own borders is also
//! what the ladder cannot afford — `Borders::ALL` costs two rows each, where
//! this costs three for the whole screen.

mod charts;
pub mod json;
pub mod model;
pub mod panels;

use std::cell::Cell;
use std::collections::HashMap;

use ratatui::layout::Rect;
use ratatui::style::Style as RtStyle;
use ratatui::symbols;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph};
use ratatui::Frame;

use crate::render;
use crate::theme::{Caps, Theme};
use crate::tui::help::{self, Section};
use crate::tui::{key_bar, rt_style};
pub use crate::tui::{Hint, Key};
use model::{Dashboard, PanelId, Placement, Screen, Sort};

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

/// The burndown windows `w` cycles through, in days.
///
/// Must stay equal to the `dashboard.window` vocabulary in `config::SETTINGS` —
/// a gate asserts it rather than trusting two lists to agree, which is the
/// idiom the `VERBS`/`METHODS` tables already run on.
pub const WINDOW_CHOICES: [(&str, usize); 3] = [("week", 7), ("14d", 14), ("30d", 30)];

/// What the event loop must do next. Everything else the screen handles itself.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Action {
    Quit,
    /// Hand over to `pick`, the task browser (D124), scoped to
    /// [`App::focused_scope`] — the filter DSL tokens for the row the cursor
    /// was on, or empty on a panel with no natural scope.
    Pick(Vec<String>),
    /// Leave the screen and print the working-set table into the scrollback,
    /// scoped the same way as [`Action::Pick`].
    List(Vec<String>),
    /// Re-read the four results and rebuild the model.
    Refresh,
    /// Fetch `task.get` for this short_id and hand it back through
    /// [`App::show_detail`] — the lazy read D58 specified for the focused row
    /// and never made.
    ///
    /// Served inside the event loop like [`Action::Refresh`], not on the way
    /// out like [`Action::Pick`]: the overlay is drawn on the screen it belongs
    /// to, so tearing the terminal down for it would flicker the whole
    /// dashboard to show one card.
    Detail(i64),
    /// Hand over to the notes browser (D241, task #929), and come back here
    /// when it closes, as [`Action::Pick`] does.
    Notes,
}

/// The screen's state. A pure state machine: keys in, intents out, no terminal.
pub struct App {
    dash: Dashboard,
    order: Vec<PanelId>,
    /// The focused panel — never [`PanelId::Slot`]. Focus is always a real
    /// panel, and the *screen* decides whether that means highlighting its own
    /// rectangle or drawing it in the narrow rung's one rectangle (D313).
    /// That is what answers D58's "on a narrow screen a digit places rather
    /// than focuses" without putting one dimension of geometry in here.
    focus: PanelId,
    /// Where the reader is in each panel, as a SELECTABLE-ROW index — never a
    /// body-line index and never a scroll offset.
    ///
    /// It was a scroll offset, and a scroll offset has nothing to point at: the
    /// content moved past the viewport with no row marked, so "where am I" had
    /// no answer on the screen. Rows and not lines because `due_body` puts its
    /// bucket names (`OVERDUE`, `TODAY`, …) and its `…N more` marker in the
    /// same `Vec<Line>` as its tasks, and a cursor that can land on either is a
    /// cursor `Enter` cannot use (D58).
    ///
    /// The offset that used to live here is now DERIVED, in `panels`, from this
    /// index and the viewport — the state machine is still never told the
    /// terminal's height.
    ///
    /// #228.9: the index ALONE is not enough. Auto-refresh (or a manual `r`)
    /// swaps the whole `Dashboard` in `replace`, and a row's INDEX in the new
    /// list is not its identity — a `done` elsewhere removes a row above the
    /// cursor and every index below shifts up one, silently retargeting a
    /// cursor nobody moved. The `short_id` recorded alongside the index is
    /// what `cursor_of` checks first: unchanged, the index is trusted as-is;
    /// moved, the same task is re-found by id; gone, the index is the
    /// fallback `pick.rs`'s query-narrowing already established the pattern
    /// for (keep the same task selected when it can be found at all).
    cursor: HashMap<PanelId, (usize, Option<i64>)>,
    /// What the last draw actually placed, fed back by the event loop.
    ///
    /// Data in, exactly like a key press. Without it Tab has dead stops: on the
    /// XS rung there is no slot AND no Projects/Burndown/Tokens rectangle, so
    /// three of its eight stops would aim at something that cannot be drawn.
    placed: Vec<PanelId>,
    has_slot: bool,
    window: usize,
    /// What the list is ordered by. Sticky across a refresh: `r` and the
    /// auto-refresh rebuild the whole `Dashboard`, and a rebuild that reset the
    /// order would be the screen undoing a keypress.
    sort: Sort,
    auto_refresh: bool,
    /// The help screen `?` opens (D302).
    help: help::State,
    /// The open detail card, or nothing.
    ///
    /// State and not a flag, because the card is a fetch: the loop answers
    /// [`Action::Detail`] by calling `task.get` and handing the result to
    /// [`App::show_detail`]. Modal on the terms `?` established, and checked
    /// beside `help` so the two cannot both be open.
    detail: Option<model::TaskDetail>,
    /// #228.11: how far the detail overlay has scrolled. Every annotation
    /// used to be cut to one line at the frame width and the overlay had no
    /// way to see the rest — the exact fact the overlay exists to answer
    /// ("why is this blocked") usually lives in the tail of an annotation,
    /// past whatever fit. Reset to 0 on every open so a stale scroll position
    /// from a previous task never carries over.
    detail_scroll: usize,
    /// The furthest `detail_scroll` can usefully go, as of the last frame
    /// drawn: without it `j` kept counting past the card's last line, and `k`
    /// then had that many presses to undo before anything moved (D302).
    detail_max: Cell<usize>,
    /// One transient line, shown in the footer instead of the key hints.
    status: String,
    /// Whether the terminal has braille glyphs (D318). Set by the driver,
    /// which is what may look at the environment; the screen assumes it does.
    pub braille: bool,
}

impl App {
    pub fn new(
        dash: Dashboard,
        order: Vec<PanelId>,
        window_days: usize,
        auto_refresh: bool,
    ) -> Self {
        // The list when it is configured, wherever the reader listed it: it
        // is the panel a narrow screen opens on, and the one the screen is
        // for. Otherwise the first panel they named.
        let focus = if order.contains(&PanelId::Tasks) {
            PanelId::Tasks
        } else {
            order.first().copied().unwrap_or(PanelId::Tasks)
        };
        App {
            dash,
            order,
            focus,
            cursor: HashMap::new(),
            placed: Vec::new(),
            has_slot: false,
            window: WINDOW_CHOICES
                .iter()
                .position(|(_, d)| *d == window_days)
                .unwrap_or(0),
            sort: Sort::default(),
            auto_refresh,
            help: help::State::default(),
            detail: None,
            detail_scroll: 0,
            detail_max: Cell::new(usize::MAX),
            status: String::new(),
            braille: true,
        }
    }

    #[cfg(test)]
    pub fn dash(&self) -> &Dashboard {
        &self.dash
    }

    /// The screen this state would draw at this size.
    ///
    /// The one place `model::layout` is called from. Both the renderer and the
    /// event loop need the answer — the loop feeds `placed` back through
    /// [`App::observe`] — and a second call site is a second chance to pass
    /// different arguments, which would tell the state machine about a screen
    /// nobody drew.
    ///
    /// It also owns the demand closure, which needs the focus: a focused
    /// PROJECTS asks for the rows its urgent tasks take.
    pub fn screen(&self, width: u16, height: u16) -> Option<Screen> {
        model::layout(width, height, &self.order, self.focus, &|id| {
            model::demand(&self.dash, id, id == self.focus)
        })
    }

    #[cfg(test)]
    pub fn focus(&self) -> PanelId {
        self.focus
    }

    #[cfg(test)]
    pub fn help_open(&self) -> bool {
        self.help.is_open()
    }

    /// The transient footer line, or empty. Read by the gate that checks every
    /// advertised key does something — for a digit naming an unreachable panel,
    /// this line IS the whole effect.
    #[cfg(test)]
    pub fn status_line(&self) -> &str {
        &self.status
    }

    pub fn auto_refresh(&self) -> bool {
        self.auto_refresh
    }

    pub fn window_days(&self) -> usize {
        WINDOW_CHOICES[self.window].1
    }

    /// Where the reader is in `id`, clamped to the data as it stands NOW.
    ///
    /// Clamped on the way out and not on the way in, because the data can shrink
    /// under a cursor that nobody touched: `replace` swaps the whole `Dashboard`
    /// on every auto-refresh, and a task completed elsewhere shortens a panel.
    /// A stored index is a claim about a list that no longer exists.
    ///
    /// #228.9: identity-preserving, not merely index-preserving. `(idx, id)`
    /// is stored together on every move; here, `idx` is trusted only while it
    /// still points at the SAME task it did when it was recorded. When a
    /// refresh has reordered or shortened the list under it, the same task is
    /// re-found by id anywhere in the new list before falling back to the raw
    /// index — the one case an id search cannot help is the task genuinely
    /// being gone, where the clamped index is the least-wrong answer left.
    pub fn cursor_of(&self, id: PanelId) -> usize {
        let total = self.rows_in(id);
        if total == 0 {
            return 0;
        }
        let Some(&(idx, task_id)) = self.cursor.get(&id) else {
            return 0;
        };
        if let Some(tid) = task_id {
            let still_there = model::row_at(&self.dash, id, idx).is_some_and(|t| t.short_id == tid);
            if still_there {
                return idx.min(total - 1);
            }
            if let Some(found) = (0..total)
                .find(|&i| model::row_at(&self.dash, id, i).is_some_and(|t| t.short_id == tid))
            {
                return found;
            }
        }
        idx.min(total - 1)
    }

    /// Record the cursor at `idx`, keyed on the task actually there — the
    /// write half of the identity check in [`App::cursor_of`].
    fn set_cursor(&mut self, id: PanelId, idx: usize) {
        let task_id = model::row_at(&self.dash, id, idx).map(|t| t.short_id);
        self.cursor.insert(id, (idx, task_id));
    }

    /// The filter DSL tokens for `l`/`p` to carry, taken from the row under
    /// the cursor on the focused panel — empty on a panel with no natural
    /// scope (D58 never gave PROJECTS rows anywhere to send that context, so
    /// `l` printed the whole working set and `p` opened the picker over it
    /// regardless of which project the cursor sat on).
    ///
    /// Only PROJECTS has one today: its rows are projects, and `project:` is
    /// exactly the token both `list` and `pick` already accept on the command
    /// line. The task panels (NEXT, DUE, …) point at one task each, and a
    /// filter naming one task is not what `l`/`p` are for — that stays today's
    /// behaviour, per row_at's own doc comment.
    fn focused_scope(&self) -> Vec<String> {
        if self.focus != PanelId::Projects {
            return Vec::new();
        }
        let Some(row) = self.dash.projects.rows.get(self.cursor_of(self.focus)) else {
            return Vec::new();
        };
        // The "no project" bucket has no name to filter on; leave it unscoped
        // rather than emit a token nothing can match. Through `filter::quote`,
        // never interpolated: a project may be named with spaces (D-shared
        // lesson with `dashboard_screen`'s own `project:` composition).
        match row.name() {
            Some(name) => vec![format!("project:{}", tasqx_core::filter::quote(name))],
            None => Vec::new(),
        }
    }

    /// Open the detail overlay on a card the loop has fetched.
    ///
    /// The state machine asked for it ([`Action::Detail`]) and the loop did the
    /// I/O — the same division `Refresh` runs on, and the reason this module
    /// still touches no backend.
    pub fn show_detail(&mut self, card: model::TaskDetail) {
        self.detail = Some(card);
        self.detail_scroll = 0;
        self.detail_max.set(usize::MAX);
    }

    #[cfg(test)]
    pub fn detail_scroll(&self) -> usize {
        self.detail_scroll
    }

    /// Tell the reader why the card they asked for never opened.
    ///
    /// A row can be gone by the time `⏎` reaches the store — auto-refresh redraws
    /// every five seconds and another terminal can finish the task in between —
    /// so a stale row is expected, not exceptional, and it is a message rather
    /// than the end of the session.
    pub fn say(&mut self, message: impl Into<String>) {
        self.status = message.into();
    }

    #[cfg(test)]
    pub fn detail_open(&self) -> bool {
        self.detail.is_some()
    }

    /// Replace the data after a refresh, keeping focus, slot and cursor.
    ///
    /// A screen that jumped back to the top on every interval would be
    /// unreadable with auto-refresh on.
    pub fn replace(&mut self, dash: Dashboard) {
        self.dash = dash;
    }

    /// Tell the state machine what the last draw placed. Called by the loop
    /// straight after `draw` returns.
    pub fn observe(&mut self, placed: &[PanelId], has_slot: bool) {
        self.placed = placed.to_vec();
        self.has_slot = has_slot;
    }

    /// Whether `id` can be reached right now — either it has its own rectangle,
    /// or it can be drawn in the narrow rung's one rectangle (D313).
    ///
    /// The second half is guarded by `order`, and that is not belt and braces:
    /// the rectangle takes any panel, so "there is one" says nothing about
    /// WHICH panels were configured. Without the guard a digit brought in a
    /// panel `dashboard.panels` left out, overriding it from the keyboard.
    fn reachable(&self, id: PanelId) -> bool {
        self.placed.contains(&id) || (self.has_slot && self.order.contains(&id))
    }

    /// How many rows the cursor can reach in `id` — [`model::row_count`], the
    /// one count of selectable rows.
    ///
    /// It used to be [`model::demand`], the count of body LINES, because the
    /// thing being clamped was a scroll offset and lines are what scrolls. A
    /// cursor is not an offset: DUE's body is twelve lines over eight tasks,
    /// each non-empty bucket spending a row on its name, so a cursor clamped to
    /// twelve walks four rows past its last task onto headings.
    fn rows_in(&self, id: PanelId) -> usize {
        model::row_count(&self.dash, id)
    }

    /// Point focus at `id`.
    ///
    /// One assignment covers both of D58's behaviours: where the panel has its
    /// own rectangle the renderer highlights it, and where it does not the
    /// renderer draws the narrow rung's rectangle as the focused panel — so a
    /// digit genuinely *places*.
    fn aim(&mut self, id: PanelId) {
        self.focus = id;
    }

    pub fn on_key(&mut self, key: KeyEvent) -> Option<Action> {
        // Windows crossterm sends a Release for every Press. Without this
        // filter every `j` scrolls two rows and every `?` toggles help back
        // shut — the bug `pick` and `settings` have each shipped once.
        if key.kind != KeyEventKind::Press {
            return None;
        }
        self.status.clear();

        if key.modifiers.contains(KeyModifiers::CONTROL) {
            // Ctrl-C quits outright, help open or not: it is never "close the
            // overlay". Nothing else takes a modifier — unlike `pick` there is
            // no query line here, so plain printable keys are all commands.
            return match key.code {
                KeyCode::Char('c') => Some(Action::Quit),
                _ => None,
            };
        }

        // The overlay is MODAL, and it says so on its own last line: "any key
        // closes this". It used to be a lie in both directions — only `?`, `q`
        // and `esc` closed it, and every other key fell through and acted on
        // the screen behind it. `2` moved a focus nobody could see, `j` scrolled
        // a hidden panel, `p` opened the picker over the top of the help text,
        // and `l` left the dashboard from behind a modal the reader was still
        // looking at.
        //
        // Ctrl-C is the exception and is handled above: it is never "close the
        // overlay", it is always "close the program".
        //
        // The detail card is modal on exactly those terms, and is checked in
        // the same place so the two can never be open at once.
        if self.help.on_key(&key) {
            return None;
        }
        // #228.11: the detail overlay used to close on ANY key, which made it
        // impossible to scroll: `j` inside it closed the overlay instead of
        // moving down, and every annotation was truncated to one line with no
        // way to see the rest — usually the half of the answer to "why is
        // this blocked" that mattered. Scrolling keys now stay inside the
        // overlay; only esc, `q` and ctrl-c (handled above) leave it.
        if self.detail.is_some() {
            self.detail_scroll = self.detail_scroll.min(self.detail_max.get());
            return match key.code {
                KeyCode::Char('j') | KeyCode::Down => {
                    self.detail_scroll = self
                        .detail_scroll
                        .saturating_add(1)
                        .min(self.detail_max.get());
                    None
                }
                KeyCode::Char('k') | KeyCode::Up => {
                    self.detail_scroll = self.detail_scroll.saturating_sub(1);
                    None
                }
                KeyCode::PageDown => {
                    self.detail_scroll = self
                        .detail_scroll
                        .saturating_add(10)
                        .min(self.detail_max.get());
                    None
                }
                KeyCode::PageUp => {
                    self.detail_scroll = self.detail_scroll.saturating_sub(10);
                    None
                }
                KeyCode::Esc | KeyCode::Char('q') => {
                    self.detail = None;
                    None
                }
                // The help opens over the card, and closing it comes back to
                // the card where it was.
                KeyCode::Char('?') => {
                    self.help.open();
                    None
                }
                _ => None,
            };
        }

        match key.code {
            KeyCode::Char('q') | KeyCode::Esc => Some(Action::Quit),
            KeyCode::Char(c @ '1'..='8') => {
                let id = panel_of_digit(c as u8 - b'0')?;
                if self.reachable(id) {
                    self.aim(id);
                } else if self.order.contains(&id) {
                    self.status = format!("{} does not fit at this size", id.title());
                } else {
                    // A DIFFERENT refusal, and conflating the two sent readers
                    // off resizing a window that was never the problem: this
                    // panel is not in `dashboard.panels`, so no terminal is
                    // ever big enough to bring it back. Name the setting —
                    // it is the only thing that fixes this.
                    self.status = format!("{} is not in dashboard.panels", id.title());
                }
                None
            }
            KeyCode::Tab => {
                self.step(1);
                None
            }
            KeyCode::BackTab => {
                self.step(-1);
                None
            }
            KeyCode::Char('j') | KeyCode::Down => {
                let max = self.rows_in(self.focus).saturating_sub(1);
                let cur = self.cursor_of(self.focus);
                self.set_cursor(self.focus, (cur + 1).min(max));
                None
            }
            KeyCode::Char('k') | KeyCode::Up => {
                // Saturating, not `- 1`: an underflow here panics inside a raw
                // mode alt screen, where the message is wiped before it can be
                // read.
                let cur = self.cursor_of(self.focus);
                self.set_cursor(self.focus, cur.saturating_sub(1));
                None
            }
            KeyCode::Char('g') => {
                self.set_cursor(self.focus, 0);
                None
            }
            KeyCode::Char('G') => {
                let max = self.rows_in(self.focus).saturating_sub(1);
                self.set_cursor(self.focus, max);
                None
            }
            KeyCode::Char('r') => Some(Action::Refresh),
            // #228.10: `R` used to write its confirmation into the SAME
            // transient slot the key legend shares, so the legend — the only
            // always-visible discoverability the screen has — never came
            // back once the reader had used the toggle. The state now lives
            // in its own always-drawn corner (`draw_footer`'s right-aligned
            // cell) instead of displacing the legend.
            KeyCode::Char('R') => {
                self.auto_refresh = !self.auto_refresh;
                None
            }
            // PROJECTS first (#204): `row_at` is a `Task` reader and answers
            // `None` on every PROJECTS row on purpose, which used to fall
            // straight into "has no row to open" — silence from a panel that
            // draws a row cursor and a project plainly under it. D62's scope
            // strip is the fuller answer; until it lands, `⏎` here leaves and
            // prints the working set filtered to the row, the shape `l`
            // already uses unfiltered.
            KeyCode::Enter if self.focus == PanelId::Projects => {
                match model::project_at(&self.dash, self.focus, self.cursor_of(self.focus)) {
                    // `filter::quote` and not a raw `{name}`: a project name
                    // may hold a space or a quote (the same composition
                    // `chart burndown --project` does). The D62 scope strip
                    // is the eventual answer; until it lands `⏎` leaves and
                    // prints the working set filtered to the row (#204).
                    Some(Some(name)) => Some(Action::List(vec![format!(
                        "project:{}",
                        tasqx_core::filter::quote(name)
                    )])),
                    // The "(none)" bucket: a real row, but `project:VALUE`
                    // cannot select "no project", so there is nothing to
                    // filter to either.
                    Some(None) => {
                        self.status = "(none) has no project name to filter by".into();
                        None
                    }
                    None => {
                        self.status = format!("{} has no row to open", self.focus.title());
                        None
                    }
                }
            }
            KeyCode::Enter => {
                match model::row_at(&self.dash, self.focus, self.cursor_of(self.focus)) {
                    Some(t) => Some(Action::Detail(t.short_id)),
                    // Named, not silent. A key that advertises itself in the footer
                    // and then does nothing is this repository's recurring
                    // silent-drop shape, and the digit refusals already answer the
                    // same question the same way.
                    None => {
                        self.status = format!("{} has no row to open", self.focus.title());
                        None
                    }
                }
            }
            KeyCode::Char('p') => Some(Action::Pick(self.focused_scope())),
            KeyCode::Char('N') => Some(Action::Notes),
            KeyCode::Char('l') => Some(Action::List(self.focused_scope())),
            KeyCode::Char('?') => {
                self.help.open();
                None
            }
            // What RECENT was a panel for. Re-sorting is a rebuild of the
            // grouping as well as the rows — under `touched` there is no
            // grouping at all — so it goes through the model rather than
            // shuffling what is already drawn.
            KeyCode::Char('s') => {
                self.sort = self.sort.next();
                self.dash.tasks = model::group_tasks(
                    self.dash
                        .tasks
                        .groups
                        .iter()
                        .flat_map(|g| g.rows.iter().cloned())
                        .collect(),
                    self.dash.now,
                    self.sort,
                );
                self.status = format!("sorted by {}", self.sort.label());
                None
            }
            // The window changes which events are fetched (D59's `from`), so it
            // must re-read. A `w` that only relabelled the axis would lie.
            KeyCode::Char('w') => {
                self.window = (self.window + 1) % WINDOW_CHOICES.len();
                Some(Action::Refresh)
            }
            _ => None,
        }
    }

    /// Walk focus to the next reachable panel, wrapping.
    fn step(&mut self, by: i32) {
        let reachable: Vec<PanelId> = self
            .order
            .iter()
            .copied()
            .filter(|id| self.reachable(*id))
            .collect();
        if reachable.is_empty() {
            return;
        }
        let at = reachable
            .iter()
            .position(|id| *id == self.focus)
            .unwrap_or(0);
        let n = reachable.len() as i32;
        let next = ((at as i32 + by).rem_euclid(n)) as usize;
        self.aim(reachable[next]);
    }
}

fn panel_of_digit(d: u8) -> Option<PanelId> {
    [
        PanelId::Tasks,
        PanelId::Projects,
        PanelId::Burndown,
        PanelId::Pulse,
        PanelId::Effort,
        PanelId::Tokens,
        PanelId::Activity,
    ]
    .into_iter()
    .find(|p| p.digit() == Some(d))
}

// ============================================================================
// Chrome
// ============================================================================

const UP: u8 = 1;
const DOWN: u8 = 2;
const LEFT: u8 = 4;
const RIGHT: u8 = 8;

/// The box-drawing character for a set of connections, or its ASCII stand-in.
///
/// The ASCII branch is not a nicety: box-drawing bytes on a legacy Windows
/// console are mojibake, and mojibake in a grid misaligns every column to its
/// right. Same signal source (`caps.unicode`) the rest of the CLI degrades on.
fn glyph(b: u8, unicode: bool) -> char {
    if !unicode {
        return match b {
            0 => ' ',
            b if b & (UP | DOWN) == 0 => '-',
            b if b & (LEFT | RIGHT) == 0 => '|',
            _ => '+',
        };
    }
    match b {
        0 => ' ',
        b if b == RIGHT | DOWN => '┌',
        b if b == LEFT | DOWN => '┐',
        b if b == RIGHT | UP => '└',
        b if b == LEFT | UP => '┘',
        b if b == UP | DOWN | RIGHT => '├',
        b if b == UP | DOWN | LEFT => '┤',
        b if b == LEFT | RIGHT | DOWN => '┬',
        b if b == LEFT | RIGHT | UP => '┴',
        b if b == LEFT | RIGHT | UP | DOWN => '┼',
        b if b & (UP | DOWN) == 0 => '─',
        _ => '│',
    }
}

/// The x of the rule cell left of a panel: the frame's left edge for a panel
/// at column 0, otherwise the seam the panel to its left ends on.
fn left_chrome(p: &Placement) -> u16 {
    p.x.saturating_sub(1)
}

/// Where a panel may actually write: its body rect, inset past the chrome the
/// screen owns on either side.
///
/// A panel at column 0 loses two cells (the frame's left edge and its own
/// right seam); every other panel loses one, because its left seam belongs to
/// the panel before it.
pub(crate) fn interior(p: &Placement) -> Rect {
    let (x, y, w, h) = p.body();
    let left = u16::from(x == 0);
    Rect::new(x + left, y, w.saturating_sub(left + 1), h)
}

/// `──4─ BLOCKED ` — the label that sits in a panel's rule.
///
/// Focus is a glyph swap in a cell that exists either way, plus `accent` on the
/// label. Not a background: `theme::Style` has no `bg` field, so `rt_style` can
/// never produce one, and a focus ring drawn in colour alone would vanish under
/// `NO_COLOR`.
fn rule_label(id: PanelId, focused: bool, unicode: bool) -> String {
    let dash = if unicode { '─' } else { '-' };
    let mark = if focused {
        if unicode {
            '▸'
        } else {
            '>'
        }
    } else {
        ' '
    };
    let n = id
        .digit()
        .map(|d| d.to_string())
        .unwrap_or_else(|| "*".to_string());
    format!("{dash}{dash}{n}{dash}{mark}{} ", id.title())
}

/// The list's order and the refresh state, for the right end of its rule:
/// the longest spelling that fits `room`, or nothing (D313).
///
/// On the rule and not in the footer, because both describe the list, and a
/// footer badge was the first thing a narrow strip dropped.
pub(crate) fn list_cues(sort: model::Sort, auto: bool, room: usize, unicode: bool) -> String {
    let mid = if unicode { " · " } else { " - " };
    let refresh = if auto {
        "auto-refresh on"
    } else {
        "auto-refresh off"
    };
    let short = if auto { "auto" } else { "manual" };
    let sort = sort.label();
    [
        format!(" by {sort}{mid}{refresh} "),
        format!(" {sort}{mid}{short} "),
        format!(" {sort} "),
    ]
    .into_iter()
    .find(|c| render::width(c) <= room)
    .unwrap_or_default()
}

/// What the narrow rung's closing rule says: where the list is, and the
/// number that brings in each panel not on screen (D313).
///
/// Whole units, dropped from the end when the rule is too short for them, the
/// way the key strip drops hints. `rich` spells PROJECTS as the busiest
/// project's totals, which is the summary an 80-column screen has room for.
pub(crate) fn narrow_cues(
    app: &App,
    list: ratatui::layout::Size,
    room: usize,
    unicode: bool,
) -> Vec<String> {
    let dash = if unicode { "–" } else { "-" };
    let mut units: Vec<String> = Vec::new();
    let has = |id: PanelId| app.order.contains(&id) && app.focus != id;
    if app.focus == PanelId::Tasks && app.dash.tasks.total > 0 {
        let (first, last) = panels::tasks_range(
            &app.dash,
            list.width,
            list.height,
            app.cursor_of(PanelId::Tasks),
        );
        units.push(format!("{first}{dash}{last} of {}", app.dash.tasks.total));
    }
    if has(PanelId::Tasks) {
        units.push("[1] tasks".to_string());
    }
    // Where `[2]`'s unit sits, so a summary too long to share the rule with the
    // metric shortcut can give way to the short cue below.
    let mut summary: Option<usize> = None;
    if has(PanelId::Projects) {
        let busiest = app.dash.projects.rows.iter().find(|r| r.open > 0);
        let rich = busiest.map(|r| {
            let mut s = format!("[2] {}  {} open", r.name().unwrap_or("(none)"), r.open);
            if r.overdue > 0 {
                s.push_str(&format!("  {} overdue", r.overdue));
            }
            if r.est_secs > 0 {
                s.push_str(&format!(
                    "  {} estimated",
                    tasqx_core::markdown::dur_compact(r.est_secs)
                ));
            }
            s
        });
        match rich {
            // From a 72-column frame: the rule less its two corners.
            Some(r) if room >= 70 => {
                summary = Some(units.len());
                units.push(r);
            }
            _ => units.push("[2] projects".to_string()),
        }
    }
    let metrics: Vec<u8> = model::METRICS
        .iter()
        .chain(&[PanelId::Activity])
        .filter(|id| has(**id))
        .filter_map(|id| id.digit())
        .collect();
    match metrics.as_slice() {
        [] => {}
        [one] => {
            let id = panel_of_digit(*one).expect("a metric has a digit");
            units.push(format!("[{one}] {}", id.title().to_lowercase()));
        }
        // A run of digits is a range; a gap in it is listed, so the rule never
        // offers the digit of a panel the configuration left out.
        [first, .., last] if usize::from(last - first) + 1 == metrics.len() => {
            units.push(format!("[{first}{dash}{last}] metrics"))
        }
        digits => {
            let list: Vec<String> = digits.iter().map(u8::to_string).collect();
            units.push(format!("[{}] metrics", list.join(",")));
        }
    }
    // Two cells of rule before each unit and one after the last.
    let cost = |us: &[String]| us.iter().map(|u| render::width(u) + 4).sum::<usize>();
    if let Some(i) = summary {
        if cost(&units) > room {
            units[i] = "[2] projects".to_string();
        }
    }
    let mut used = 0usize;
    units
        .into_iter()
        .take_while(|u| {
            used += render::width(u) + 4;
            used <= room
        })
        .collect()
}

/// Draw every rule, corner, tee and vertical in one pass.
fn draw_chrome(screen: &Screen, app: &App, theme: &Theme, caps: &Caps, frame: &mut Frame) {
    let area = frame.area();
    let (w, h) = (area.width, area.height);
    let mut grid: HashMap<(u16, u16), u8> = HashMap::new();
    let mut mark = |x: u16, y: u16, bits: u8| {
        *grid.entry((x, y)).or_insert(0) |= bits;
    };

    // Horizontal: the top rule, every panel's title rule, the closing rule.
    let horiz = |y: u16, x0: u16, x1: u16, m: &mut dyn FnMut(u16, u16, u8)| {
        for x in x0..=x1 {
            let mut bits = 0;
            if x > x0 {
                bits |= LEFT;
            }
            if x < x1 {
                bits |= RIGHT;
            }
            m(x, y, bits);
        }
    };
    horiz(0, 0, w - 1, &mut mark);
    horiz(screen.rule_y, 0, w - 1, &mut mark);
    for p in &screen.panels {
        horiz(p.y, left_chrome(p), p.x + p.w - 1, &mut mark);
    }

    let vert = |x: u16, y0: u16, y1: u16, m: &mut dyn FnMut(u16, u16, u8)| {
        for y in y0..=y1 {
            let mut bits = 0;
            if y > y0 {
                bits |= UP;
            }
            if y < y1 {
                bits |= DOWN;
            }
            m(x, y, bits);
        }
    };
    // The frame's edges over the whole height; a seam from its panel's rule
    // down to the rule under it — the next band's, or the closing rule when
    // nothing starts there, so a seam never ends in the air.
    vert(0, 0, screen.rule_y, &mut mark);
    vert(w - 1, 0, screen.rule_y, &mut mark);
    for p in &screen.panels {
        let x = p.x + p.w - 1;
        if x >= w - 1 {
            continue;
        }
        let below = p.y + p.h;
        let y1 = if screen.panels.iter().any(|q| q.y == below) {
            below
        } else {
            screen.rule_y
        };
        vert(x, p.y, y1, &mut mark);
    }

    // The rules recede into the frame grey, so the titles in them read
    // (task #153); the cues on a rule stay in the muted words.
    let muted = rt_style(theme.role("muted"), caps);
    let frame_style = rt_style(theme.role("card.frame"), caps);
    for ((x, y), bits) in grid {
        if x >= w || y >= h {
            continue;
        }
        let ch = glyph(bits, caps.unicode);
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(ch.to_string(), frame_style))),
            Rect::new(x, y, 1, 1),
        );
    }

    // The labels go on top of the rules they interrupt.
    // Every title in the accent, so the panels read as named places; focus is
    // the `▸` and the bold, which survive NO_COLOR. The bold goes through the
    // theme, which drops it where a depth would draw it under 4.5:1.
    let accent = rt_style(theme.role("accent"), caps);
    let focus = rt_style(theme.role("accent").bold(), caps);
    for p in &screen.panels {
        let id = if p.id == PanelId::Slot {
            app.focus
        } else {
            p.id
        };
        let focused = id == app.focus;
        let label = rule_label(id, focused, caps.unicode);
        let x0 = left_chrome(p) + 1;
        let avail = (p.x + p.w).saturating_sub(x0 + 1);
        let cut = render::truncate(&label, avail as usize, caps.unicode);
        let used = render::width(&cut) as u16;
        let style = if focused { focus } else { accent };
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(cut, style))),
            Rect::new(x0, p.y, avail, 1),
        );
        if id == PanelId::Tasks {
            // Two cells of rule stay on either side of the cues.
            let room = avail.saturating_sub(used + 4);
            let cues = list_cues(app.sort, app.auto_refresh, room as usize, caps.unicode);
            let cw = render::width(&cues) as u16;
            if cw > 0 {
                frame.render_widget(
                    Paragraph::new(Line::from(Span::styled(cues, muted))),
                    Rect::new(x0 + avail - cw - 2, p.y, cw, 1),
                );
            }
        }
    }

    if screen.rung == model::Rung::Narrow {
        let list = screen
            .placement(PanelId::Slot)
            .map(|p| interior(p).as_size())
            .unwrap_or_default();
        let room = w.saturating_sub(2) as usize;
        let mut x = 1u16;
        for unit in narrow_cues(app, list, room, caps.unicode) {
            x += 2;
            let mut spans = Vec::new();
            // The number in the key colour, so the eye finds what to press.
            match unit.split_once("] ") {
                Some((key, rest)) if unit.starts_with('[') => {
                    spans.push(Span::styled(" [".to_string(), muted));
                    spans.push(Span::styled(key[1..].to_string(), accent));
                    spans.push(Span::styled(format!("] {rest} "), muted));
                }
                _ => spans.push(Span::styled(format!(" {unit} "), muted)),
            }
            let uw = render::width(&unit) as u16 + 2;
            frame.render_widget(
                Paragraph::new(Line::from(spans)),
                Rect::new(x, screen.rule_y, uw, 1),
            );
            x += uw;
        }
    }
}

// ============================================================================
// Render
// ============================================================================

/// The message drawn instead of a blank frame when a resize lands below
/// [`model::MIN_WIDTH`]/[`model::MIN_HEIGHT`] (#201).
///
/// Says the same three things `dashboard_screen::dashboard_refusal`'s startup
/// sentence does — this terminal, the floor it needs, what fixes it — kept to
/// the short lines every screen draws under `tui::FLOOR` rather than that
/// sentence's full prose: unlike the startup
/// refusal, which owns a whole (wide enough) terminal before anything is
/// drawn, this can be reached at any width down to the smallest a resize can
/// produce, and "press q to close" replaces "run `tasqx list`" — there is no
/// shell to run a command from inside the alternate screen, but there is a
/// key that leaves it.
fn draw_too_small(theme: &Theme, caps: &Caps, frame: &mut Frame) {
    use model::{MIN_HEIGHT, MIN_WIDTH};
    let warn = rt_style(theme.role("warn"), caps);
    crate::tui::draw_too_small(frame, (MIN_WIDTH, MIN_HEIGHT), warn, caps.unicode);
}

/// Draw the whole screen.
pub fn render(app: &App, theme: &Theme, caps: &Caps, frame: &mut Frame) {
    let area = frame.area();
    crate::tui::Surface::of(theme, caps).paint_canvas(frame);
    let Some(screen) = app.screen(area.width, area.height) else {
        // NOT unreachable (#201): the caller only refuses a terminal this
        // small on the FIRST frame. A SIGWINCH below the floor after the
        // alternate screen is already entered lands here on every later one,
        // and an empty frame with the keyboard still live reads as a hang —
        // `q`/`esc`/`ctrl-c` are the only keys `run_dashboard`'s event loop
        // answers to at this size, which is what the message says.
        draw_too_small(theme, caps, frame);
        return;
    };
    // The help takes the whole frame, so nothing behind it competes (D302).
    if app.help.is_open() {
        let sty = |role: &str| rt_style(theme.role(role), caps);
        help::draw(
            frame,
            &HELP,
            &app.help,
            &sty,
            &crate::tui::Surface::of(theme, caps),
            caps.unicode,
        );
        return;
    }
    draw_chrome(&screen, app, theme, caps, frame);
    for p in &screen.panels {
        draw_panel(p, app, theme, caps, frame);
    }
    draw_status(&screen, app, theme, caps, frame);
    draw_footer(&screen, app, theme, caps, frame);
    if let Some(card) = &app.detail {
        // Everything above the strip: the card's keys live on the strip
        // (`DETAIL_KEYS`), so a tall card must never draw over it (D302).
        let above = Rect {
            height: screen.footer_y.min(area.height),
            ..area
        };
        let max = draw_detail(card, app.detail_scroll, above, theme, caps, frame);
        app.detail_max.set(max);
    }
}

/// Draw one panel's body, and nothing else.
///
/// `pub(crate)` and separate from the loop on purpose: the containment test
/// draws a single panel into a blank buffer and asserts nothing landed outside
/// its interior, which is impossible if this is inlined.
pub(crate) fn draw_panel(p: &Placement, app: &App, theme: &Theme, caps: &Caps, frame: &mut Frame) {
    let id = if p.id == PanelId::Slot {
        app.focus
    } else {
        p.id
    };
    let inner = interior(p);
    if inner.width == 0 || inner.height == 0 {
        return;
    }
    let lines = panels::body(
        id,
        &app.dash,
        inner.as_size(),
        panels::Cursor {
            row: app.cursor_of(id),
            // The rule already says which panel the keys act on; the glyph says
            // which ROW. Drawn in eight panels at once it would say neither.
            shown: id == app.focus,
        },
        theme,
        caps,
        app.braille,
    );
    frame.render_widget(Paragraph::new(lines), inner);
}

fn draw_status(screen: &Screen, app: &App, theme: &Theme, caps: &Caps, frame: &mut Frame) {
    let width = screen.status.w;
    if width < 4 {
        return;
    }
    let spans = panels::status_line(&app.dash.status, width - 2, theme, caps);
    frame.render_widget(
        Paragraph::new(Line::from(spans)),
        Rect::new(1, 0, width - 2, 1),
    );
}

fn draw_footer(screen: &Screen, app: &App, theme: &Theme, caps: &Caps, frame: &mut Frame) {
    let width = screen.status.w;
    let surface = crate::tui::Surface::of(theme, caps);
    surface.paint_strip(frame, Rect::new(0, screen.footer_y, width, 1));
    let (muted, accent) = (surface.keys, surface.key);
    let text = if app.status.is_empty() {
        None
    } else {
        Some(app.status.as_str())
    };
    // #228.10: auto-refresh's state is drawn every frame, in its own cell —
    // never inside `app.status`, the slot a stale detail-card or
    // digit-refusal message also borrows. `R`'s confirmation used to
    // overwrite the whole legend and then nothing ever cleared it, because
    // nothing after the keypress happens to press another key. A badge that
    // is simply always current cannot go stale. It sits on the list's rule
    // (D313, `list_cues`), and here only while no list is on screen.
    let list_shown = screen
        .panels
        .iter()
        .any(|p| p.id == PanelId::Tasks || (p.id == PanelId::Slot && app.focus == PanelId::Tasks));
    let badge = if app.auto_refresh() {
        "auto-refresh on"
    } else {
        "auto-refresh off"
    };
    let badge_w = render::width(badge) as u16;
    if let Some(t) = text {
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                render::truncate(t, width as usize, caps.unicode),
                accent,
            ))),
            Rect::new(1, screen.footer_y, width.saturating_sub(1), 1),
        );
        return;
    }
    // The strip names the keys of what is in front: the card's own while a
    // card is open, so it never offers a dashboard key the card swallows.
    let table = if app.detail.is_some() {
        DETAIL_KEYS
    } else {
        KEYS
    };
    // The badge never competes with a key hint for room: the strip gets the
    // FULL width first and the badge only claims whatever is left over. A
    // narrow strip keeps every hint it already fit and simply goes without
    // the badge, rather than the badge silently displacing one.
    let mut spans = key_bar(table, width, None, accent, muted, caps.unicode);
    if app.detail.is_none() && !list_shown {
        let leftover = width.saturating_sub(spans_width(&spans));
        if leftover >= badge_w + 2 {
            let pad = leftover - badge_w;
            spans.push(Span::styled(" ".repeat(pad as usize), muted));
            spans.push(Span::styled(badge, muted));
        }
    }
    frame.render_widget(
        Paragraph::new(Line::from(spans)),
        Rect::new(0, screen.footer_y, width, 1),
    );
}

/// Total display width of a row of spans, for the badge's right-alignment.
fn spans_width(spans: &[Span<'_>]) -> u16 {
    spans
        .iter()
        .map(|s| render::width(s.content.as_ref()) as u16)
        .sum()
}

/// #228.11: `draw_overlay` with a scroll offset, for the detail card, whose
/// annotations can run past the screen. The `?` help no longer draws as an
/// overlay at all (D302: `tui::help` takes the frame and scrolls itself), so
/// this stays a thin wrapper rather than a second implementation.
fn draw_overlay_scrolled(
    lines: Vec<Line>,
    scroll: usize,
    area: Rect,
    theme: &Theme,
    caps: &Caps,
    frame: &mut Frame,
) -> usize {
    let visible = area.height.saturating_sub(2) as usize;
    if lines.len() <= visible || visible == 0 {
        draw_overlay(lines, area, theme, caps, frame);
        return 0;
    }
    let max_scroll = lines.len() - visible;
    let offset = scroll.min(max_scroll);
    let window: Vec<Line> = lines.into_iter().skip(offset).take(visible).collect();
    draw_overlay(window, area, theme, caps, frame);
    max_scroll
}

/// Draw `lines` as a centred, bordered box over `area`.
fn draw_overlay(lines: Vec<Line>, area: Rect, theme: &Theme, caps: &Caps, frame: &mut Frame) {
    let muted = rt_style(theme.role("muted"), caps);
    // Wide enough for the longest line it actually holds. A fixed width cut
    // `focus a panel (or place it in the analytics slot)` mid-word at EVERY
    // terminal size, so no window ever revealed the tail.
    let widest = lines
        .iter()
        .map(|l| render::width(&l.to_string()))
        .max()
        .unwrap_or(0) as u16;
    let w = (widest + 4).min(area.width);
    let h = (lines.len() as u16 + 2).min(area.height);
    let x = (area.width - w) / 2;
    let y = (area.height.saturating_sub(h)) / 2;
    let rect = Rect::new(x, y, w, h);
    frame.render_widget(ratatui::widgets::Clear, rect);
    // `Clear` resets the cells to the terminal's own ground; the box is
    // drawn on the theme's (D301).
    crate::tui::Surface::of(theme, caps).paint_canvas_at(frame, rect);
    // A BORDER, not just a cleared rectangle. Without one the overlay reads as
    // the dashboard having come apart: the panels around it keep their rules,
    // and the blank region in the middle looks like damage rather than like
    // something drawn on top.
    let set = if caps.unicode {
        symbols::border::PLAIN
    } else {
        symbols::border::Set {
            top_left: "+",
            top_right: "+",
            bottom_left: "+",
            bottom_right: "+",
            vertical_left: "|",
            vertical_right: "|",
            horizontal_top: "-",
            horizontal_bottom: "-",
        }
    };
    let block = Block::bordered().border_set(set).border_style(muted);
    let inner = block.inner(rect).width as usize;
    // Cut to the box, not clipped by it: a card holds an annotation body
    // nobody wrote to fit, and ratatui's own clip would lose the ellipsis
    // that says something was cut.
    let body: Vec<Line> = lines
        .iter()
        .map(|l| Line::raw(render::truncate(&l.to_string(), inner, caps.unicode)))
        .collect();
    frame.render_widget(Paragraph::new(body).block(block), rect);
}

/// The detail overlay: one `task.get`, and the `depends_on` that is the only
/// answer BLOCKED has ever been able to give. Returns how far it can scroll.
fn draw_detail(
    card: &model::TaskDetail,
    scroll: usize,
    area: Rect,
    theme: &Theme,
    caps: &Caps,
    frame: &mut Frame,
) -> usize {
    let accent = rt_style(theme.role("accent"), caps);
    let muted = rt_style(theme.role("muted"), caps);
    let header = rt_style(theme.role("header"), caps);
    let danger = rt_style(theme.role("danger"), caps);
    let plain = RtStyle::default();
    let dash = "—";

    // The running marker is NOW's, reused rather than invented: one glyph means
    // "the timer is on this" everywhere on the screen.
    let running = if card.active_since.is_some() {
        if caps.unicode {
            "▶ "
        } else {
            "> "
        }
    } else {
        ""
    };
    let mut lines = vec![Line::from(vec![
        Span::styled(
            running.to_string(),
            rt_style(theme.role("timer.active"), caps),
        ),
        Span::styled(format!("#{} ", card.short_id), accent),
        Span::styled(card.title().to_string(), header),
    ])];

    let mut facts = vec![
        card.project().unwrap_or(dash).to_string(),
        card.status.as_str().to_string(),
    ];
    if let Some(p) = card.priority {
        facts.push(p.as_str().to_string());
    }
    facts.push(format!("urgency {:.1}", card.urgency));
    lines.push(Line::from(Span::styled(
        format!("  {}", facts.join(" · ")),
        muted,
    )));

    // The reason this overlay exists. It is drawn before the dates, and in
    // `danger`, because a reader who pressed ⏎ on a BLOCKED row asked exactly
    // one question.
    // D145: blocked is exactly `unmet_blockers` non-empty, so a satisfied
    // edge draws nothing. `blocked` with that list empty is an older daemon
    // that does not send it; `show`'s blocked row falls back to `depends_on`
    // the same way (render.rs).
    let blockers = if !card.unmet_blockers().is_empty() {
        card.unmet_blockers()
    } else if card.blocked {
        card.depends_on()
    } else {
        &[]
    };
    if !blockers.is_empty() {
        let ids: Vec<String> = blockers.iter().map(|n| format!("#{n}")).collect();
        lines.push(Line::from(vec![
            Span::styled("  blocked by ".to_string(), danger),
            Span::styled(ids.join(" "), accent),
        ]));
    } else if card.blocked {
        // `blocked` and no edges at all is not a contradiction to hide: D11
        // computes it, and a reader looking at a BLOCKED row deserves to be
        // told the panel and the task disagree rather than shown a card with
        // a gap.
        lines.push(Line::from(Span::styled(
            "  blocked, with no dependency recorded".to_string(),
            danger,
        )));
    }

    let when = |t: Option<jiff::Timestamp>| {
        t.map(|t| t.to_zoned(jiff::tz::TimeZone::UTC).date().to_string())
            .unwrap_or_else(|| dash.to_string())
    };
    lines.push(Line::from(Span::styled(
        format!(
            "  due {}   scheduled {}   wait {}",
            when(card.due),
            when(card.scheduled),
            when(card.wait)
        ),
        muted,
    )));
    let est = card
        .estimate_secs
        .map(tasqx_core::markdown::dur_compact)
        .unwrap_or_else(|| dash.to_string());
    lines.push(Line::from(Span::styled(
        format!(
            "  est {est}   tracked {}",
            tasqx_core::markdown::dur_compact(card.tracked_secs)
        ),
        muted,
    )));
    // `completed` where there is one, `modified` where there is not: a closed
    // task's last edit is rarely the fact anybody wants, and an open task has no
    // completion date to show. Both are on the card because both are on
    // `task.get`, and a field fetched and never drawn is a field the reader was
    // told nothing about.
    let last = match card.completed {
        Some(t) => format!("completed {}", when(Some(t))),
        None => format!("modified {}", when(Some(card.modified))),
    };
    lines.push(Line::from(Span::styled(
        format!("  created {}   {last}", when(Some(card.created))),
        muted,
    )));
    if let Some(r) = card.recurrence() {
        lines.push(Line::from(Span::styled(format!("  repeats {r}"), muted)));
    }
    if !card.tags().is_empty() {
        lines.push(Line::from(vec![
            Span::styled("  tags ".to_string(), muted),
            Span::styled(card.tags().join("  "), plain),
        ]));
    }

    // Newest last, which is the order they were written and the order every
    // other surface in this program prints them.
    //
    // #228.11: every annotation used to be ONE `Line`, cut at the frame width
    // with `…` — and the answer to "why is this blocked" usually lives in the
    // half of the sentence that got cut. Wrapped instead: `body_width` is
    // chosen before `draw_overlay` ever sees these lines (it sizes the box
    // to the widest line it is HANDED, not the other way around), so the
    // wrap width has to be picked here, from the same `area` the box will
    // eventually fit inside.
    if !card.annotations().is_empty() {
        lines.push(Line::from(Span::styled(String::new(), muted)));
        let body_width = detail_wrap_width(area.width);
        for n in card.annotations() {
            let stamp = n
                .created
                .map(|t| t.to_zoned(jiff::tz::TimeZone::UTC).date().to_string())
                .unwrap_or_else(|| dash.to_string());
            let prefix = format!("  {stamp}  ");
            let indent = " ".repeat(render::width(&prefix));
            let wrapped = wrap_text(&n.body, body_width.saturating_sub(render::width(&prefix)));
            let mut rows = wrapped.into_iter();
            if let Some(first) = rows.next() {
                lines.push(Line::from(vec![
                    Span::styled(prefix.clone(), muted),
                    Span::styled(first, plain),
                ]));
            } else {
                // An empty body still gets its stamp, rather than vanishing.
                lines.push(Line::from(Span::styled(prefix.clone(), muted)));
            }
            for cont in rows {
                lines.push(Line::from(vec![
                    Span::raw(indent.clone()),
                    Span::styled(cont, plain),
                ]));
            }
        }
    }

    draw_overlay_scrolled(lines, scroll, area, theme, caps, frame)
}

/// The width annotation bodies wrap to, given the terminal's actual width —
/// generous enough to read comfortably, capped so a wide terminal does not
/// stretch the overlay edge to edge.
fn detail_wrap_width(area_width: u16) -> usize {
    (area_width.saturating_sub(6) as usize).clamp(20, 76)
}

/// Word-wrap `text` to `width` columns. A word longer than `width` on its own
/// is kept whole rather than sliced mid-word — an overlong URL or id reads
/// better spilling past the frame edge than butchered into fragments.
fn wrap_text(text: &str, width: usize) -> Vec<String> {
    if width == 0 {
        return vec![text.to_string()];
    }
    let mut lines = Vec::new();
    let mut cur = String::new();
    for word in text.split_whitespace() {
        let extra = if cur.is_empty() { 0 } else { 1 };
        if !cur.is_empty() && render::width(&cur) + extra + render::width(word) > width {
            lines.push(std::mem::take(&mut cur));
        }
        if !cur.is_empty() {
            cur.push(' ');
        }
        cur.push_str(word);
    }
    if !cur.is_empty() || lines.is_empty() {
        lines.push(cur);
    }
    lines
}

/// Ctrl-C, on the dashboard and on its card alike: one entry, so the help
/// lists it once.
const CTRL_C: Key = Key {
    keys: "ctrl-c",
    // Not "always": `p` opens `crate::tui::pick`, and there ctrl-c is
    // that screen's own cancel key (same as Esc, and load-bearing —
    // `pick::App`'s tests pin it as "leaves even with a query in
    // progress"), so it backs out of the picker rather than quitting
    // the dashboard underneath it (#229 item 10).
    // In `pick` (D124) ctrl-c goes back here, like `q`; Esc there clears a
    // search first and on the card goes back to the list, so it is not
    // the key to name.
    help: "close (inside pick, go back to the dashboard)",
    footer: None,
};

/// Every binding, once. The strip and the help screen both draw from this,
/// and a gate asserts it agrees with `on_key` — the docs-drift idiom, applied
/// inside the TUI.
pub const KEYS: &[Key] = &[
    Key {
        keys: "1-7",
        help: "focus a panel (on a narrow window, show it in the list's place)",
        // No strip hint (D313): a fixed `1-7` offers digits the configuration
        // may leave out. Each panel's title carries its own number, and a
        // narrow window's closing rule names the ones that work.
        footer: None,
    },
    Key {
        keys: "s",
        help: "cycle the list order: urgency, due, touched",
        footer: Some(Hint {
            keys: "s",
            word: "sort",
            rank: 12,
        }),
    },
    Key {
        keys: "tab / S-tab",
        help: "next / previous panel",
        footer: Some(Hint {
            keys: "tab",
            word: "cycle",
            rank: 5,
        }),
    },
    Key {
        keys: "j / k / down / up",
        help: "move the cursor in the focused panel",
        footer: Some(Hint {
            keys: "j/k",
            word: "move",
            rank: 6,
        }),
    },
    Key {
        keys: "g / G",
        help: "cursor to the first / last row",
        footer: Some(Hint {
            keys: "g/G",
            word: "ends",
            rank: 10,
        }),
    },
    Key {
        keys: "r",
        help: "refresh now",
        footer: Some(Hint {
            keys: "r",
            word: "refresh",
            rank: 7,
        }),
    },
    Key {
        keys: "R",
        help: "toggle auto-refresh",
        footer: Some(Hint {
            keys: "R",
            word: "auto",
            rank: 11,
        }),
    },
    Key {
        keys: "w",
        help: "cycle the days the charts cover",
        footer: Some(Hint {
            keys: "w",
            word: "window",
            rank: 9,
        }),
    },
    Key {
        keys: "enter",
        help: "open the row under the cursor",
        footer: Some(Hint {
            keys: "enter",
            word: "open",
            rank: 3,
        }),
    },
    Key {
        keys: "p",
        // `pick` is the task browser now (D124): Enter there reads a task and
        // `s` starts it. The old "pick a task and start it" described the
        // chooser, where Enter started.
        help: "browse the tasks: enter reads one, s starts it",
        footer: Some(Hint {
            keys: "p",
            word: "pick",
            rank: 2,
        }),
    },
    Key {
        keys: "N",
        help: "browse your notes: a archives, t and m promote, x removes",
        footer: Some(Hint {
            keys: "N",
            word: "notes",
            rank: 13,
        }),
    },
    Key {
        keys: "l",
        help: "leave and print the task list",
        footer: Some(Hint {
            keys: "l",
            word: "list",
            rank: 8,
        }),
    },
    Key {
        keys: "?",
        help: help::HELP_KEY.help,
        footer: Some(Hint {
            keys: "?",
            word: "keys",
            rank: 0,
        }),
    },
    Key {
        keys: "q / esc",
        help: "close",
        footer: Some(Hint {
            keys: "q",
            word: "close",
            rank: 1,
        }),
    },
    CTRL_C,
];

/// The detail card's keys, which replace [`KEYS`] on the strip while a card
/// is open: the card is modal, so a dashboard key would do nothing there.
pub const DETAIL_KEYS: &[Key] = &[
    Key {
        keys: "j / k / down / up",
        help: "scroll the card",
        footer: Some(Hint {
            keys: "j/k",
            word: "scroll",
            rank: 1,
        }),
    },
    Key {
        keys: "pgdn / pgup",
        help: "scroll the card a page",
        footer: Some(Hint {
            keys: "pgdn",
            word: "page",
            rank: 3,
        }),
    },
    Key {
        keys: "esc / q",
        help: "close the card",
        footer: Some(Hint {
            keys: "esc",
            word: "back",
            rank: 0,
        }),
    },
    CTRL_C,
    help::HELP_KEY,
];

/// What `?` shows on the dashboard: its own keys, the card's, and the two of
/// `pick`'s that mean something else there, because `p` lands in it (D302).
pub(crate) const HELP: help::Help = help::Help {
    screen: "dashboard",
    sections: &[
        Section {
            title: "On the dashboard",
            keys: KEYS,
            only: &[],
        },
        Section {
            title: "On a task's card",
            keys: DETAIL_KEYS,
            only: &[],
        },
        Section {
            title: "In pick",
            keys: crate::tui::pick::LIST_KEYS,
            only: &["enter", "s"],
        },
    ],
    notes: &[
        (
            "panels",
            "1 tasks, 2 projects, 3 burndown, 4 pulse, 5 effort, 6 tokens, 7 activity. A narrow \
             window shows one at a time: a number or tab puts its panel in the \
             list's place.",
        ),
        (
            "moving",
            "j / k and g / G move the cursor of the focused panel only; the \
             other panels keep their place.",
        ),
        (
            "refresh",
            "r reads the store now. With auto-refresh on (R, and the strip says \
             which) the screen checks for changes every few seconds; w changes \
             the days the burndown and the pulse cover, and reads again.",
        ),
        (
            "enter",
            "on a task opens its card here; on a project leaves and prints that \
             project's list.",
        ),
    ],
};

#[cfg(test)]
mod tests;
