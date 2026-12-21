//! The settings screen's key tables, which its strip and its help are drawn
//! from (D302).

use super::{App, Mode};
use crate::tui::help::{self, Section};
use crate::tui::{Hint, Key};

/// The keys the strip names: those that do something in the mode, and in the
/// state sync is in, on screen.
pub(super) fn keys_for(app: &App) -> &'static [Key] {
    match &app.mode {
        Mode::Browse => match (&app.sync.connector, &app.sync.problem) {
            (Some(_), _) => CONNECTED_KEYS,
            (None, Some(_)) => UNREADABLE_KEYS,
            (None, None) if app.sync.key_file => KEY_LEFT_KEYS,
            (None, None) => NOT_CONNECTED_KEYS,
        },
        Mode::Pick { .. } if app.problem.is_some() => PICK_BROKEN_KEYS,
        Mode::Pick { .. } => PICK_KEYS,
        Mode::SyncPick { .. } => SYNC_PICK_KEYS,
        // On the last field Enter submits, and the strip says so before the
        // keystroke.
        Mode::SyncForm(form) if form.cursor + 1 == form.len() => FORM_LAST_KEYS,
        Mode::SyncForm(_) => FORM_KEYS,
        Mode::SyncConfirmDisconnect if app.question.is_read() => CONFIRM_KEYS,
        Mode::SyncConfirmDisconnect => CONFIRM_UNREAD_KEYS,
    }
}

/// Ctrl-C leaves the settings from every mode, mid-edit and mid-question too.
const LEAVE_NOW: Key = Key {
    keys: "ctrl-c",
    help: "leave the settings at once, saving nothing more",
    footer: None,
};

const MOVE: Key = Key {
    keys: "j / k / down / up",
    help: "move down / up",
    footer: Some(Hint {
        keys: "j/k",
        word: "move",
        rank: 4,
    }),
};

const EDIT: Key = Key {
    keys: "enter",
    help: "change the setting under the cursor: flip a yes/no, or open its values",
    footer: Some(Hint {
        keys: "enter",
        word: "edit",
        rank: 0,
    }),
};

const CONNECT: Key = Key {
    keys: "c",
    help: "connect sync: choose a connector found on PATH",
    footer: Some(Hint {
        keys: "c",
        word: "connect",
        rank: 2,
    }),
};

/// [`CONNECT`] on a store that is connected, where it is the rarer wish.
const CONNECT_ANEW: Key = Key {
    keys: "c",
    help: "connect sync anew, in place of the connection there is",
    footer: Some(Hint {
        keys: "c",
        word: "connect",
        rank: 5,
    }),
};

const SYNC: Key = Key {
    keys: "s",
    help: "sync now, the same as `tasqx sync`",
    footer: Some(Hint {
        keys: "s",
        word: "sync",
        rank: 2,
    }),
};

const DISCONNECT: Key = Key {
    keys: "d",
    help: "disconnect sync, after asking",
    footer: Some(Hint {
        keys: "d",
        word: "disconnect",
        rank: 3,
    }),
};

const QUIT: Key = Key {
    keys: "q / esc / ctrl-c",
    help: "leave",
    footer: Some(Hint {
        keys: "q",
        word: "quit",
        rank: 0,
    }),
};

/// The settings list's keys, all of them, for the help. The strip names the
/// ones the state of sync leaves something to do ([`keys_for`]).
const BROWSE_KEYS: &[Key] = &[MOVE, EDIT, CONNECT, SYNC, DISCONNECT, help::HELP_KEY, QUIT];

const NOT_CONNECTED_KEYS: &[Key] = &[MOVE, EDIT, CONNECT, help::HELP_KEY, QUIT];

const CONNECTED_KEYS: &[Key] = &[
    MOVE,
    EDIT,
    SYNC,
    DISCONNECT,
    CONNECT_ANEW,
    help::HELP_KEY,
    QUIT,
];

const KEY_LEFT_KEYS: &[Key] = &[MOVE, EDIT, DISCONNECT, CONNECT, help::HELP_KEY, QUIT];

/// A sync record that cannot be read: a sync, a connect and a disconnect all
/// need it first, and say so when they are asked for.
const UNREADABLE_KEYS: &[Key] = &[MOVE, EDIT, help::HELP_KEY, QUIT];

const PICK_MOVE: Key = Key {
    keys: "j / k / down / up",
    help: "move through the values; a theme previews as you move",
    footer: Some(Hint {
        keys: "j/k",
        word: "preview",
        rank: 1,
    }),
};

const PICK_CLOSE: Key = Key {
    keys: "q / esc",
    help: "close the list, saving nothing",
    footer: Some(Hint {
        keys: "esc",
        word: "cancel",
        rank: 0,
    }),
};

/// The keys of a setting's open list of values.
const PICK_KEYS: &[Key] = &[
    PICK_MOVE,
    Key {
        keys: "enter",
        help: "save the value under the cursor",
        footer: Some(Hint {
            keys: "enter",
            word: "save",
            rank: 0,
        }),
    },
    help::HELP_KEY,
    PICK_CLOSE,
    LEAVE_NOW,
];

