//! What each key does, in the list, the search and the reader.

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

use super::app::{Action, App};
use crate::tui;
use crate::tui::list::Mode;
use crate::tui::reader::{goes_back, scroll_key, Origin};

impl App {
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
        // A key the reader sent before they could read what became of their
        // task does not wipe it.
        (self.status, self.unread) = (self.blind.why(), None);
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
            Mode::List if self.rows.is_empty() => self.empty_key(key.code),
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

    /// Ask to start the task under the cursor.
    ///
    /// Whether it can start is decided on the read the caller makes just
    /// before the write ([`App::recheck`]), never on an answer the screen
    /// already holds: a task done or claimed elsewhere can be undone or
    /// released while the screen is open, and a refusal from an older answer
    /// would then refuse a task that starts (D342). The answers the screen
    /// holds only decide whether the strip offers `s`.
    fn start(&mut self) -> Option<Action> {
        let row = self.selected()?;
        Some(Action::Start {
            short_id: row.short_id,
            id: row.id.clone(),
        })
    }

    /// A key over a scope that holds no task: there is nothing to move in, to
    /// search or to start (D342).
    fn empty_key(&mut self, code: KeyCode) -> Option<Action> {
        match code {
            KeyCode::Char('?') => self.help.open(),
            KeyCode::Esc | KeyCode::Char('q') => return Some(Action::Cancel),
            _ => {}
        }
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
        // Read, then start: the text is where the decision gets made.
        if key.code == KeyCode::Char('s') {
            return self.start();
        }
        if key.code == KeyCode::Char('?') {
            self.help.open();
            return None;
        }
        // The task is read again the next time it opens, so a failed read is
        // retried and a text does not outlive the list around it.
        if goes_back(key.code) {
            self.ls.mode = Mode::List;
            self.detail = None;
            return None;
        }
        let laid = self.laid_out();
        let max = laid.0.saturating_sub(laid.1);
        if let Some(line) = scroll_key(key.code, self.ls.scroll, laid.1, max) {
            self.ls.scroll = line;
            self.origin = Origin { line, laid };
        }
        None
    }
}
