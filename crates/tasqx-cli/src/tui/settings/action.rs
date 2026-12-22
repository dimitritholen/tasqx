//! What a key on the settings screen asks its caller to do.

use std::collections::BTreeMap;

use super::sync::TYPED;

/// An intent for the caller to carry out. `App` never writes anything itself.
#[derive(Clone, PartialEq, Eq)]
pub enum Action {
    /// Persist `value` for `key` through `config::write_value`, then report the
    /// re-resolved result back via [`App::refresh`].
    Save {
        key: &'static str,
        value: String,
    },
    Quit,
    /// `c`: list the `tasqx-remote-*` connectors on PATH.
    SyncListConnectors,
    /// A name chosen from that list: ask it to `describe` itself.
    SyncDescribe {
        name: String,
    },
    /// The form's last field, submitted: the SAME write `tasqx sync setup`
    /// performs (`sync::apply_setup`), never a second implementation of it.
    SyncSubmit {
        name: String,
        values: BTreeMap<String, String>,
        /// The keys of the fields the form took as secrets.
        secret: Vec<String>,
        passphrase: String,
    },
    /// `s`: run the same `tasqx sync` the command runs.
    SyncNow,
    /// `d`: read what is there to remove, then ask
    /// ([`App::ask_disconnect`]).
    SyncAsk,
    /// The disconnect confirm's `y`: remove `<store>.sync.json` and
    /// `<store>.sync.key`. The remote is untouched.
    SyncDisconnect,
}

impl std::fmt::Debug for Action {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Action::Save { key, value } => f
                .debug_struct("Save")
                .field("key", key)
                .field("value", value)
                .finish(),
            Action::Quit => f.write_str("Quit"),
            Action::SyncListConnectors => f.write_str("SyncListConnectors"),
            Action::SyncDescribe { name } => {
                f.debug_struct("SyncDescribe").field("name", name).finish()
            }
            Action::SyncSubmit { name, values, .. } => f
                .debug_struct("SyncSubmit")
                .field("name", name)
                .field("keys", &values.keys())
                .field("values", &TYPED)
                .field("passphrase", &TYPED)
                .finish(),
            Action::SyncNow => f.write_str("SyncNow"),
            Action::SyncAsk => f.write_str("SyncAsk"),
            Action::SyncDisconnect => f.write_str("SyncDisconnect"),
        }
    }
}