/// [`PICK_KEYS`] on a theme that cannot be saved.
const PICK_BROKEN_KEYS: &[Key] = &[PICK_MOVE, help::HELP_KEY, PICK_CLOSE, LEAVE_NOW];

/// The keys of the connector list `c` opens.
const SYNC_PICK_KEYS: &[Key] = &[
    Key {
        keys: "j / k / down / up",
        help: "move through the connectors",
        footer: Some(Hint {
            keys: "j/k",
            word: "move",
            rank: 1,
        }),
    },
    Key {
        keys: "enter",
        help: "choose the connector under the cursor and open its form",
        footer: Some(Hint {
            keys: "enter",
            word: "choose",
            rank: 0,
        }),
    },
    help::HELP_KEY,
    Key {
        keys: "q / esc",
        help: "close the list, connecting nothing",
        footer: Some(Hint {
            keys: "esc",
            word: "cancel",
            rank: 0,
        }),
    },
    LEAVE_NOW,
];

const FORM_NEXT: Key = Key {
    keys: "tab / down",
    help: "the next field",
    footer: Some(Hint {
        keys: "tab",
        word: "next",
        rank: 1,
    }),
};

const FORM_BACK: Key = Key {
    keys: "S-tab / up",
    help: "the previous field",
    footer: Some(Hint {
        keys: "S-tab",
        word: "back",
        rank: 3,
    }),
};

const FORM_ERASE: Key = Key {
    keys: "backspace",
    help: "delete the last character of the field",
    footer: None,
};

const FORM_CLOSE: Key = Key {
    keys: "esc",
    help: "close the form, connecting nothing and dropping what was typed",
    footer: Some(Hint {
        keys: "esc",
        word: "cancel",
        rank: 0,
    }),
};

/// The connector form's keys: every other character types into the field.
const FORM_KEYS: &[Key] = &[
    FORM_NEXT,
    FORM_BACK,
    Key {
        keys: "enter",
        help: "the next field; on the last one, connect",
        footer: Some(Hint {
            keys: "enter",
            word: "next",
            rank: 0,
        }),
    },
    FORM_ERASE,
    FORM_CLOSE,
    LEAVE_NOW,
];

/// [`FORM_KEYS`] on the last field, where Enter submits and Tab has nowhere
/// to go.
const FORM_LAST_KEYS: &[Key] = &[
    FORM_BACK,
    Key {
        keys: "enter",
        help: "connect with what the form holds",
        footer: Some(Hint {
            keys: "enter",
            word: "connect",
            rank: 0,
        }),
    },
    FORM_ERASE,
    FORM_CLOSE,
    LEAVE_NOW,
];

/// The disconnect question's keys: `y` disconnects, any other key keeps sync.
const CONFIRM_KEYS: &[Key] = &[
    Key {
        keys: "y / Y",
        help: "disconnect: remove this store's sync record and saved passphrase",
        footer: Some(Hint {
            keys: "y/Y",
            word: "disconnect",
            rank: 0,
        }),
    },
    Key {
        keys: "esc / n",
        help: "cancel and keep sync as it is (any key but y or Y does)",
        footer: Some(Hint {
            keys: "esc",
            word: "cancel",
            rank: 0,
        }),
    },
    LEAVE_NOW,
];

/// [`CONFIRM_KEYS`] while part of the question has not been on screen yet: `y`
/// is not named because it does not answer.
const CONFIRM_UNREAD_KEYS: &[Key] = &[
    Key {
        keys: "j / k / down / up",
        help: "read the rest of the question; y answers once all of it was shown",
        footer: Some(Hint {
            keys: "j/k",
            word: "read on",
            rank: 0,
        }),
    },
    Key {
        keys: "esc / n",
        help: "cancel and keep sync as it is",
        footer: Some(Hint {
            keys: "esc",
            word: "cancel",
            rank: 0,
        }),
    },
    LEAVE_NOW,
];

/// What `?` shows on the settings screen (D302).
pub(super) const HELP: help::Help = help::Help {
    screen: "settings",
    sections: &[
        Section {
            title: "In the list",
            keys: BROWSE_KEYS,
            only: &[],
        },
        Section {
            title: "In a list of values",
            keys: PICK_KEYS,
            only: &[],
        },
        Section {
            title: "Choosing a connector",
            keys: SYNC_PICK_KEYS,
            only: &[],
        },
        Section {
            title: "In the connector form",
            keys: FORM_KEYS,
            only: &[],
        },
        Section {
            title: "Disconnecting",
            keys: CONFIRM_KEYS,
            only: &[],
        },
    ],
    notes: &[
        (
            "enter",
            "flips a yes/no setting and saves it; on a setting with a fixed set \
             of values it opens the list, where enter saves. A dimmed row has no \
             editor here, and says how to set it when it is selected.",
        ),
        (
            "sync",
            "the SYNC line says how sync stands. c connects, s syncs now, d \
             disconnects after asking; disconnecting never touches the remote. \
             In a window too small for the whole question, j reads on, and y \
             answers once its end was shown.",
        ),
    ],
};

#[cfg(test)]
mod tests;
