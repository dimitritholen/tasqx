//! The reader's keys, the same on both screens.

use ratatui::crossterm::event::KeyCode;

use crate::tui::{Hint, Key};

/// One line down or up.
pub(crate) const LINE: Key = Key {
    keys: "j / k / down / up",
    help: "scroll down / up",
    footer: Some(Hint {
        keys: "j/k",
        word: "scroll",
        rank: 1,
    }),
};

/// One screenful of the text.
pub(crate) const PAGE: Key = Key {
    keys: "space / b / pgdn / pgup",
    help: "a page down / up",
    footer: Some(Hint {
        keys: "space",
        word: "page",
        rank: 3,
    }),
};

/// Its first and last line.
pub(crate) const ENDS: Key = Key {
    keys: "g / G / home / end",
    help: "top / bottom",
    footer: Some(Hint {
        keys: "g/G",
        word: "ends",
        rank: 4,
    }),
};

/// Back to the list as it was.
pub(crate) const BACK: Key = Key {
    keys: "esc / q / backspace / left",
    help: "back to the list, as it was",
    footer: Some(Hint {
        keys: "esc",
        word: "back",
        rank: 0,
    }),
};

/// The line a scrolling key goes to from line `at`, in a text that shows
/// `page` lines at once and can scroll to `max`; `None` for any other key.
pub(crate) fn scroll_key(code: KeyCode, at: usize, page: usize, max: usize) -> Option<usize> {
    let to = match code {
        KeyCode::Char('j') | KeyCode::Down => at + 1,
        KeyCode::Char('k') | KeyCode::Up => at.saturating_sub(1),
        KeyCode::Char(' ') | KeyCode::PageDown => at + page,
        KeyCode::Char('b') | KeyCode::PageUp => at.saturating_sub(page),
        KeyCode::Char('g') | KeyCode::Home => 0,
        KeyCode::Char('G') | KeyCode::End => max,
        _ => return None,
    };
    Some(to.min(max))
}

/// Whether the key closes the reader.
pub(crate) fn goes_back(code: KeyCode) -> bool {
    matches!(
        code,
        KeyCode::Esc | KeyCode::Char('q') | KeyCode::Backspace | KeyCode::Left
    )
}
