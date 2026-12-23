//! Which setup the settings of a connector are from (D366). A connector keeps
//! them in files of its own choice, in a folder where it can keep other things
//! too, so nobody else can tell from the folder that they changed. Each setup
//! writes a new random id beside it, `remotes/<name>.setup`, which says nothing
//! but that. The connector's lock is held for every write, and the journal puts
//! it back with the settings.

use std::path::{Path, PathBuf};

use tasqx_core::{remote, ApiError};

use super::connector::remote_error;
use super::io_error;
use super::state::read_if_present;

pub(super) fn setup_id_path(store: &Path, connector: &str) -> Result<PathBuf, ApiError> {
    let dir = remote::state_dir(store, connector).map_err(remote_error)?;
    Ok(dir.with_file_name(format!("{connector}.setup")))
}

/// `None` for settings from before setups wrote one.
pub(super) fn setup_id(store: &Path, connector: &str) -> Result<Option<String>, ApiError> {
    let id = read_if_present(&setup_id_path(store, connector)?)?;
    let id = id.map(|id| String::from_utf8_lossy(&id).trim().to_string());
    Ok(id.filter(|id| !id.is_empty()))
}

/// Say that the settings of `connector` are from a new setup.
pub(super) fn renew(store: &Path, connector: &str) -> Result<(), ApiError> {
    let mut id = [0u8; 16];
    getrandom::fill(&mut id)
        .map_err(|e| ApiError::internal(format!("sync: no randomness from the OS: {e}")))?;
    let id: String = id.iter().map(|byte| format!("{byte:02x}")).collect();
    let path = setup_id_path(store, connector)?;
    tasqx_core::atomic_file::write_atomic(&path, id.as_bytes(), Some(0o600))
        .map_err(io_error(format!("cannot write {}", path.display())))
}
