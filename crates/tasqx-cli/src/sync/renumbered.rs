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
        let id = id_of(moved)?;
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
    /// The record of the sync before this one.
    earlier: Option<Renumbered>,
    /// Each task that got another number here and still has it: `{id, from,
    /// to}` as `store.import` answers it (D177), over every merge so far.
    pub(super) tasks: Vec<Value>,
    /// The ids of `tasks` as last written.
    kept: HashSet<String>,
    /// Why the last write of `tasks` failed.
    unwritten: Option<String>,
}

impl Record {
    /// `before` is the state the sync begins with.
    pub(super) fn new(store: &Path, before: State) -> Record {
        Record {
            path: state_path(store),
            earlier: before.renumbered.clone(),
            state: before,
            tasks: Vec::new(),
            kept: HashSet::new(),
            unwritten: None,
        }
    }

    /// Add what one `store.import` renumbered and write it. What that merge
    /// folded away (D191), its own or of a merge before it, goes out; with no
    /// task left this sync moved nothing, and the earlier record is back. A
    /// write that fails is no reason to stop the sync: it is tried again at
    /// the end.
    pub(super) fn add(&mut self, imported: &Value) {
        let list = |key: &str| imported.get(key).and_then(Value::as_array);
        let folded = list("deduplicated").into_iter().flatten();
        let folded: HashSet<_> = folded.filter_map(|d| d["dropped_id"].as_str()).collect();
        let stays = |m: &Value| id_of(m).is_some_and(|id| !folded.contains(id));
        let before = self.tasks.len();
        self.tasks.retain(stays);
        let left = self.tasks.len();
        let moved = list("renumbered").into_iter().flatten();
        self.tasks.extend(moved.filter(|m| stays(m)).cloned());
        if left < before || self.tasks.len() > left {
            self.state.renumbered = if self.tasks.is_empty() {
                self.earlier.clone()
            } else {
                Some(Renumbered::now(self.tasks.clone()))
            };
            self.write_moved();
        }
    }

    fn write_moved(&mut self) {
        self.unwritten = match write_state(&self.path, &self.state) {
            Ok(()) => {
                let ids = self.tasks.iter().filter_map(id_of);
                self.kept = ids.map(str::to_string).collect();
                None
            }
            Err(e) => Some(e.message),
        };
    }

    /// The sync ended well, with the remote at `version`.
    pub(super) fn synced(&mut self, version: &str) -> Result<(), ApiError> {
        self.state.version = Some(version.to_string());
        self.state.synced_at = Some(crate::clock::now().to_string());
        write_state(&self.path, &self.state)
    }

    /// The sync ended badly: write once more what could not be written before.
    pub(super) fn failed(&mut self) {
        if self.unwritten.is_some() {
            self.write_moved();
        }
    }

    /// What a sync that ended in `error` answers. Its `data` holds the tasks
    /// that got another number, each with whether the record has it (`kept`),
    /// and its words say where to read them. The rows that are not kept are
    /// for the caller to print: nothing will name them again.
    ///
    /// An error can hold a snapshot's version, the connector's word, so its
    /// text is cleaned.
    pub(super) fn explain(&self, be: &mut Backend, error: ApiError) -> ApiError {
        let message = crate::render::san(&error.message);
        let mut moved = named(be, &self.tasks);
        if moved.is_empty() {
            return ApiError { message, ..error };
        }
        let mut lost = 0;
        for m in &mut moved {
            let kept = id_of(m).is_some_and(|id| self.kept.contains(id));
            m["kept"] = json!(kept);
            lost += usize::from(!kept);
        }
        let where_to_read = self.where_to_read(moved.len(), lost, &message);
        let data = error.data.filter(Value::is_object);
        let mut data = data.unwrap_or_else(|| json!({}));
        data["renumbered"] = json!(moved);
        let message = format!("{message}. What was merged gave {where_to_read}");
        ApiError::new(error.code, message, Some(data))
    }

    /// How many of `all` moved tasks the status names, and why not the rest,
    /// unless `said` holds that reason already.
    fn where_to_read(&self, all: usize, lost: usize, said: &str) -> String {
        let why = self.unwritten.as_deref().map(crate::render::san);
        let why = why.filter(|why| !said.contains(why.as_str()));
        let why = why.map(|why| format!(" ({why})")).unwrap_or_default();
        let gave = match all {
            1 => "1 task another number here".to_string(),
            n => format!("{n} tasks another number here"),
        };
        const STATUS: &str = "`tasqx sync --status`";
        match lost {
            0 => format!("{gave}: {STATUS} names them"),
            n if n == all => format!("{gave}, which could not be kept for {STATUS}{why}"),
            n => {
                let kept = all - n;
                format!("{gave}. {STATUS} names {kept} of them, and {n} could not be kept{why}")
            }
        }
    }
}

fn id_of(moved: &Value) -> Option<&str> {
    moved.get("id")?.as_str()
}
