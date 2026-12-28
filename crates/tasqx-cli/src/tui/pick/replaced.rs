//! The list changes under the reader: read again, or a task that is gone.

use jiff::Timestamp;

use super::app::App;
use super::row::{gone, Row};
use crate::render;
use crate::tui::list::Mode;
use crate::tui::task_row::{Columns, Facts};

impl App {
    /// Measure the rows for the draw.
    pub(super) fn lay_out(&mut self) {
        let (rows, now) = (&self.rows, self.now);
        let row = |r: &Row| render::task_row(&r.task, now, self.caps.unicode);
        self.table = rows.iter().map(row).collect();
        self.facts = rows
            .iter()
            .map(|r| Facts::from_json(&r.task, now))
            .collect();
        self.cols = Columns::of(&self.facts);
        let projects = rows.iter().map(|r| r.fields[2].as_str());
        self.projects = projects.collect::<std::collections::HashSet<_>>().len();
        self.summary.clear();
    }

    /// The list as it is at `now`. The cursor stays on its task. When that one
    /// left the list, the row that took its place is selected and the strip
    /// says so, before a key can act on that row; an open text closes with its
    /// task, as on the dashboard.
    pub fn replace(&mut self, rows: Vec<Row>, now: Timestamp) {
        let at = self.ls.cursor;
        let was = self.selected().map(|r| (r.short_id, r.id.clone()));
        let moved_to = |i: usize| rows.iter().position(|r| r.id == self.rows[i].id);
        let on = self.ls.selected().and_then(moved_to);
        self.ls.rows_replaced(rows.len(), moved_to);
        self.ls.matches = on.into_iter().collect();
        self.ls.cursor = 0;
        (self.rows, self.now) = (rows, now);
        // The list is the newest answer again.
        self.fresh.clear();
        self.lay_out();
        self.search_again();

        let Some((short_id, id)) = was else {
            // A first match is selected by the refresh, not by the reader.
            if let Some(short_id) = self.selected().map(|r| r.short_id) {
                self.lost(format!("#{short_id} is new in this list"));
            }
            return;
        };
        // A search that remembers another task puts the cursor on that one, or
        // on the best match; the task the reader is on goes before both.
        let still = |i: &usize| self.rows[*i].id == id;
        if let Some(at) = self.ls.matches.iter().position(still) {
            self.ls.cursor = at;
        } else {
            self.ls.cursor = at.min(self.ls.matches.len().saturating_sub(1));
            self.lost(format!("#{short_id} is no longer in this list"));
            self.detail = None;
            if self.ls.mode == Mode::Detail {
                self.ls.mode = Mode::List;
            }
        }
    }

    fn search_again(&mut self) {
        let rows = &self.rows;
        self.ls
            .refilter(rows.len(), |i, terms| rows[i].score(terms));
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
        self.lost(gone(self.rows[at].short_id, what));
        self.ls.mode = Mode::List;
        self.detail = None;
        self.drop_row(at);
    }

    /// A task is selected now that the reader did not choose: `why` says so,
    /// and a key that was sent before it could be read starts nothing.
    fn lost(&mut self, why: String) {
        self.blind.since(why.clone());
        self.status = Some(why);
    }

    /// Whether the key that asks to start a task was sent before the reader
    /// could see which one is selected.
    pub fn sent_blind(&self) -> bool {
        self.blind.why().is_some()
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
        self.search_again();
        self.ls.cursor = cursor.min(self.ls.matches.len().saturating_sub(1));
    }
}
