//! The list's keys where enter launches (`tasqx work`).

use crate::tui::{self, Hint, Key};

/// `tasqx work`'s chooser (D245): enter launches, and there is no card.
pub const CHOOSE_KEYS: &[Key] = &[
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
            rank: 2,
        }),
    },
    Key {
        keys: "enter",
        help: "launch the agent on the task under the cursor",
        footer: Some(Hint {
            keys: "enter",
            word: "launch",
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
        help: "leave, launching nothing",
        footer: Some(Hint {
            keys: "q",
            word: "leave",
            rank: 0,
        }),
    },
];

/// [`CHOOSE_KEYS`] with a search kept: Esc clears it first.
pub const CHOOSE_FILTERED_KEYS: &[Key] = &[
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
            rank: 2,
        }),
    },
    Key {
        keys: "enter",
        help: "launch the agent on the task under the cursor",
        footer: Some(Hint {
            keys: "enter",
            word: "launch",
            rank: 1,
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
        keys: "q / ctrl-c",
        help: "leave, launching nothing",
        footer: Some(Hint {
            keys: "q",
            word: "leave",
            rank: 0,
        }),
    },
];
