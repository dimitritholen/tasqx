//! Which key table a state shows, and the help.

use super::app::App;
use super::choose_keys::{CHOOSE_FILTERED_KEYS, CHOOSE_KEYS};
use super::detail_keys::{DETAIL_FIT_KEYS, DETAIL_KEYS};
use super::list_keys::{LIST_EMPTY_KEYS, LIST_FILTERED_KEYS, LIST_KEYS, SCOPE_EMPTY_KEYS};
use super::search_keys::{SEARCH_EMPTY_KEYS, SEARCH_KEYS};
use crate::tui::help::Section;
use crate::tui::list::Mode;
use crate::tui::{self, Key};

/// The table for the state the screen is in. Each state that has keys with
/// nothing to act on — nothing listed, no search to clear, a text with
/// nothing to scroll — has a table of its own, so the bar only names live
/// keys (D62).
pub(super) fn keys_for(app: &App) -> &'static [Key] {
    let empty = app.ls.matches.is_empty();
    match app.ls.mode {
        Mode::List if app.rows.is_empty() => SCOPE_EMPTY_KEYS,
        Mode::List if empty => LIST_EMPTY_KEYS,
        Mode::List if app.choose && !app.ls.query.is_empty() => CHOOSE_FILTERED_KEYS,
        Mode::List if app.choose => CHOOSE_KEYS,
        Mode::List if !app.ls.query.is_empty() => LIST_FILTERED_KEYS,
        Mode::List => LIST_KEYS,
        Mode::Search if empty => SEARCH_EMPTY_KEYS,
        Mode::Search => SEARCH_KEYS,
        Mode::Detail if app.max_scroll() > 0 => DETAIL_KEYS,
        Mode::Detail => DETAIL_FIT_KEYS,
    }
}

/// What `?` shows in `pick` (D302).
pub(crate) const HELP: tui::help::Help = tui::help::Help {
    screen: "pick",
    sections: &[
        Section {
            title: "In the list",
            keys: LIST_KEYS,
            only: &[],
        },
        Section {
            title: "With a search kept",
            keys: LIST_FILTERED_KEYS,
            only: &[],
        },
        Section {
            title: "In the search",
            keys: SEARCH_KEYS,
            only: &[],
        },
        Section {
            title: "Reading a task",
            keys: DETAIL_KEYS,
            only: &[],
        },
    ],
    notes: &[
        (
            "enter",
            "reads the task under the cursor and never starts it; s starts it, \
             from the list or while it is open.",
        ),
        (
            "search",
            "/ opens the search line, where every letter types. enter or esc \
             keeps the filter, and the header says it is applied; / then edits \
             it and esc clears it.",
        ),
    ],
};

/// What `?` shows in `tasqx work`'s chooser (D245, D302).
pub(crate) const CHOOSE_HELP: tui::help::Help = tui::help::Help {
    screen: "work",
    sections: &[
        Section {
            title: "Choosing a task",
            keys: CHOOSE_KEYS,
            only: &[],
        },
        Section {
            title: "With a search kept",
            keys: CHOOSE_FILTERED_KEYS,
            only: &[],
        },
        Section {
            title: "In the search",
            keys: SEARCH_KEYS,
            only: &[],
        },
    ],
    notes: &[(
        "enter",
        "launches the agent on the task under the cursor; nothing is read or \
         started before that. While a search is typed, enter only ends the \
         typing.",
    )],
};
