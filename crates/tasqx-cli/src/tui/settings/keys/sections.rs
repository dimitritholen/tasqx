//! The settings screen's help: its key tables, one section for each mode.

use super::{BROWSE_KEYS, CONFIRM_KEYS, FORM_KEYS, PICK_KEYS, RENUMBERED_KEYS, SYNC_PICK_KEYS};
use crate::tui::help::{Help, Section};

/// What `?` shows on the settings screen (D302).
pub(in crate::tui::settings) const HELP: Help = Help {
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
        Section {
            title: "After a sync that renumbered tasks",
            keys: RENUMBERED_KEYS,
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
