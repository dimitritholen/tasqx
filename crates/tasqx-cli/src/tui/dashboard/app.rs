//! What the dashboard remembers between two draws, and what it asks its loop for.

use std::collections::HashMap;

use tasqx_core::markdown::TimeFormat;

use super::model::{self, Dashboard, PanelId, Screen, Sort};
use super::reading::Reading;
use crate::tui::help;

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
    /// was on, or empty on a panel with no natural scope — and with the task
    /// selected in the list, its number and UUID, which `pick` keeps (#69).
    Pick(crate::tui::pick::Ask),
    /// Leave the screen and print the working-set table into the scrollback,
    /// scoped the same way as [`Action::Pick`].
    List(Vec<String>),
    /// Re-read the four results and rebuild the model.
    Refresh,
    /// Fetch `task.get` for this task, by its UUID, and hand it back through
    /// [`App::show_detail`] — the lazy read D58 specified for the focused row
    /// and never made.
    ///
    /// Served inside the event loop like [`Action::Refresh`], not on the way
    /// out like [`Action::Pick`]: the text opens in the list it belongs to, so
    /// tearing the terminal down for it would flicker the whole dashboard.
    ///
    /// `short_id` is only what the screen showed: the number can pass to
    /// another task while the row is still on screen (D320).
    Detail {
        short_id: i64,
        id: String,
    },
    /// Hand over to the notes browser (D241, task #929), and come back here
    /// when it closes, as [`Action::Pick`] does.
    Notes,
}

impl Action {
    /// Read `task`, by its UUID.
    pub(super) fn detail(task: &model::Task) -> Self {
        Action::Detail {
            short_id: task.short_id,
            id: task.id.clone(),
        }
    }
}

/// The screen's state. A pure state machine: keys in, intents out, no terminal.
pub struct App {
    pub(super) dash: Dashboard,
    pub(super) order: Vec<PanelId>,
    /// The focused panel — never [`PanelId::Slot`]. Focus is always a real
    /// panel, and the *screen* decides whether that means highlighting its own
    /// rectangle or drawing it in the narrow rung's one rectangle (D313).
    /// That is what answers D58's "on a narrow screen a digit places rather
    /// than focuses" without putting one dimension of geometry in here.
    pub(super) focus: PanelId,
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
    /// cursor nobody moved. The UUID recorded alongside the index is
    /// what `cursor_of` checks first: unchanged, the index is trusted as-is;
    /// moved, the same task is re-found by id; gone, the index is the
    /// fallback `pick`'s query-narrowing already established the pattern
    /// for (keep the same task selected when it can be found at all).
    pub(super) cursor: HashMap<PanelId, (usize, Option<String>)>,
    /// What the last draw actually placed, fed back by the event loop.
    ///
    /// Data in, exactly like a key press. Without it Tab has dead stops: on the
    /// XS rung there is no slot AND no Projects/Burndown/Tokens rectangle, so
    /// three of its eight stops would aim at something that cannot be drawn.
    pub(super) placed: Vec<PanelId>,
    pub(super) has_slot: bool,
    pub(super) window: usize,
    /// What the list is ordered by. Sticky across a refresh: `r` and the
    /// auto-refresh rebuild the whole `Dashboard`, and a rebuild that reset the
    /// order would be the screen undoing a keypress.
    pub(super) sort: Sort,
    pub(super) auto_refresh: bool,
    /// The help screen `?` opens (D302).
    pub(super) help: help::State,
    /// The open task, or nothing: the loop answers [`Action::Detail`] with a
    /// `task.get`. Modal on the terms `?` established, and checked beside
    /// `help` so the two cannot both take a key.
    pub(super) detail: Option<Reading>,
    /// One transient line, shown in the footer instead of the key hints.
    pub(super) status: String,
    /// Whether the terminal has braille glyphs (D318). Set by the driver,
    /// which is what may look at the environment; the screen assumes it does.
    pub braille: bool,
    /// How the open task spells its dates (`detail.time_format`), set by the
    /// driver like `braille`.
    pub time_format: TimeFormat,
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
            status: String::new(),
            braille: true,
            time_format: TimeFormat::Both,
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

    #[cfg(test)]
    pub fn auto_refresh_on(&mut self) {
        self.auto_refresh = true;
    }

    pub fn window_days(&self) -> usize {
        WINDOW_CHOICES[self.window].1
    }

    /// Tell the reader why the task they asked for never opened.
    ///
    /// A row can be gone by the time `⏎` reaches the store — auto-refresh redraws
    /// every five seconds and another terminal can finish the task in between —
    /// so a stale row is expected, not exceptional, and it is a message rather
    /// than the end of the session.
    pub fn say(&mut self, message: impl Into<String>) {
        self.status = message.into();
    }

    /// Replace the data after a refresh, keeping focus, slot and cursor.
    ///
    /// A screen that jumped back to the top on every interval would be
    /// unreadable with auto-refresh on.
    pub fn replace(&mut self, dash: Dashboard) {
        self.pin_task();
        self.dash = dash;
        self.regroup();
        self.close_if_unlisted();
    }
}
