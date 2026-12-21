//! The keys while a task is open.

use crate::tui::reader::keys::{BACK, ENDS, LINE, PAGE};
use crate::tui::{self, Hint, Key};

/// Start what is being read.
const START: Key = Key {
    keys: "s",
    help: "start this task, and leave",
    footer: Some(Hint {
        keys: "s",
        word: "start",
        rank: 2,
    }),
};

const LEAVE: Key = Key {
    keys: "ctrl-c",
    help: "leave, starting nothing (back to the dashboard, when opened from it)",
    footer: None,
};

/// The keys while a task is open and its text is longer than its lines.
pub const DETAIL_KEYS: &[Key] = &[LINE, PAGE, ENDS, START, tui::help::HELP_KEY, BACK, LEAVE];

/// The same when all of the text is on screen: nothing to scroll.
pub const DETAIL_FIT_KEYS: &[Key] = &[START, tui::help::HELP_KEY, BACK, LEAVE];
