//! What a store keeps beside itself to sync: its state file and its key file.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use tasqx_core::ApiError;

use crate::backend::Backend;

use super::io_error;
use super::kept_in::KeptIn;
use super::renumbered::Renumbered;

/// The store the backend writes to. Through a daemon that is the daemon's
/// file, which only the daemon can name (`core.capabilities.store`, D74) —
/// `$TASQX_DB`, when set, names that same file (D204), and the connector's state and this
/// store's sync state must sit beside the store that is actually synced.
pub(crate) fn store_path(be: &mut Backend) -> Result<PathBuf, ApiError> {
    let caps = be.call("core.capabilities", &json!({}))?;
    caps.get("store")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| {
            ApiError::bad_request(
                "sync: cannot tell which file this store is (an in-memory store, or a daemon \
                 too old to say), so there is nowhere to keep its sync state",
            )
        })
}

/// Where this store's sync state lives: a file beside the store, named after
/// it, so it follows `$TASQX_DB` exactly as the store does and two stores in
/// one directory keep two states.
pub(crate) fn state_path(store: &Path) -> PathBuf {
    beside(store, ".sync.json")
}

/// The file beside the store named after it with `suffix`.
pub(super) fn beside(store: &Path, suffix: &str) -> PathBuf {
    let mut name = store.file_name().unwrap_or_default().to_os_string();
    name.push(suffix);
    store.with_file_name(name)
}

/// The file whose lock a sync, a setup and a disconnect of this store hold
/// (D337). Empty; only its lock matters.
pub(super) fn lock_path(store: &Path) -> PathBuf {
    beside(store, ".sync.lock")
}

/// The record of a setup under way (D337), there only while one runs or after
/// one was killed.
pub(super) fn journal_path(store: &Path) -> PathBuf {
    beside(store, ".sync.setup")
}

/// The files in `store`'s directory that are named as [`beside`] names one with
/// `suffix`, of whichever store.
pub(super) fn files_beside(store: &Path, suffix: &str) -> Result<Vec<PathBuf>, ApiError> {
    let dir = match store.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir,
        _ => Path::new("."),
    };
    let cannot = |e| io_error(format!("cannot read {}", dir.display()))(e);
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).map_err(cannot)? {
        let path = entry.map_err(cannot)?.path();
        let name = path.file_name().unwrap_or_default();
        if name.as_encoded_bytes().ends_with(suffix.as_bytes()) {
            found.push(path);
        }
    }
    Ok(found)
}

/// This store's remote and its last successful sync. `sync setup` writes the
/// connector with no version; a sync fills the other two in, and `renumbered`
/// when it changed numbers here, which stays until another sync does. `event`
/// is the last one in the store's log that the remote holds: what comes after it
/// is what an automatic sync has to push (D366). `settings` marks where it
/// syncs, so that one only goes where a person has synced or set up. `setup` is
/// the id of the setup that it is from, for a store with a folder of its own
/// ([`super::own`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct State {
    pub(crate) connector: String,
    pub(crate) kept_in: KeptIn,
    pub(crate) setup: Option<String>,
    pub(crate) version: Option<String>,
    pub(crate) synced_at: Option<String>,
    pub(crate) event: Option<String>,
    pub(crate) settings: Option<String>,
    pub(crate) renumbered: Option<Renumbered>,
}

impl State {
    /// The folder where the connector keeps the settings of `store`.
    pub(super) fn dir(&self, store: &Path) -> Result<PathBuf, ApiError> {
        self.kept_in.dir(store, &self.connector)
    }
}

/// The state, or `None` when there is no state file. A file that cannot be
/// read, or does not hold a valid state, is an error naming it: reading it as
/// "not set up" would send the user to set up again.
pub(crate) fn read_state(path: &Path) -> Result<Option<State>, ApiError> {
    let Some(bytes) = read_if_present(path)? else {
        return Ok(None);
    };
    let corrupt = |why: &str| {
        ApiError::internal(format!(
            "sync: {} is not a valid sync state ({why}); fix or remove it",
            path.display()
        ))
    };
    let v: Value = serde_json::from_slice(&bytes).map_err(|e| corrupt(&e.to_string()))?;
    let field = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
    let (kept_in, connector) =
        KeptIn::read(&v).ok_or_else(|| corrupt("no valid `own_connector` or `connector`"))?;
    Ok(Some(State {
        connector,
        kept_in,
        setup: field("setup"),
        version: field("version"),
        synced_at: field("synced_at"),
        event: field("event"),
        settings: field("settings"),
        renumbered: Renumbered::read(&v),
    }))
}

