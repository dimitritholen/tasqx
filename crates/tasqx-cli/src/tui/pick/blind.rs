//! Keys that were sent at a task which had left by the time they were read.

use std::time::Duration;

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind};

use crate::tui::list::KeyGate;

/// Whether the reader has pressed a key since they could see that another task
/// is selected. Until then a key that starts one was meant for the task before
/// it: it was queued, or it is the repeat of a key that is held.
#[derive(Default)]
pub(super) struct Blind {
    /// What became of the task they were on, until they pressed a key.
    lost: Option<String>,
    /// The key that can still be down.
    down: Option<KeyCode>,
}

impl Blind {
    /// Another task is selected from here on, and `why`.
    pub(super) fn since(&mut self, why: String) {
        self.lost = Some(why);
    }

    pub(super) fn why(&self) -> Option<String> {
        self.lost.clone()
    }

    /// Hear one key event, which came after `waited`, the last `shown` of that
    /// with the newest frame on the screen.
    pub(super) fn hear(&mut self, key: &KeyEvent, waited: Duration, shown: Duration) {
        let by_hand = shown >= KeyGate::LET_GO;
        if key.kind == KeyEventKind::Release {
            // Some terminals make a release up behind every repeat.
            if by_hand && self.down == Some(key.code) {
                self.down = None;
            }
            return;
        }
        let repeat = key.kind == KeyEventKind::Repeat
            || self.down == Some(key.code) && waited < KeyGate::FIRST_REPEAT;
        if by_hand && !repeat {
            self.lost = None;
        }
        self.down = Some(key.code);
    }
}
