//! The list's keys.

use crate::tui::{self, Hint, Key};

/// The list's keys with no search kept. The footer is drawn from this, lowest
/// rank first, so the way out ranks first of all: at any width the bar says
/// how to leave. Esc leaves here, so it rides on `q`'s row rather than being
/// called `clear` with nothing to clear.
pub const LIST_KEYS: &[Key] = &[
    Key {
        keys: "j / k / down / up",
        help: "move down / up",
        footer: Some(Hint {
            keys: "j/k",
            word: "move",
            rank: 2,
        }),
    },
    Key {
        keys: "ctrl-n / ctrl-p",
        help: "move down / up",
        footer: None,
    },
    Key {
        keys: "/",
        help: "search ids, titles, projects and tags",
        footer: Some(Hint {
            keys: "/",
            word: "search",
            rank: 3,
        }),
    },
    Key {
        keys: "enter",
        help: "read the task under the cursor",
        footer: Some(Hint {
            keys: "enter",
            word: "read",
            rank: 2,
        }),
    },
    Key {
        keys: "s",
        help: "start the task under the cursor, and leave",
        footer: Some(Hint {
            keys: "s",
            word: "start",
            rank: 1,
        }),
    },
    Key {
        keys: "g / G / home / end",
        help: "first / last task",
        footer: Some(Hint {
            keys: "g/G",
            word: "ends",
            rank: 5,
        }),
    },
    Key {
        keys: "pgdn / pgup",
        help: "a page down / up",
        footer: None,
    },
    Key {
        keys: "ctrl-d / ctrl-u",
        help: "half a page down / up",
        footer: None,
    },
    tui::help::HELP_KEY,
    Key {
        keys: "q / esc / ctrl-c",
        // "leave", not "quit": opened from the dashboard, `q` goes back to it.
        help: "leave, starting nothing (back to the dashboard, when opened from it)",
        footer: Some(Hint {
            keys: "q",
            word: "leave",
            rank: 0,
        }),
    },
];

/// The list's keys with a search kept: Esc clears it first, and the strip
/// says so down to the smallest window (D285), beside what acts and the way
/// out, ahead of how to move (D320).
pub const LIST_FILTERED_KEYS: &[Key] = &[
    Key {
        keys: "j / k / down / up",
        help: "move down / up",
        footer: Some(Hint {
            keys: "j/k",
            word: "move",
            rank: 3,
        }),
    },
    Key {
        keys: "ctrl-n / ctrl-p",
        help: "move down / up",
        footer: None,
    },
    Key {
        keys: "/",
        help: "edit the search",
        footer: Some(Hint {
            keys: "/",
            word: "edit",
            rank: 3,
        }),
    },
    Key {
        keys: "enter",
        help: "read the task under the cursor",
        footer: Some(Hint {
            keys: "enter",
            word: "read",
            rank: 2,
        }),
    },
    Key {
        keys: "s",
        help: "start the task under the cursor, and leave",
        footer: Some(Hint {
            keys: "s",
            word: "start",
            rank: 1,
        }),
    },
    Key {
        keys: "g / G / home / end",
        help: "first / last task",
        footer: Some(Hint {
            keys: "g/G",
            word: "ends",
            rank: 5,
        }),
    },
    Key {
        keys: "pgdn / pgup",
        help: "a page down / up",
        footer: None,
    },
    Key {
        keys: "ctrl-d / ctrl-u",
        help: "half a page down / up",
        footer: None,
    },
    Key {
        keys: "esc",
        help: "clear the search",
        footer: Some(Hint {
            keys: "esc",
            word: "clear",
            rank: 1,
        }),
    },
    tui::help::HELP_KEY,
    Key {
        keys: "q / ctrl-c",
        help: "leave, starting nothing (back to the dashboard, when opened from it)",
        footer: Some(Hint {
            keys: "q",
            word: "leave",
            rank: 0,
        }),
    },
];

/// The list's keys when nothing is listed (a search that matched nothing):
/// only the ones that still do something, D62's rule for a bar.
pub const LIST_EMPTY_KEYS: &[Key] = &[
    Key {
        keys: "/",
        help: "edit the search",
        footer: Some(Hint {
            keys: "/",
            word: "edit",
            rank: 2,
        }),
    },
    Key {
        keys: "esc",
        help: "clear the search",
        footer: Some(Hint {
            keys: "esc",
            word: "clear",
            rank: 1,
        }),
    },
    tui::help::HELP_KEY,
    Key {
        keys: "q / ctrl-c",
        help: "leave, starting nothing",
        footer: Some(Hint {
            keys: "q",
            word: "leave",
            rank: 0,
        }),
    },
];

/// The list's keys when the scope itself holds no task: the way out.
pub const SCOPE_EMPTY_KEYS: &[Key] = &[
    tui::help::HELP_KEY,
    Key {
        keys: "q / esc / ctrl-c",
        help: "leave, starting nothing",
        footer: Some(Hint {
            keys: "q",
            word: "leave",
            rank: 0,
        }),
    },
];