/// The file's bytes, `None` when it does not exist, and any other failure an
/// error naming the file.
pub(super) fn read_if_present(path: &Path) -> Result<Option<Vec<u8>>, ApiError> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(io_error(format!("cannot read {}", path.display()))(e)),
    }
}

/// Write the state whole or not at all.
pub(super) fn write_state(path: &Path, state: &State) -> Result<(), ApiError> {
    let mut body = json!({
        state.kept_in.key(): state.connector,
        "version": state.version,
        "synced_at": state.synced_at,
    });
    if let Some(setup) = &state.setup {
        body["setup"] = json!(setup);
    }
    if let Some(event) = &state.event {
        body["event"] = json!(event);
    }
    if let Some(settings) = &state.settings {
        body["settings"] = json!(settings);
    }
    if let Some(last) = &state.renumbered {
        last.put(&mut body);
    }
    tasqx_core::atomic_file::write_atomic(path, format!("{body:#}\n").as_bytes(), None)
        .map_err(io_error(format!("cannot write {}", path.display())))
}

/// Where this store's sync passphrase lives: beside the store and its
/// `.sync.json`, never inside it, so the state file can be read, printed or
/// copied without carrying the key.
pub(crate) fn key_path(store: &Path) -> PathBuf {
    beside(store, ".sync.key")
}

/// The passphrase, or `None` when there is no key file or it is empty. A key
/// file that cannot be read is an error naming it, never "no key": that answer
/// sends the user to set up again, which mints a key the other machines refuse.
pub(crate) fn read_key(path: &Path) -> Result<Option<String>, ApiError> {
    let Some(bytes) = read_if_present(path)? else {
        return Ok(None);
    };
    let text = String::from_utf8(bytes)
        .map_err(|_| ApiError::internal(format!("sync: {} is not valid UTF-8", path.display())))?;
    Ok((!text.is_empty()).then_some(text))
}

/// Write the passphrase whole, readable by this user alone: on Unix the file
/// is created 0600, so it never exists with a wider mode.
pub(super) fn write_key(path: &Path, passphrase: &str) -> Result<(), ApiError> {
    tasqx_core::atomic_file::write_atomic(path, passphrase.as_bytes(), Some(0o600))
        .map_err(io_error(format!("cannot write {}", path.display())))
}

#[cfg(test)]
mod tests {
    use super::super::facts::Facts;
    use super::super::tests::scratch;
    use super::*;

    #[test]
    fn the_key_sits_beside_the_store_owner_only_and_round_trips() {
        let dir = scratch("key");
        let path = key_path(&dir.join("tasks.db"));
        assert_eq!(path, dir.join("tasks.db.sync.key"));
        assert_eq!(read_key(&path).unwrap(), None);
        write_key(&path, "first").unwrap();
        write_key(&path, "second").unwrap();
        assert_eq!(read_key(&path).unwrap().as_deref(), Some("second"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600, "{mode:o}");
        }
        std::fs::write(&path, "").unwrap();
        assert_eq!(
            read_key(&path).unwrap(),
            None,
            "an empty key file is no key"
        );
    }

    #[test]
    fn state_sits_beside_the_store_and_round_trips() {
        let dir = scratch("state");
        let path = state_path(&dir.join("tasks.db"));
        assert_eq!(path, dir.join("tasks.db.sync.json"));
        let s = State {
            connector: "dir".into(),
            kept_in: KeptIn::Own,
            setup: Some("i".into()),
            version: Some("abc".into()),
            synced_at: Some("2026-09-27T10:00:00Z".into()),
            event: Some("e".into()),
            settings: Some("s".into()),
            renumbered: Some(Renumbered {
                at: "2026-09-27T10:00:00Z".into(),
                open: true,
                facts: Facts::read(&json!({
                "renumbered": [{"id": "t", "from": 1, "to": 2}],
                "notes_renumbered": [{"id": "n", "from": 3, "to": 4}],
                "deduplicated": [{"dropped": 5, "dropped_id": "d", "kept": 6, "kept_id": "k"}],
                })),
            }),
        };
        write_state(&path, &s).unwrap();
        assert_eq!(read_state(&path).unwrap(), Some(s));
        let set_up_only = State {
            connector: "r2".into(),
            kept_in: KeptIn::Shared,
            setup: None,
            version: None,
            synced_at: None,
            event: None,
            settings: None,
            renumbered: None,
        };
        write_state(&path, &set_up_only).unwrap();
        assert_eq!(read_state(&path).unwrap(), Some(set_up_only));
    }
}
