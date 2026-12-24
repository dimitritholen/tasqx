//! Where a connector keeps the settings of a store (D374).
//!
//! Both folders are derived from the store's path rather than resolved
//! separately, so they follow `$TASQX_DB` exactly as the store does: a scratch
//! store gets scratch connector state, and no dev build can reach the real
//! one's credentials.

use std::path::{Path, PathBuf};

use super::{checked, Error};

/// `<store>.sync.remotes/<remote>/` beside the store at `db_path`: the folder
/// that the connector of `remote` keeps for this store alone.
pub fn state_dir(db_path: &Path, remote: &str) -> Result<PathBuf, Error> {
    checked(remote)?;
    let mut folder = db_path.file_name().unwrap_or_default().to_os_string();
    folder.push(".sync.remotes");
    Ok(db_path.with_file_name(folder).join(remote))
}

/// `remotes/<remote>/` beside the store at `db_path`: the folder up to 0.19.0,
/// one for every store in that directory.
pub fn shared_state_dir(db_path: &Path, remote: &str) -> Result<PathBuf, Error> {
    checked(remote)?;
    let base = db_path.parent().unwrap_or(Path::new(""));
    Ok(base.join("remotes").join(remote))
}
