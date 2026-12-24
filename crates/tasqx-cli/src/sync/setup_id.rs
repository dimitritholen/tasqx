//! Which setup the settings of a connector are from (D366). A connector keeps
//! them in files of its own choice, in a folder where it can keep other things
//! too, so nobody else can tell from the folder that they changed. Each setup
//! writes a new random id beside it, `<name>.setup`, which says nothing but that.
//! The state of a store with a folder of its own has the same one (D374).
//! The lock of the settings is held for every write, and the journal puts it
//! back with them.

use std::path::{Path, PathBuf};

use tasqx_core::ApiError;

use super::io_error;
use super::state::read_if_present;

/// Beside `settings`, the folder of the connector, whose name has no dot.
pub(super) fn setup_id_path(settings: &Path) -> PathBuf {
    settings.with_extension("setup")
}

/// `None` for settings from before setups wrote one.
pub(super) fn setup_id(settings: &Path) -> Result<Option<String>, ApiError> {
    let id = read_if_present(&setup_id_path(settings))?;
    let id = id.map(|id| String::from_utf8_lossy(&id).trim().to_string());
    Ok(id.filter(|id| !id.is_empty()))
}

/// Say that what is in the folder `settings` is from a new setup.
pub(super) fn renew(settings: &Path) -> Result<(), ApiError> {
    write(settings, &new()?)
}

/// An id that no setup has.
pub(super) fn new() -> Result<String, ApiError> {
    let mut id = [0u8; 16];
    getrandom::fill(&mut id)
        .map_err(|e| ApiError::internal(format!("sync: no randomness from the OS: {e}")))?;
    Ok(id.iter().map(|byte| format!("{byte:02x}")).collect())
}

pub(super) fn write(settings: &Path, id: &str) -> Result<(), ApiError> {
    let path = setup_id_path(settings);
    tasqx_core::atomic_file::write_atomic(&path, id.as_bytes(), Some(0o600))
        .map_err(io_error(format!("cannot write {}", path.display())))
}
