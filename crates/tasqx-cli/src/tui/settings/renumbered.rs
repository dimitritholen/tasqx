//! After "sync now": the tasks that got another number on this machine, each
//! in the words `tasqx sync` prints. It takes the screen, because the footer
//! has a line or two and a number somebody wrote down now names another task.

use std::cell::Cell;

use ratatui::crossterm::event::KeyCode;
use ratatui::style::Style;
use ratatui::text::Line;

use super::listing::{words, Listing, Look};
use super::{Action, App, Mode, SyncInfo};
use crate::tui::browser::wrap_body;
use crate::tui::task_row::Ground;

/// The renumbered tasks, one sentence each, and how far the reader is in
/// them. The frame fills in the furthest scroll, since only it knows how the
/// words wrapped.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Moved {
    tasks: Vec<String>,
    scroll: Cell<usize>,
    max: Cell<usize>,
}

impl Moved {
    /// Whether the last frame could not show all of it.
    pub(super) fn scrolls(&self) -> bool {
        self.max.get() > 0
    }

    /// Everything, wrapped into `width`, from the line the reader is at. A
    /// sentence's second line stands further in, so each number is found by
    /// running down the edge.
    pub(super) fn list(&self, width: u16, height: usize, look: &Look) -> Listing {
        const HANG: &str = "  ";
        let room = (width as usize).saturating_sub(4);
        let mut list = Listing::new();
        let push = |list: &mut Listing, lines: Vec<String>, style: Style| {
            let lines = words(lines, style).into_iter();
            list.lines.extend(lines.map(|line| (line, Ground::Plain)));
        };
        let intro = match self.tasks.len() {
            1 => "This task got another number on this machine:".to_string(),
            n => format!("These {n} tasks got another number on this machine:"),
        };
        push(&mut list, wrap_body(&intro, room), (look.sty)("muted"));
        list.lines.push((Line::raw(""), Ground::Plain));
        for task in &self.tasks {
            list.begin();
            let mut lines = wrap_body(task, room.saturating_sub(HANG.len()));
            for line in lines.iter_mut().skip(1) {
                line.insert_str(0, HANG);
            }
            push(&mut list, lines, Style::default());
        }
        self.max.set(list.lines.len().saturating_sub(height));
        // The scroll itself stays: a short window is laid out twice, and the
        // first time has a line more than the frame that is drawn.
        list.from = Some(self.scroll.get().min(self.max.get()));
        list
    }
}

impl App {
    /// `tasqx sync` ran: the Sync section is refreshed from what actually
    /// landed, and the one-line result sits in the same footer status every
    /// other action on this screen reports through. `renumbered` holds the
    /// words for each task that got another number; with none the screen stays
    /// where it is.
    pub fn sync_now_done(&mut self, info: SyncInfo, one_line: String, renumbered: Vec<String>) {
        self.sync = info;
        self.say(one_line);
        self.show_renumbered(renumbered);
    }

    /// `tasqx sync` itself failed: the Sync section is untouched, and the
    /// failure is the status. What it merged before that stays, so the tasks
    /// that got another number are shown all the same.
    pub fn sync_now_failed(&mut self, message: String, renumbered: Vec<String>) {
        self.warn(format!("sync failed: {message}"));
        self.show_renumbered(renumbered);
    }

    fn show_renumbered(&mut self, renumbered: Vec<String>) {
        if !renumbered.is_empty() {
            self.mode = Mode::SyncRenumbered(Moved {
                tasks: renumbered,
                scroll: Cell::new(0),
                max: Cell::new(0),
            });
        }
    }

    pub(super) fn on_key_renumbered(&mut self, code: KeyCode) -> Option<Action> {
        let Mode::SyncRenumbered(moved) = &self.mode else {
            return None;
        };
        let at = moved.scroll.get().min(moved.max.get());
        match code {
            KeyCode::Down | KeyCode::Char('j') => moved.scroll.set((at + 1).min(moved.max.get())),
            KeyCode::Up | KeyCode::Char('k') => moved.scroll.set(at.saturating_sub(1)),
            KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q') => self.mode = Mode::Browse,
            _ => {}
        }
        None
    }
}

#[cfg(test)]
pub(super) mod tests;
