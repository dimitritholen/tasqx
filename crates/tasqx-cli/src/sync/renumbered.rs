//! The record of the last sync that changed numbers on this machine (D349,
//! D355). The number may be all a person wrote down and a sync can run with
//! nobody watching, so what it said stays readable.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use tasqx_core::ApiError;

use crate::backend::Backend;

use super::changed::Changed;
use super::state::{state_path, write_state, State};

/// The last sync that changed a number: when, and every number it changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Renumbered {
    pub(crate) at: String,
    pub(crate) changed: Changed,
}

impl Renumbered {
    /// The record of `changed`, stamped now.
    pub(super) fn now(changed: Changed) -> Renumbered {
        let at = crate::clock::now().to_string();
        Renumbered { at, changed }
    }

    /// The record in a state file. One that does not read as a record is none:
    /// it is not worth the connection the rest of the file holds.
    pub(super) fn read(state: &Value) -> Option<Renumbered> {
        let changed = Changed::read(state);
        let at = state.get("renumbered_at")?.as_str()?.to_string();
        (!changed.is_empty()).then_some(Renumbered { at, changed })
    }

    /// Put the lists and the time into `out`, an object: the state file and the
    /// answer of `sync --status` spell it the same way, and neither has a key
    /// of it when there is nothing to name.
    pub(super) fn put(&self, out: &mut Value) {
        if !self.changed.is_empty() {
            self.changed.put(out);
            out["renumbered_at"] = json!(self.at);
        }
    }

    /// The same record with names to show, as [`Changed::named`] finds them.
    pub(super) fn named(&self, be: &mut Backend) -> Renumbered {
        Renumbered {
            at: self.at.clone(),
            changed: self.changed.named(be),
        }
    }
}

/// The state of a store while it syncs, and what this sync has changed so
/// far. The merges stay when the sync fails or is killed after them, and the
/// next one finds those rows known, so each is recorded straight away.
#[derive(Debug)]
pub(super) struct Record {
    path: PathBuf,
    pub(super) state: State,
    /// The record of the sync before this one.
    earlier: Option<Renumbered>,
    /// Every number this sync changed, over every merge so far.
    pub(super) changed: Changed,
    /// `changed` as last written.
    kept: Changed,
    /// Why the last write of `changed` failed.
    unwritten: Option<String>,
}

impl Record {
    /// `before` is the state the sync begins with.
    pub(super) fn new(store: &Path, before: State) -> Record {
        Record {
            path: state_path(store),
            earlier: before.renumbered.clone(),
            state: before,
            changed: Changed::default(),
            kept: Changed::default(),
            unwritten: None,
        }
    }

    /// Add what one `store.import` changed and write it. When nothing is left
    /// of what this sync changed, the earlier record is back. A write that
    /// fails is no reason to stop the sync: it is tried again at the end.
    pub(super) fn add(&mut self, imported: &Value) {
        let before = self.changed.clone();
        self.changed.add(imported);
        if self.changed != before {
            self.state.renumbered = if self.changed.is_empty() {
                self.earlier.clone()
            } else {
                Some(Renumbered::now(self.changed.clone()))
            };
            self.write_changed();
        }
    }

    fn write_changed(&mut self) {
        self.unwritten = match write_state(&self.path, &self.state) {
            Ok(()) => {
                self.kept = self.changed.clone();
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
            self.write_changed();
        }
    }

    /// What a sync that ended in `error` answers. Its `data` holds every number
    /// that changed, each with whether the record has it (`kept`), and its words
    /// say where to read them. The rows that are not kept are for the caller to
    /// print: nothing will name them again.
    ///
    /// An error can hold a snapshot's version, the connector's word, so its
    /// text is cleaned.
    pub(super) fn explain(&self, be: &mut Backend, error: ApiError) -> ApiError {
        let message = crate::render::san(&error.message);
        let changed = self.changed.marked(&self.kept).named(be);
        if changed.is_empty() {
            return ApiError { message, ..error };
        }
        let where_to_read = self.where_to_read(&changed, &message);
        let data = error.data.filter(Value::is_object);
        let mut data = data.unwrap_or_else(|| json!({}));
        changed.put(&mut data);
        let message = format!("{message}. What was merged {where_to_read}");
        ApiError::new(error.code, message, Some(data))
    }

    /// How many of the numbers in `changed` the status names, and why not the
    /// rest, unless `said` holds that reason already.
    fn where_to_read(&self, changed: &Changed, said: &str) -> String {
        let why = self.unwritten.as_deref().map(crate::render::san);
        let why = why.filter(|why| !said.contains(why.as_str()));
        let why = why.map(|why| format!(" ({why})")).unwrap_or_default();
        let all = changed.len();
        let did = match (changed.tasks.len() == all, all) {
            (true, 1) => "gave 1 task another number here".to_string(),
            (true, n) => format!("gave {n} tasks another number here"),
            (false, 1) => "changed 1 number here".to_string(),
            (false, n) => format!("changed {n} numbers here"),
        };
        const STATUS: &str = "`tasqx sync --status`";
        match changed.lost() {
            0 => format!("{did}: {STATUS} names them"),
            n if n == all => format!("{did}, which could not be kept for {STATUS}{why}"),
            n => {
                let kept = all - n;
                format!("{did}. {STATUS} names {kept} of them, and {n} could not be kept{why}")
            }
        }
    }
}
