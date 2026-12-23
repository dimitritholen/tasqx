//! Where a store syncs: its connector, and the place that this one keeps the
//! copy in. A setup shows it before it takes its place (D354).

use std::path::{Path, PathBuf};

use serde_json::Value;
use tasqx_core::remote::{self, Values};
use tasqx_core::ApiError;

use super::asking::{DIR, R2};
use super::connector::remote_error;
use super::join_code::USUAL_KEY;
use super::state::{read_state, state_path};

/// A connector and its place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Connection {
    pub(super) connector: String,
    pub(super) place: Place,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Place {
    Folder(PathBuf),
    Bucket {
        account: String,
        bucket: String,
        object_key: String,
    },
    /// Only its connector knows.
    Unknown,
}

impl Connection {
    /// The one that `store` has, `None` when it does not sync.
    pub(super) fn of(store: &Path) -> Result<Option<Connection>, ApiError> {
        let Some(state) = read_state(&state_path(store))? else {
            return Ok(None);
        };
        Connection::saved(store, &state.connector).map(Some)
    }

    /// The one that `connector` has settings for beside `store`.
    pub(super) fn saved(store: &Path, connector: &str) -> Result<Connection, ApiError> {
        let saved = saved_settings(store, connector)?;
        let text = |key: &str| saved.get(key).and_then(Value::as_str).map(str::to_string);
        Ok(Connection::new(connector, text))
    }

    /// The one that a setup with these answers makes.
    pub(super) fn with(connector: &str, values: &Values) -> Connection {
        Connection::new(connector, |key| values.get(key).cloned())
    }

    pub(super) fn to_folder(folder: &Path) -> Connection {
        Connection {
            connector: DIR.into(),
            place: Place::Folder(folder.to_path_buf()),
        }
    }

    fn new(connector: &str, setting: impl Fn(&str) -> Option<String>) -> Connection {
        let setting = |key: &str| {
            let value = setting(key)?.trim().to_string();
            (!value.is_empty()).then_some(value)
        };
        let bucket = || {
            Some(Place::Bucket {
                account: setting("account_id")?.to_ascii_lowercase(),
                bucket: setting("bucket")?,
                object_key: setting("object_key").unwrap_or_else(|| USUAL_KEY.into()),
            })
        };
        let place = match connector {
            DIR => setting("path").map(|path| Place::Folder(path.into())),
            R2 => bucket(),
            _ => None,
        };
        Connection {
            connector: connector.to_string(),
            place: place.unwrap_or(Place::Unknown),
        }
    }

    /// Whether both lead to one copy. Two that nobody can tell apart do not.
    pub(super) fn is_the_same_place_as(&self, other: &Connection) -> bool {
        match (&self.place, &other.place) {
            (Place::Folder(a), Place::Folder(b)) => a == b || is_one_folder(a, b),
            (Place::Unknown, _) | (_, Place::Unknown) => false,
            (a, b) => a == b,
        }
    }

    pub(super) fn folder(&self) -> Option<&Path> {
        match &self.place {
            Place::Folder(folder) => Some(folder),
            _ => None,
        }
    }
}

/// Two spellings of one folder: capitals on Windows, or a link.
fn is_one_folder(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

/// The settings that `dir` and `r2` keep, `null` when there are none to read.
/// The protocol has no verb that asks (D198), and the file holds no secret
/// (D199).
pub(crate) fn saved_settings(store: &Path, connector: &str) -> Result<Value, ApiError> {
    let dir = remote::state_dir(store, connector).map_err(remote_error)?;
    let bytes = std::fs::read(dir.join("config.json")).unwrap_or_default();
    Ok(serde_json::from_slice(&bytes).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::super::tests::scratch;
    use super::*;

    fn bucket(account: &str, bucket: &str, object_key: &str) -> Connection {
        let pairs = [
            ("account_id", account),
            ("bucket", bucket),
            ("object_key", object_key),
        ];
        Connection::with(R2, &pairs.map(|(k, v)| (k.into(), v.into())).into())
    }

    #[test]
    fn one_place_is_known_however_it_is_written() {
        let root = scratch("connection-same");
        std::fs::create_dir_all(root.join("a")).unwrap();
        let folder = |path: &Path| Connection::to_folder(path);
        let a = folder(&root.join("a"));
        assert!(a.is_the_same_place_as(&folder(&root.join("a/../a"))));
        assert!(!a.is_the_same_place_as(&folder(&root)));

        let r2 = bucket("AB12", "tasqx", "");
        assert!(r2.is_the_same_place_as(&bucket(" ab12", "tasqx", USUAL_KEY)));
        assert!(!r2.is_the_same_place_as(&bucket("ab12", "tasqx", "other")));
        assert!(!r2.is_the_same_place_as(&a));

        let git = Connection::with("git", &Values::new());
        assert!(!git.is_the_same_place_as(&git), "nobody can tell");
    }

    #[test]
    fn a_store_s_connection_is_read_from_its_state_and_the_connector_s_file() {
        let root = scratch("connection-of");
        let store = root.join("tasks.db");
        assert_eq!(Connection::of(&store).unwrap(), None);
        std::fs::write(state_path(&store), r#"{"connector":"dir"}"#).unwrap();
        let unread = Connection::of(&store).unwrap().unwrap();
        assert_eq!(unread.place, Place::Unknown);
        std::fs::create_dir_all(root.join("remotes/dir")).unwrap();
        std::fs::write(root.join("remotes/dir/config.json"), r#"{"path":"/box"}"#).unwrap();
        let there = Connection::to_folder(Path::new("/box"));
        assert_eq!(Connection::of(&store).unwrap(), Some(there));
    }
}
