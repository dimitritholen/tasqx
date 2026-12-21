//! The memory browser's key tables: the strip, the help and the tests read
//! the same ones.

use super::App;
use crate::tui::browser::SEARCH_KEYS;
use crate::tui::list::Mode;
use crate::tui::{self, Hint, Key};

/// The list's keys. The footer is drawn from this, lowest rank first.
pub const LIST_KEYS: &[Key] = &[
    Key {
        keys: "j / k / down / up",
        help: "move down / up",
        footer: Some(Hint {
            keys: "j/k",
            word: "move",
            rank: 1,
        }),
    },
    Key {
        keys: "ctrl-n / ctrl-p",
        help: "move down / up",
        footer: None,
    },
    Key {
        keys: "/",
        help: "search titles, projects, sources and the start of each body",
        footer: Some(Hint {
            keys: "/",
            word: "search",
            rank: 0,
        }),
    },
    Key {
        keys: "enter",
        help: "open the doc under the cursor",
        footer: Some(Hint {
            keys: "enter",
            word: "open",
            rank: 0,
        }),
    },
    Key {
        keys: "g / G / home / end",
        help: "first / last doc",
        footer: Some(Hint {
            keys: "g/G",
            word: "ends",
            rank: 3,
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
        help: "clear the search; with none, leave",
        footer: Some(Hint {
            keys: "esc",
            word: "clear",
            rank: 2,
        }),
    },
    tui::help::HELP_KEY,
    Key {
        keys: "q / ctrl-c",
        help: "leave",
        footer: Some(Hint {
            keys: "q",
            word: "quit",
            rank: 0,
        }),
    },
];

/// The detail view's keys.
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
            rank: 2,
        }),
    },
    Key {
        keys: "g / G / home / end",
        help: "top / bottom",
        footer: Some(Hint {
            keys: "g/G",
            word: "ends",
            rank: 3,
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
        help: "leave",
        footer: None,
    },
];

/// What `?` shows in the memory browser (D302).
pub(crate) const HELP: tui::help::Help = tui::help::Help {
    screen: "memory",
    sections: &[
        tui::help::Section {
            title: "In the list",
            keys: LIST_KEYS,
            only: &[],
        },
        tui::help::Section {
            title: "In the search",
            keys: SEARCH_KEYS,
            only: &[],
        },
        tui::help::Section {
            title: "Reading a doc",
            keys: DETAIL_KEYS,
            only: &[],
        },
    ],
    notes: &[(
        "enter",
        "opens the doc under the cursor to read; this screen changes nothing \
         in the store.",
    )],
};

/// The keys of the mode on screen, less `esc clear` with no search to clear,
/// `enter` with no doc to open, and the movement keys with nowhere to go: a
/// doc that fits, or a list of one.
pub(super) fn keys_for(app: &App) -> Vec<Key> {
    let table = match app.ls.mode {
        Mode::List => LIST_KEYS,
        Mode::Search => SEARCH_KEYS,
        Mode::Detail => DETAIL_KEYS,
    };
    let moves = match app.ls.mode {
        Mode::Detail => app.max_scroll() > 0,
        _ => app.ls.matches.len() > 1,
    };
    table
        .iter()
        .filter(|k| match k.keys {
            "j / k / down / up"
            | "space / b / pgdn / pgup"
            | "g / G / home / end"
            | "up / down" => moves,
            "esc" => !app.ls.query.is_empty(),
            "enter" => app.selected().is_some(),
            _ => true,
        })
        .map(|k| Key {
            keys: k.keys,
            help: k.help,
            footer: k.footer.as_ref().map(|h| Hint { ..*h }),
        })
        .collect()
}
