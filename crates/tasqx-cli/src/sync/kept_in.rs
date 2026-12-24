//! In which folder the connector of a store keeps its settings (D374).

use std::path::{Path, PathBuf};

use serde_json::Value;
use tasqx_core::{remote, ApiError};

use super::connector::remote_error;

/// A setup always takes [`KeptIn::Own`]. A store that an older tasqx set up
/// stays with [`KeptIn::Shared`] until it is set up again ([`super::shared`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum KeptIn {
    /// `<store>.sync.remotes/<name>`, which no other store uses.
    Own,
    /// `remotes/<name>`, one for every store in the directory (#229).
    Shared,
}

impl KeptIn {
    pub(super) fn dir(self, store: &Path, connector: &str) -> Result<PathBuf, ApiError> {
        match self {
            KeptIn::Own => remote::state_dir(store, connector),
            KeptIn::Shared => remote::shared_state_dir(store, connector),
        }
        .map_err(remote_error)
    }

    /// Under which name a state file and the record of a setup hold the
    /// connector. A tasqx up to 0.19.0 knows only that of the shared folder. It
    /// finds no connector in the other, so it stops there, and does not sync the
    /// store with whatever the shared folder leads to.
    pub(super) const fn key(self) -> &'static str {
        match self {
            KeptIn::Own => "own_connector",
            KeptIn::Shared => "connector",
        }
    }

    /// The connector that such a file names, and where its settings are.
    pub(super) fn read(file: &Value) -> Option<(KeptIn, String)> {
        [KeptIn::Own, KeptIn::Shared].into_iter().find_map(|kept| {
            let name = file.get(kept.key())?.as_str()?;
            remote::is_valid_name(name).then(|| (kept, name.to_string()))
        })
    }
}
