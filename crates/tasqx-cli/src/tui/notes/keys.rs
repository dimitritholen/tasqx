//! The notes browser's key tables, and which of their keys the strip names.

use super::removal::CONFIRM_KEYS;
use super::App;
use crate::tui::browser::{usable_keys, SEARCH_KEYS};
use crate::tui::list::Mode;
use crate::tui::{self, Hint, Key};

/// The list's keys. The footer is drawn from this, lowest rank first.
pub(super) const LIST_KEYS: &[Key] = &[
    Key {
        keys: "j / k / down / up",
        help: "move down / up",
        footer: Some(Hint {
            keys: "j/k",
            word: "move",
            rank: 5,
        }),
    },
    Key {
        keys: "ctrl-n / ctrl-p",
        help: "move down / up",
        footer: None,
    },
    Key {
        keys: "/",
        help: "search the notes' text",
        footer: Some(Hint {
            keys: "/",
            word: "search",
            rank: 2,
        }),
    },
    Key {
        keys: "enter",
        help: "read the note under the cursor whole",
        footer: Some(Hint {
            keys: "enter",
            word: "open",
            rank: 1,
        }),
    },
    Key {
        keys: "a",
        help: "archive the note, or bring an archived one back",
        footer: Some(Hint {
            keys: "a",
            word: "archive",
            rank: 3,
        }),
    },
    Key {
        keys: "t",
        help: "promote the note to a task, and archive it",
        footer: Some(Hint {
            keys: "t",
            word: "task",
            rank: 4,
        }),
    },
    Key {
        keys: "m",
        help: "promote the note to a memory doc, and archive it",
        footer: Some(Hint {
            keys: "m",
            word: "memory",
            rank: 6,
        }),
    },
    Key {
        keys: "x",
        help: "remove the note for good, after a y/n",
        footer: Some(Hint {
            keys: "x",
            word: "remove",
            rank: 7,
        }),
    },
    Key {
        keys: "l",
        help: "only the notes holding a link, or all of them again",
        footer: Some(Hint {
            keys: "l",
            word: "links",
            rank: 8,
        }),
    },
    Key {
        keys: "g / G / home / end",
        help: "first / last note",
        footer: Some(Hint {
            keys: "g/G",
            word: "ends",
            rank: 10,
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
            rank: 9,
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

/// The detail view's keys: scrolling, the writes, and the way back.
pub(super) const DETAIL_KEYS: &[Key] = &[
    Key {
        keys: "j / k / down / up",
        help: "scroll down / up",
        footer: Some(Hint {
            keys: "j/k",
            word: "scroll",
            rank: 5,
        }),
    },
    Key {
        keys: "space / b / pgdn / pgup",
        help: "a page down / up",
        footer: Some(Hint {
            keys: "space",
            word: "page",
            rank: 8,
        }),
    },
    Key {
        keys: "g / G / home / end",
        help: "top / bottom",
        footer: Some(Hint {
            keys: "g/G",
            word: "ends",
            rank: 9,
        }),
    },
    Key {
        keys: "a",
        help: "archive the note, or bring an archived one back",
        footer: Some(Hint {
            keys: "a",
            word: "archive",
            rank: 1,
        }),
    },
    Key {
        keys: "t",
        help: "promote the note to a task, and archive it",
        footer: Some(Hint {
            keys: "t",
            word: "task",
            rank: 2,
        }),
    },
    Key {
        keys: "m",
        help: "promote the note to a memory doc, and archive it",
        footer: Some(Hint {
            keys: "m",
            word: "memory",
            rank: 3,
        }),
    },
    Key {
        keys: "x",
        help: "remove the note for good, after a y/n",
        footer: Some(Hint {
            keys: "x",
            word: "remove",
            rank: 4,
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

/// What `?` shows in the notes browser (D302).
pub(crate) const HELP: tui::help::Help = tui::help::Help {
    screen: "notes",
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
            title: "On a note",
            keys: DETAIL_KEYS,
            only: &[],
        },
        tui::help::Section {
            title: "Removing a note",
            keys: CONFIRM_KEYS,
            only: &[],
        },
    ],
    notes: &[
        (
            "enter",
            "reads the note under the cursor; it never changes it.",
        ),
        (
            "writes",
            "a, t, m and x act on the note under the cursor, from the list or \
             from the note. x asks first, and only y removes.",
        ),
    ],
};

impl App {
    /// The key table for what is on screen, less `a` and the promote keys on
    /// a promoted note, and less every key with nothing to act on: the bar
    /// never offers a key that would do nothing.
    pub(super) fn keys(&self) -> Vec<Key> {
        let table = match (self.confirm.is_some(), self.ls.mode) {
            (true, _) => CONFIRM_KEYS,
            (_, Mode::List) => LIST_KEYS,
            (_, Mode::Search) => SEARCH_KEYS,
            (_, Mode::Detail) => DETAIL_KEYS,
        };
        let promoted = self.selected().is_some_and(|n| n.promoted.is_some());
        let some = self.selected().is_some();
        let moves = match self.ls.mode {
            Mode::Detail => self.max_scroll() > 0,
            _ => self.ls.matches.len() > 1,
        };
        let mut keys = usable_keys(table, moves, some, &self.ls.query);
        keys.retain(|k| match k.keys {
            "a" | "t" | "m" => some && !promoted,
            "x" => some,
            _ => true,
        });
        // `a` is named for what it will do to the note under the cursor.
        if self.selected().is_some_and(|n| n.archived) {
            let a = keys.iter_mut().find(|k| k.keys == "a");
            if let Some(hint) = a.and_then(|k| k.footer.as_mut()) {
                hint.word = "unarchive";
            }
        }
        keys
    }
}
