//! The card's keys.

use crate::tui::{self, Hint, Key};

/// The card's keys.
pub const DETAIL_KEYS: &[Key] = &[
    Key {
        keys: "j / k / down / up",
        help: "scroll down / up",
        footer: Some(Hint {
            keys: "j/k",
            word: "scroll",
            rank: 1,
        }),
    },
    Key {
        keys: "space / b / pgdn / pgup",
        help: "a page down / up",
        footer: Some(Hint {
            keys: "space",
            word: "page",
            rank: 3,
        }),
    },
    Key {
        keys: "g / G / home / end",
        help: "top / bottom",
        footer: Some(Hint {
            keys: "g/G",
            word: "ends",
            rank: 4,
        }),
    },
    Key {
        keys: "s",
        help: "start this task, and leave",
        footer: Some(Hint {
            keys: "s",
            word: "start",
            rank: 2,
        }),
    },
    tui::help::HELP_KEY,
    Key {
        keys: "esc / q / backspace / left",
        help: "back to the list",
        footer: Some(Hint {
            keys: "esc",
            word: "back",
            rank: 0,
        }),
    },
    Key {
        keys: "ctrl-c",
        help: "leave, starting nothing (back to the dashboard, when opened from it)",
        footer: None,
    },
];

/// The card's keys when it fits the screen: nothing to scroll.
pub const DETAIL_FIT_KEYS: &[Key] = &[
    Key {
        keys: "s",
        help: "start this task, and leave",
        footer: Some(Hint {
            keys: "s",
            word: "start",
            rank: 1,
        }),
    },
    tui::help::HELP_KEY,
    Key {
        keys: "esc / q / backspace / left",
        help: "back to the list",
        footer: Some(Hint {
            keys: "esc",
            word: "back",
            rank: 0,
        }),
    },
    Key {
        keys: "ctrl-c",
        help: "leave, starting nothing (back to the dashboard, when opened from it)",
        footer: None,
    },
];
