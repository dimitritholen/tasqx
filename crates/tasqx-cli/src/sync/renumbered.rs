//! The tasks a sync gave another number on this machine (D177), and the record
//! of the last time one did. The number may be all a person wrote down and a
//! sync can run with nobody watching, so what it said stays readable.
//!
//! The record holds no title: other users of the machine may read the state
//! file and not the store. [`named`] looks the titles up when they are shown.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use tasqx_core::{ApiError, ErrorCode};

use crate::backend::Backend;

use super::state::{state_path, write_state, State};

/// The last sync that renumbered something: when, and every task it moved, as
/// `{id, from, to}`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Renumbered {
    pub(crate) at: String,
    pub(crate) tasks: Vec<Value>,
}

impl Renumbered {
    /// The record of `tasks`, stamped now.
    pub(super) fn now(tasks: Vec<Value>) -> Renumbered {
        let at = crate::clock::now().to_string();
        Renumbered { at, tasks }
    }

    /// The record in a state file. One that does not read as a record is none:
    /// it is not worth the connection the rest of the file holds.
    pub(super) fn read(state: &Value) -> Option<Renumbered> {
        let tasks = state.get("renumbered")?.as_array()?.clone();
        let at = state.get("renumbered_at")?.as_str()?.to_string();
        (!tasks.is_empty()).then_some(Renumbered { at, tasks })
    }

    /// Put `tasks` and the time into `out`, an object: the state file and the
    /// answer of `sync --status` spell it the same way, and neither has the
    /// two keys when there is no task to name.
    pub(super) fn put(&self, tasks: &[Value], out: &mut Value) {
        if !tasks.is_empty() {
            out["renumbered"] = json!(tasks);
            out["renumbered_at"] = json!(self.at);
        }
    }
}

/// `tasks` with the title each has now. One this store no longer holds, or
/// that was folded into an older copy of itself (D191), is left out, because
/// no task has that number. If the store cannot answer, the entry stays
/// without a title: a moved number is never dropped for that.
pub(super) fn named(be: &mut Backend, tasks: &[Value]) -> Vec<Value> {
    let name = |moved: &Value| {
        let id = moved.get("id")?.as_str()?;
        let mut moved = moved.clone();
        match be.call("task.get", &json!({ "ref": id, "annotations_limit": 0 })) {
            Ok(task) => moved["title"] = task["title"].clone(),
            Err(e) if e.code == ErrorCode::NotFound => return None,
            Err(_) => {}
        }
        Some(moved)
    };
    tasks.iter().filter_map(name).collect()
}

/// The state of a store while it syncs, and what this sync has renumbered so
/// far. The merges stay when the sync fails or is killed after them, and the
/// next one finds those tasks known, so each is recorded straight away.
#[derive(Debug)]
pub(super) struct Record {
    path: PathBuf,
    pub(super) state: State,
    /// Each task that got another number here: `{id, from, to}` as
    /// `store.import` answers it (D177), summed over every merge.
    pub(super) tasks: Vec<Value>,
    /// Why the last write of `tasks` failed.
    lost: Option<String>,
}

impl Record {
    /// `before` is the state the sync begins with.
    pub(super) fn new(store: &Path, before: State) -> Record {
        Record {
            path: state_path(store),
            state: before,
            tasks: Vec::new(),
            lost: None,
        }
    }

    /// Add what one `store.import` renumbered and write it, unless that is
    /// nothing. An occurrence the same merge folded away is not in it. A write
    /// that fails is no reason to stop the sync: it is tried again at the end.
    pub(super) fn add(&mut self, imported: &Value) {
        let list = |key: &str| imported.get(key).and_then(Value::as_array);
        let folded = list("deduplicated").into_iter().flatten();
        let folded: HashSet<_> = folded.filter_map(|d| d["dropped_id"].as_str()).collect();
        let moved = list("renumbered").into_iter().flatten();
        let moved = moved.filter(|m| m["id"].as_str().is_some_and(|id| !folded.contains(id)));
        let known = self.tasks.len();
        self.tasks.extend(moved.cloned());
        if self.tasks.len() > known {
            self.state.renumbered = Some(Renumbered::now(self.tasks.clone()));
            self.write_moved();
        }
    }

    fn write_moved(&mut self) {
        let written = write_state(&self.path, &self.state);
        self.lost = written.err().map(|e| e.message);
    }

    /// The sync ended well, with the remote at `version`.
    pub(super) fn synced(&mut self, version: &str) -> Result<(), ApiError> {
        self.state.version = Some(version.to_string());
        self.state.synced_at = Some(crate::clock::now().to_string());
        write_state(&self.path, &self.state)
    }

    /// The sync ended badly: write once more what could not be written before.
    pub(super) fn failed(&mut self) {
        if self.lost.is_some() {
            self.write_moved();
        }
    }

    /// What a sync that ended in `error` answers. Its `data` holds the tasks
    /// that got another number, and its words say where to read them. When
    /// they could not be recorded it names every one of them itself, with the
    /// reason, because nothing will name them again.
    ///
    /// An error can hold a snapshot's version, the connector's word, so its
    /// text is cleaned.
    pub(super) fn explain(&self, be: &mut Backend, error: ApiError) -> ApiError {
        let said = crate::render::san(&error.message);
        let moved = named(be, &self.tasks);
        let gave = match moved.len() {
            0 => {
                return ApiError {
                    message: said,
                    ..error
                }
            }
            1 => "1 task".to_string(),
            n => format!("{n} tasks"),
        };
        let data = error.data.filter(Value::is_object);
        let mut data = data.unwrap_or_else(|| json!({}));
        data["renumbered"] = json!(moved);
        let rest = match &self.lost {
            None => ": `tasqx sync --status` names them".to_string(),
            Some(why) => {
                let why = crate::render::san(why);
                let why = if said.contains(&why) {
                    String::new()
                } else {
                    format!(" ({why})")
                };
                let words = crate::render::renumbered_words(&data).join("\n");
                format!(", which could not be kept for `tasqx sync --status`{why}:\n{words}")
            }
        };
        let message = format!("{said}. What was merged gave {gave} another number here{rest}");
        ApiError::new(error.code, message, Some(data))
    }
}
