//! Which panel has the focus, and the row its cursor is on.

use super::app::App;
use super::model::{self, PanelId};

impl App {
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
        let Some((idx, task_id)) = self.cursor.get(&id) else {
            return 0;
        };
        let idx = *idx;
        if let Some(tid) = task_id {
            let still_there = model::row_at(&self.dash, id, idx).is_some_and(|t| t.id == *tid);
            if still_there {
                return idx.min(total - 1);
            }
            if let Some(found) =
                (0..total).find(|&i| model::row_at(&self.dash, id, i).is_some_and(|t| t.id == *tid))
            {
                return found;
            }
        }
        idx.min(total - 1)
    }

    /// Record the cursor at `idx`, keyed on the task actually there — the
    /// write half of the identity check in [`App::cursor_of`].
    pub(super) fn set_cursor(&mut self, id: PanelId, idx: usize) {
        let task_id = model::row_at(&self.dash, id, idx).map(|t| t.id.clone());
        self.cursor.insert(id, (idx, task_id));
    }

    /// The task the list's cursor is on, its number and UUID, whichever panel
    /// has the focus.
    pub(super) fn selected_task(&self) -> Option<(i64, String)> {
        let row = self.cursor_of(PanelId::Tasks);
        model::row_at(&self.dash, PanelId::Tasks, row).map(|t| (t.short_id, t.id.clone()))
    }

    /// Hold the list's cursor to the task it is on, also when no key ever
    /// moved it: what comes next puts the rows in another order.
    pub(super) fn pin_task(&mut self) {
        self.set_cursor(PanelId::Tasks, self.cursor_of(PanelId::Tasks));
    }

    /// Put the list in the order the reader chose. A read hands it over by
    /// urgency.
    pub(super) fn regroup(&mut self) {
        let groups = std::mem::take(&mut self.dash.tasks.groups);
        let rows = groups.into_iter().flat_map(|g| g.rows).collect();
        self.dash.tasks = model::group_tasks(rows, self.dash.now, self.sort);
    }

    /// Come back from `pick` with the task it started, if any (number and
    /// UUID): the list has the focus and the cursor is on it. A task the list
    /// does not show is named instead, and so is one in a list that
    /// `dashboard.panels` leaves out: the focus stays on a panel it shows.
    pub fn show_started(&mut self, started: Option<(i64, String)>) {
        let Some((short_id, id)) = started else {
            return;
        };
        let shown = self.order.contains(&PanelId::Tasks);
        match self.listed(&id).filter(|_| shown) {
            Some(row) => {
                self.aim(PanelId::Tasks);
                self.set_cursor(PanelId::Tasks, row);
            }
            None => self.status = format!("#{short_id} is running"),
        }
    }

    /// `p`: `pick` over the focused scope, carrying the list's task.
    pub(super) fn pick(&self) -> super::app::Action {
        super::app::Action::Pick(crate::tui::pick::Ask {
            filter: self.focused_scope(),
            task: self.selected_task(),
            say_missing: self.focus != PanelId::Projects,
        })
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
    pub(super) fn focused_scope(&self) -> Vec<String> {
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
    pub(super) fn reachable(&self, id: PanelId) -> bool {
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
    pub(super) fn rows_in(&self, id: PanelId) -> usize {
        model::row_count(&self.dash, id)
    }

    /// Point focus at `id`.
    ///
    /// One assignment covers both of D58's behaviours: where the panel has its
    /// own rectangle the renderer highlights it, and where it does not the
    /// renderer draws the narrow rung's rectangle as the focused panel — so a
    /// digit genuinely *places*.
    pub(super) fn aim(&mut self, id: PanelId) {
        self.focus = id;
    }

    /// Walk focus to the next reachable panel, wrapping.
    pub(super) fn step(&mut self, by: i32) {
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

pub(super) fn panel_of_digit(d: u8) -> Option<PanelId> {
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
