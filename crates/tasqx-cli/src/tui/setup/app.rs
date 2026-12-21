//! The checklist: which rows are ticked, and what each key does.

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

use crate::setup::{Item, Status};
use crate::tui::help::{self, Section};
use crate::tui::{Hint, Key};

pub const KEYS: &[Key] = &[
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
        keys: "space",
        help: "check or uncheck the item under the cursor; nothing is written",
        footer: Some(Hint {
            keys: "space",
            word: "check",
            rank: 0,
        }),
    },
    Key {
        keys: "enter",
        help: "install every checked item; a checked item that differs is replaced",
        footer: Some(Hint {
            keys: "enter",
            word: "install",
            rank: 0,
        }),
    },
    help::HELP_KEY,
    Key {
        keys: "q / esc / ctrl-c",
        help: "leave without installing anything",
        footer: Some(Hint {
            keys: "q",
            word: "quit",
            rank: 0,
        }),
    },
];

/// What `?` shows on the setup screen (D302).
pub(crate) const HELP: help::Help = help::Help {
    screen: "setup",
    sections: &[Section {
        title: "Choosing what to install",
        keys: KEYS,
        only: &[],
    }],
    notes: &[(
        "enter",
        "installs every checked item at once and then leaves; nothing is \
         written before it. What is not installed starts checked.",
    )],
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    Install,
    Quit,
}

pub struct Row {
    pub item: &'static Item,
    pub status: Status,
    pub ticked: bool,
    /// The file it is written to or registered in, as the band names it.
    pub target: String,
}

pub struct App {
    pub rows: Vec<Row>,
    pub cursor: usize,
    /// Where the items go, as the header names it (`~`).
    pub at: String,
    /// Why the last key did not do what it asks for: said over the count until
    /// the next one.
    pub(super) say: Option<&'static str>,
    /// The help screen `?` opens (D302).
    pub(super) help: help::State,
}

impl App {
    /// Ticked by default: whatever is not installed yet. A `differs` skill
    /// starts unticked, because ticking it is what replaces the user's file.
    pub fn new(found: Vec<(&'static Item, Status, String)>, at: String) -> Self {
        let rows = found
            .into_iter()
            .map(|(item, status, target)| Row {
                item,
                ticked: status == Status::NotInstalled,
                status,
                target,
            })
            .collect();
        App {
            rows,
            cursor: 0,
            at,
            say: None,
            help: help::State::default(),
        }
    }

    pub fn ticked(&self) -> impl Iterator<Item = &'static Item> + '_ {
        self.rows.iter().filter(|r| r.ticked).map(|r| r.item)
    }

    /// Whether every checked item still is what its row says, by `now`. When
    /// one is not, the rows take the states they have now, each that changed
    /// goes back to how it would start, the cursor goes to the first checked
    /// one that did, and the screen asks again.
    pub fn still_true(&mut self, now: impl Fn(&Item) -> Status) -> bool {
        let states: Vec<Status> = self.rows.iter().map(|r| now(r.item)).collect();
        let first = self
            .rows
            .iter()
            .zip(&states)
            .position(|(r, st)| r.ticked && r.status != *st);
        let Some(first) = first else {
            return true;
        };
        for (r, st) in self.rows.iter_mut().zip(states) {
            if r.status != st {
                r.ticked = st == Status::NotInstalled;
                r.status = st;
            }
        }
        self.cursor = first;
        self.say = Some("Changed on disk, nothing written. Check, then Enter.");
        false
    }

    pub fn on_key(&mut self, key: KeyEvent) -> Option<Action> {
        // Windows reports a release for every press.
        if key.kind != KeyEventKind::Press {
            return None;
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            return Some(Action::Quit);
        }
        // Open, the help takes every other key and acts on nothing behind it.
        if self.help.on_key(&key) {
            return None;
        }
        self.say = None;
        let last = self.rows.len().saturating_sub(1);
        match key.code {
            KeyCode::Char('?') => self.help.open(),
            KeyCode::Char('q') | KeyCode::Esc => return Some(Action::Quit),
            // Leaving on Enter with nothing checked read as an install.
            KeyCode::Enter if self.ticked().next().is_none() => {
                self.say = Some("Nothing is checked. Space checks an item.");
            }
            KeyCode::Enter => return Some(Action::Install),
            KeyCode::Char(' ') => {
                if let Some(r) = self.rows.get_mut(self.cursor) {
                    if matches!(r.status, Status::Unreadable(_)) {
                        self.say = Some("Config unreadable: fix it first.");
                    } else {
                        r.ticked = !r.ticked;
                    }
                }
            }
            KeyCode::Down | KeyCode::Char('j') => self.cursor = (self.cursor + 1).min(last),
            KeyCode::Up | KeyCode::Char('k') => self.cursor = self.cursor.saturating_sub(1),
            _ => {}
        }
        None
    }
}
