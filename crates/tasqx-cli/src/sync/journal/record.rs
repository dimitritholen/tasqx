//! The file a setup's journal is: what it holds, and where the ones of the
//! stores in one directory are.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use tasqx_core::{remote, ApiError};

use crate::sync::io_error;

/// The files directly in a connector's folder, by name.
pub(super) type Files = BTreeMap<String, Vec<u8>>;

/// A file's bytes, `None` when it was not there.
pub(super) type Saved = Option<Vec<u8>>;

/// What one setup found before it changed anything.
pub(super) struct Record {
    pub(super) connector: String,
    /// `None` once they are put back.
    pub(super) files: Option<Files>,
    /// The id of the last setup, put back together with them.
    pub(super) setup_id: Saved,
    pub(super) key: Saved,
    pub(super) state: Saved,
}

impl Record {
    pub(super) fn write(&self, path: &Path) -> Result<(), ApiError> {
        let body = format!("{:#}\n", self.to_json());
        tasqx_core::atomic_file::write_atomic(path, body.as_bytes(), Some(0o600))
            .map_err(io_error(format!("cannot write {}", path.display())))
    }

    fn to_json(&self) -> Value {
        json!({
            "connector": self.connector,
            "files": self.files,
            "setup_id": self.setup_id,
            "key": self.key,
            "state": self.state,
        })
    }

    pub(super) fn from_json(bytes: &[u8]) -> Option<Record> {
        let v: Value = serde_json::from_slice(bytes).ok()?;
        let saved = |v: &Value| match v {
            Value::Null => Some(None),
            v => bytes_of(v).map(Some),
        };
        let files = |v: &Value| match v {
            Value::Null => Some(None),
            v => {
                let each = v.as_object()?.iter();
                each.map(|(k, v)| Some((k.clone(), bytes_of(v)?)))
                    .collect::<Option<_>>()
                    .map(Some)
            }
        };
        Some(Record {
            connector: v
                .get("connector")?
                .as_str()
                .filter(|c| remote::is_valid_name(c))?
                .into(),
            files: files(v.get("files")?)?,
            // A record of an older tasqx has none, and there was none then.
            setup_id: saved(&v["setup_id"])?,
            key: saved(v.get("key")?)?,
            state: saved(v.get("state")?)?,
        })
    }
}

/// A JSON array of bytes, as `json!` writes a `Vec<u8>`.
fn bytes_of(v: &Value) -> Option<Vec<u8>> {
    let each = |b: &Value| b.as_u64().and_then(|b| u8::try_from(b).ok());
    v.as_array()?.iter().map(each).collect()
}

/// The setup records in `store`'s directory, named as `journal_path` names them.
pub(super) fn records_beside(store: &Path) -> Result<Vec<PathBuf>, ApiError> {
    let dir = match store.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir,
        _ => Path::new("."),
    };
    let cannot = |e| io_error(format!("cannot read {}", dir.display()))(e);
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).map_err(cannot)? {
        let path = entry.map_err(cannot)?.path();
        let name = path.file_name().unwrap_or_default();
        if name.as_encoded_bytes().ends_with(b".sync.setup") {
            found.push(path);
        }
    }
    Ok(found)
}
