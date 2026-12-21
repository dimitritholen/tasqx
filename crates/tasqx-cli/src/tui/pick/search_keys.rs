//! The search's keys.

use crate::tui::{Hint, Key};

/// The search line's keys: every other character is part of the query.
pub const SEARCH_KEYS: &[Key] = &[
    Key {
        keys: "enter / esc",
        help: "keep the filter and go back to moving",
        footer: Some(Hint {
            keys: "enter",
            word: "done",
            rank: 0,
        }),
    },
    Key {
        keys: "up / down",
        help: "move while typing",
        footer: Some(Hint {
            keys: "↑↓",
            word: "move",
            rank: 1,
        }),
    },
    Key {
        keys: "ctrl-p / ctrl-n",
        help: "move while typing",
        footer: None,
    },
    Key {
        keys: "ctrl-u",
        help: "clear the query",
        footer: Some(Hint {
            keys: "ctrl-u",
            word: "clear",
            rank: 2,
        }),
    },
    Key {
        keys: "backspace",
        help: "delete the last character",
        footer: None,
    },
    Key {
        keys: "ctrl-w",
        help: "delete the word behind the cursor",
        footer: None,
    },
    Key {
        keys: "ctrl-c",
        help: "leave, starting nothing (back to the dashboard, when opened from it)",
        footer: None,
    },
];

/// The search line's keys when the query matches nothing: there is nothing
/// to move through.
pub const SEARCH_EMPTY_KEYS: &[Key] = &[
    Key {
        keys: "enter / esc",
        help: "keep the filter and go back to moving",
        footer: Some(Hint {
            keys: "enter",
            word: "done",
            rank: 0,
        }),
    },
    Key {
        keys: "ctrl-u",
        help: "clear the query",
        footer: Some(Hint {
            keys: "ctrl-u",
            word: "clear",
            rank: 1,
        }),
    },
    Key {
        keys: "backspace",
        help: "delete the last character",
        footer: None,
    },
    Key {
        keys: "ctrl-w",
        help: "delete the word behind the cursor",
        footer: None,
    },
    Key {
        keys: "ctrl-c",
        help: "leave, starting nothing (back to the dashboard, when opened from it)",
        footer: None,
    },
];
