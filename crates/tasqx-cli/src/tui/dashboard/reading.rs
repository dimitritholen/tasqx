//! The task that is open on the dashboard: read in place, never acted on.

use std::cell::Cell;

use ratatui::crossterm::event::KeyCode;
use serde_json::Value;

use super::app::App;
use super::keys::{DETAIL_FIT_KEYS, DETAIL_KEYS};
use super::model::{self, PanelId};
use super::panels::Seen;
use crate::render;
use crate::tui::reader::{goes_back, scroll_key, Card, Origin};
use crate::tui::Key;

/// The open task and where the reader is in its text.
pub(super) struct Reading {
    pub(super) card: Card,
    short_id: i64,
    /// Where the reader put themselves, which every resize starts from.
    pub(super) origin: Cell<Origin>,
    /// What the last frame showed of it, and the line it starts on: a key
    /// scrolls by what is on screen, and the state machine is never told the
    /// terminal's size.
    pub(super) seen: Cell<Seen>,
}

impl Reading {
    /// The furthest line the text can start on.
    pub(super) fn max(&self) -> usize {
        let seen = self.seen.get();
        seen.lines.saturating_sub(seen.view)
    }

    /// The keys that do something now: no scrolling where all of it is shown.
    pub(super) fn keys(&self) -> &'static [Key] {
        if self.max() > 0 {
            DETAIL_KEYS
        } else {
            DETAIL_FIT_KEYS
        }
    }

    /// Go to line `to` of the text as it is laid out now.
    fn go(&self, to: usize) {
        let seen = Seen {
            at: to,
            ..self.seen.get()
        };
        self.seen.set(seen);
        self.origin.set(Origin {
            line: to,
            laid: (seen.lines, seen.view),
        });
    }
}

impl App {
    /// Open the task the loop has fetched, under its own row.
    ///
    /// The state machine asked for it ([`Action::Detail`](super::app::Action::Detail))
    /// and the loop did the I/O — the same division `Refresh` runs on, and the
    /// reason this module still touches no backend. The row is found by the
    /// task's UUID, so a text is never drawn under another task.
    pub fn show_detail(&mut self, task: Value) {
        let short_id = task["short_id"].as_i64().unwrap_or(0);
        let id = render::san(task["id"].as_str().unwrap_or_default());
        let Some(row) = self.listed(&id) else {
            self.status = format!("#{short_id} is no longer in this list");
            return;
        };
        self.focus = PanelId::Tasks;
        self.set_cursor(PanelId::Tasks, row);
        self.detail = Some(Reading {
            card: Card::new(&id, Ok(task)),
            short_id,
            origin: Cell::default(),
            seen: Cell::default(),
        });
    }

    /// The UUID and the number of the open task, for the loop to read it again
    /// after a refresh.
    pub fn reading(&self) -> Option<(i64, String)> {
        self.detail
            .as_ref()
            .map(|r| (r.short_id, r.card.id.clone()))
    }

    /// The open task as the store has it now, the reader's place in it kept.
    /// Its number is the one it has now: a merge can give it another.
    pub fn reread(&mut self, task: Value) {
        if let Some(open) = &mut self.detail {
            open.short_id = task["short_id"].as_i64().unwrap_or(open.short_id);
            let card = Card::new(&open.card.id, Ok(task));
            if !card.says_what(&open.card) {
                // Another text, also when it has as many lines: the reader is
                // where the last frame left them (task #262).
                open.go(open.seen.get().at);
            }
            open.card = card;
        }
    }

    /// Close the open task. The list is as it was: nothing about it was
    /// changed to make the room (D341).
    pub fn close_detail(&mut self) {
        self.detail = None;
    }

    /// The open task when it left the list under a refresh: closed, the row
    /// that took its place selected, and said, before any key can act on that
    /// row.
    pub(super) fn close_if_unlisted(&mut self) {
        let Some((short_id, id)) = self.reading() else {
            return;
        };
        if self.listed(&id).is_none() {
            self.close_detail();
            let row = self.cursor_of(PanelId::Tasks);
            self.set_cursor(PanelId::Tasks, row);
            self.status = format!("#{short_id} is no longer in this list");
        }
    }

    /// The row the task with this UUID is on.
    pub(super) fn listed(&self, id: &str) -> Option<usize> {
        (0..self.rows_in(PanelId::Tasks))
            .find(|&i| model::row_at(&self.dash, PanelId::Tasks, i).is_some_and(|t| t.id == id))
    }

    /// Every key while a task is open. It only reads: a key of the list
    /// behind it does nothing, so none can act on a row nobody is looking at.
    pub(super) fn reader_key(&mut self, code: KeyCode) {
        let Some(open) = &mut self.detail else {
            return;
        };
        if goes_back(code) {
            self.close_detail();
        } else if code == KeyCode::Char('?') {
            // The help opens over the text, and closing it comes back to it.
            self.help.open();
        } else {
            let seen = open.seen.get();
            if let Some(to) = scroll_key(code, seen.at, seen.view, open.max()) {
                open.go(to);
            }
        }
    }

    #[cfg(test)]
    pub fn detail_scroll(&self) -> usize {
        self.detail.as_ref().map_or(0, |r| r.seen.get().at)
    }

    #[cfg(test)]
    pub fn detail_open(&self) -> bool {
        self.detail.is_some()
    }
}
