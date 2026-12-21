//! What a setup found before it changed anything, so that one which fails
//! halfway puts the previous connection back (D337).

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use tasqx_core::ApiError;

use super::io_error;
use super::state::{read_key, write_key};

/// The files directly in a connector's state folder, with their bytes.
type Files = BTreeMap<OsString, Vec<u8>>;

/// The connector's own settings (its state folder, which `configure`
/// rewrites) and this store's sync passphrase, as they were.
pub(super) struct Previous {
    connector_dir: PathBuf,
    files: Files,
    key_path: PathBuf,
    key: Option<String>,
    name: String,
}

impl Previous {
    /// Read both. A file that cannot be read stops the setup here, before
    /// anything was written.
    pub(super) fn read(
        connector_dir: &Path,
        key_path: &Path,
        name: &str,
    ) -> Result<Self, ApiError> {
        Ok(Previous {
            files: files_in(connector_dir)?,
            connector_dir: connector_dir.to_path_buf(),
            key: read_key(key_path)?,
            key_path: key_path.to_path_buf(),
            name: name.to_string(),
        })
    }

    /// Whether the connector's settings are what they were: the same folder
    /// or bucket set up again.
    pub(super) fn connector_unchanged(&self) -> Result<bool, ApiError> {
        Ok(files_in(&self.connector_dir)? == self.files)
    }

    /// Put the connector's settings back, and the passphrase when this setup
    /// had already replaced it, and answer `failed`. When that fails too, the
    /// answer says so and what to do.
    pub(super) fn put_back(&self, failed: ApiError, key_written: bool) -> ApiError {
        let key = || match &self.key {
            _ if !key_written => Ok(()),
            Some(key) => write_key(&self.key_path, key),
            None => remove_if_present(&self.key_path),
        };
        match self.put_back_files().and_then(|()| key()) {
            Ok(()) => failed,
            Err(e) => ApiError {
                message: format!(
                    "{}. What was there could not be put back either ({}): run `tasqx sync \
                     setup {}` again with the settings and the passphrase you had",
                    failed.message, e.message, self.name
                ),
                ..failed
            },
        }
    }

    fn put_back_files(&self) -> Result<(), ApiError> {
        for name in files_in(&self.connector_dir)?.keys() {
            if !self.files.contains_key(name) {
                remove_if_present(&self.connector_dir.join(name))?;
            }
        }
        for (name, bytes) in &self.files {
            let path = self.connector_dir.join(name);
            tasqx_core::atomic_file::write_atomic(&path, bytes, Some(0o600))
                .map_err(io_error(format!("cannot write {}", path.display())))?;
        }
        Ok(())
    }
}

/// The regular files directly in `dir`; none when it does not exist.
fn files_in(dir: &Path) -> Result<Files, ApiError> {
    let cannot = |e| io_error(format!("cannot read {}", dir.display()))(e);
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Files::new()),
        Err(e) => return Err(cannot(e)),
    };
    let mut files = Files::new();
    for entry in entries {
        let path = entry.map_err(cannot)?.path();
        if path.is_file() {
            let bytes = std::fs::read(&path).map_err(cannot)?;
            files.insert(path.file_name().unwrap_or_default().to_owned(), bytes);
        }
    }
    Ok(files)
}

fn remove_if_present(path: &Path) -> Result<(), ApiError> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            Err(io_error(format!("cannot remove {}", path.display()))(e))
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::scratch;
    use super::*;

    #[test]
    fn put_back_restores_the_connector_files_and_a_replaced_key() {
        let dir = scratch("previous");
        let (connector, key) = (
            dir.join("remotes").join("dir"),
            dir.join("tasks.db.sync.key"),
        );
        std::fs::create_dir_all(&connector).unwrap();
        std::fs::write(connector.join("config.json"), "old").unwrap();
        write_key(&key, "old passphrase").unwrap();
        let previous = Previous::read(&connector, &key, "dir").unwrap();
        assert!(previous.connector_unchanged().unwrap());

        std::fs::write(connector.join("config.json"), "new").unwrap();
        std::fs::write(connector.join("extra.json"), "new").unwrap();
        write_key(&key, "new passphrase").unwrap();
        assert!(!previous.connector_unchanged().unwrap());
        let e = previous.put_back(ApiError::internal("it failed"), true);
        assert_eq!(e.message, "it failed");
        assert!(previous.connector_unchanged().unwrap());
        assert_eq!(read_key(&key).unwrap().as_deref(), Some("old passphrase"));
    }

    #[test]
    fn a_put_back_that_fails_says_what_to_do() {
        let dir = scratch("previous-fails");
        let key = dir.join("tasks.db.sync.key");
        let previous = Previous::read(&dir.join("none"), &key, "dir").unwrap();
        std::fs::create_dir(&key).unwrap();
        let e = previous.put_back(ApiError::internal("it failed"), true);
        assert!(
            e.message.starts_with("it failed. What was there"),
            "{}",
            e.message
        );
        assert!(e.message.ends_with(
            "run `tasqx sync setup dir` again with the settings and the passphrase you had"
        ));
    }
}
