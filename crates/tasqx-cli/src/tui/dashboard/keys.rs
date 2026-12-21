//! The key tables and the help they fill.

use crate::tui::help::{self, Section};
use crate::tui::{Hint, Key};

/// Ctrl-C, on the dashboard and on its card alike: one entry, so the help
/// lists it once.
const CTRL_C: Key = Key {
    keys: "ctrl-c",
    // Not "always": `p` opens `crate::tui::pick`, and there ctrl-c is
    // that screen's own cancel key (same as Esc, and load-bearing —
    // `pick::App`'s tests pin it as "leaves even with a query in
    // progress"), so it backs out of the picker rather than quitting
    // the dashboard underneath it (#229 item 10).
    // In `pick` (D124) ctrl-c goes back here, like `q`; Esc there clears a
    // search first and on the card goes back to the list, so it is not
    // the key to name.
    help: "close (inside pick, go back to the dashboard)",
    footer: None,
};

/// Every binding, once. The strip and the help screen both draw from this,
/// and a gate asserts it agrees with `on_key` — the docs-drift idiom, applied
/// inside the TUI.
pub const KEYS: &[Key] = &[
    Key {
        keys: "1-7",
        help: "focus a panel (on a narrow window, show it in the list's place)",
        // No strip hint (D313): a fixed `1-7` offers digits the configuration
        // may leave out. Each panel's title carries its own number, and a
        // narrow window's closing rule names the ones that work.
        footer: None,
    },
    Key {
        keys: "s",
        help: "cycle the list order: urgency, due, touched",
        footer: Some(Hint {
            keys: "s",
            word: "sort",
            rank: 12,
        }),
    },
    Key {
        keys: "tab / S-tab",
        help: "next / previous panel",
        footer: Some(Hint {
            keys: "tab",
            word: "cycle",
            rank: 5,
        }),
    },
    Key {
        keys: "j / k / down / up",
        help: "move the cursor in the focused panel",
        footer: Some(Hint {
            keys: "j/k",
            word: "move",
            rank: 6,
        }),
    },
    Key {
        keys: "g / G",
        help: "cursor to the first / last row",
        footer: Some(Hint {
            keys: "g/G",
            word: "ends",
            rank: 10,
        }),
    },
    Key {
        keys: "r",
        help: "refresh now",
        footer: Some(Hint {
            keys: "r",
            word: "refresh",
            rank: 7,
        }),
    },
    Key {
        keys: "R",
        help: "toggle auto-refresh",
        footer: Some(Hint {
            keys: "R",
            word: "auto",
            rank: 11,
        }),
    },
    Key {
        keys: "w",
        help: "cycle the days the charts cover",
        footer: Some(Hint {
            keys: "w",
            word: "window",
            rank: 9,
        }),
    },
    Key {
        keys: "enter",
        help: "open the row under the cursor",
        footer: Some(Hint {
            keys: "enter",
            word: "open",
            rank: 3,
        }),
    },
    Key {
        keys: "p",
        // `pick` is the task browser now (D124): Enter there reads a task and
        // `s` starts it. The old "pick a task and start it" described the
        // chooser, where Enter started.
        help: "browse the tasks: enter reads one, s starts it",
        footer: Some(Hint {
            keys: "p",
            word: "pick",
            rank: 2,
        }),
    },
    Key {
        keys: "N",
        help: "browse your notes: a archives, t and m promote, x removes",
        footer: Some(Hint {
            keys: "N",
            word: "notes",
            rank: 13,
        }),
    },
    Key {
        keys: "l",
        help: "leave and print the task list",
        footer: Some(Hint {
            keys: "l",
            word: "list",
            rank: 8,
        }),
    },
    Key {
        keys: "?",
        help: help::HELP_KEY.help,
        footer: Some(Hint {
            keys: "?",
            word: "keys",
            rank: 0,
        }),
    },
    Key {
        keys: "q / esc",
        help: "close",
        footer: Some(Hint {
            keys: "q",
            word: "close",
            rank: 1,
        }),
    },
    CTRL_C,
];

/// The detail card's keys, which replace [`KEYS`] on the strip while a card
/// is open: the card is modal, so a dashboard key would do nothing there.
pub const DETAIL_KEYS: &[Key] = &[
    Key {
        keys: "j / k / down / up",
        help: "scroll the card",
        footer: Some(Hint {
            keys: "j/k",
            word: "scroll",
            rank: 1,
        }),
    },
    Key {
        keys: "pgdn / pgup",
        help: "scroll the card a page",
        footer: Some(Hint {
            keys: "pgdn",
            word: "page",
            rank: 3,
        }),
    },
    Key {
        keys: "esc / q",
        help: "close the card",
        footer: Some(Hint {
            keys: "esc",
            word: "back",
            rank: 0,
        }),
    },
    CTRL_C,
    help::HELP_KEY,
];

/// What `?` shows on the dashboard: its own keys, the card's, and the two of
/// `pick`'s that mean something else there, because `p` lands in it (D302).
pub(crate) const HELP: help::Help = help::Help {
    screen: "dashboard",
    sections: &[
        Section {
            title: "On the dashboard",
            keys: KEYS,
            only: &[],
        },
        Section {
            title: "On a task's card",
            keys: DETAIL_KEYS,
            only: &[],
        },
        Section {
            title: "In pick",
            keys: crate::tui::pick::LIST_KEYS,
            only: &["enter", "s"],
        },
    ],
    notes: &[
        (
            "panels",
            "1 tasks, 2 projects, 3 burndown, 4 pulse, 5 effort, 6 tokens, 7 activity. A narrow \
             window shows one at a time: a number or tab puts its panel in the \
             list's place.",
        ),
        (
            "moving",
            "j / k and g / G move the cursor of the focused panel only; the \
             other panels keep their place.",
        ),
        (
            "refresh",
            "r reads the store now. With auto-refresh on (R, and the strip says \
             which) the screen checks for changes every few seconds; w changes \
             the days the burndown and the pulse cover, and reads again.",
        ),
        (
            "enter",
            "on a task opens its card here; on a project leaves and prints that \
             project's list.",
        ),
    ],
};
