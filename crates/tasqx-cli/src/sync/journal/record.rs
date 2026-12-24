//! The file a setup's journal is, and what it holds.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use tasqx_core::ApiError;

use crate::sync::io_error;
use crate::sync::kept_in::KeptIn;

/// The files directly in a connector's folder, by name.
pub(super) type Files = BTreeMap<String, Vec<u8>>;

/// A file's bytes, `None` when it was not there.
pub(super) type Saved = Option<Vec<u8>>;

/// What one setup found before it changed anything.
pub(super) struct Record {
    pub(super) connector: String,
    /// Where its folder is: a tasqx up to 0.19.0 set up the shared one.
    pub(super) kept_in: KeptIn,
    /// `None` once they are put back.
    pub(super) files: Option<Files>,
    /// The id of the last setup, put back together with them. `None` when the
    /// record does not speak of it: 0.18.0 and older know no id, and one that a
    /// later version left stays (D374).
    pub(super) setup_id: Option<Saved>,
    /// The id of the setup under way, which its state will have. `None` in the
    /// record of a tasqx up to 0.19.0.
    pub(super) becomes: Option<String>,
    pub(super) key: Saved,
    pub(super) state: Saved,
}

impl Record {
    /// The folder where the connector keeps the settings of `store`.
    pub(super) fn dir(&self, store: &Path) -> Result<PathBuf, ApiError> {
        self.kept_in.dir(store, &self.connector)
    }

    pub(super) fn write(&self, path: &Path) -> Result<(), ApiError> {
        let body = format!("{:#}\n", self.to_json());
        tasqx_core::atomic_file::write_atomic(path, body.as_bytes(), Some(0o600))
            .map_err(io_error(format!("cannot write {}", path.display())))
    }

    fn to_json(&self) -> Value {
        let mut record = json!({
            self.kept_in.key(): self.connector,
            "files": self.files,
            "key": self.key,
            "state": self.state,
        });
        if let Some(id) = &self.setup_id {
            record["setup_id"] = json!(id);
        }
        if let Some(id) = &self.becomes {
            record["becomes"] = json!(id);
        }
        record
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
        let (kept_in, connector) = KeptIn::read(&v)?;
        Some(Record {
            connector,
            kept_in,
            files: files(v.get("files")?)?,
            setup_id: match v.get("setup_id") {
                Some(id) => Some(saved(id)?),
                None => None,
            },
            becomes: v.get("becomes").and_then(Value::as_str).map(Into::into),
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
