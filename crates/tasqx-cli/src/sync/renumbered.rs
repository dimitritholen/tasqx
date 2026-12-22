//! The record of the last sync that changed numbers on this machine (D349,
//! D355). The number may be all a person wrote down and a sync can run with
//! nobody watching, so what it said stays readable.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use tasqx_core::ApiError;

use crate::backend::Backend;

use super::changed::Changed;
use super::facts::{Facts, Given};
use super::naming;
use super::run_loop::Synced;
use super::state::{state_path, write_state, State};

/// The last sync that changed a number: when, and what its merges did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Renumbered {
    pub(crate) at: String,
    /// That sync has not finished: it failed or was killed, or it is running.
    /// The next one goes on from this record; one that finished is replaced.
    pub(crate) open: bool,
    pub(crate) facts: Facts,
}

impl Renumbered {
    /// The record in a state file. One that does not read as a record is none:
    /// it is not worth the connection the rest of the file holds.
    pub(super) fn read(state: &Value) -> Option<Renumbered> {
        let facts = Facts::read(state);
        let at = state.get("renumbered_at")?.as_str()?.to_string();
        let open = state["renumbered_open"] == true;
        (!facts.0.is_empty()).then_some(Renumbered { at, open, facts })
    }

    /// Put the record into the state file's object.
    pub(super) fn put(&self, state: &mut Value) {
        self.facts.0.put(state);
        state["renumbered_at"] = json!(self.at);
        if self.open {
            state["renumbered_open"] = json!(true);
        }
    }

    /// Put what there is to say of it into the answer of `sync --status`: no
    /// key of it when there is nothing.
    pub(super) fn tell(&self, be: &mut Backend, status: &mut Value) {
        let lines = naming::lines(be, &self.facts);
        if !lines.is_empty() {
            lines.put(status);
            status["renumbered_at"] = json!(self.at);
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
    /// The record of the last sync that finished.
    earlier: Option<Renumbered>,
    /// What every merge so far did, those of a sync that did not finish too.
    pub(super) facts: Facts,
    given: Given,
    /// What the status said when this sync began of one that did not finish,
    /// and since when.
    known: (Changed, Option<String>),
    /// What there is to say of `facts`, as last decided.
    said: Changed,
    /// `facts` as last written.
    kept: Facts,
    /// Why the last write of `facts` failed.
    unwritten: Option<String>,
}

impl Record {
    /// `before` is the state the sync begins with.
    pub(super) fn new(store: &Path, before: State) -> Record {
        let last = before.renumbered.clone();
        let (open, since, earlier) = match last {
            Some(last) if last.open => (last.facts, Some(last.at), None),
            closed => (Facts::default(), None, closed),
        };
        Record {
            path: state_path(store),
            earlier,
            state: before,
            kept: open.clone(),
            facts: open,
            given: Given::new(),
            known: (Changed::default(), since),
            said: Changed::default(),
            unwritten: None,
        }
    }

    /// Before the first merge: what a sync that did not finish has said, so
    /// this one does not say it again.
    pub(super) fn begin(&mut self, be: &mut Backend) {
        self.known.0 = naming::lines(be, &self.facts);
        self.said = self.known.0.clone();
    }

    /// Add what one `store.import` changed and write it. A write that fails is
    /// no reason to stop the sync: it is tried again at the end.
    pub(super) fn add(&mut self, be: &mut Backend, imported: &Value) {
        let before = self.facts.clone();
        self.facts.add(imported, &mut self.given);
        if self.facts != before {
            self.decide(be);
            self.write_facts();
        }
    }

    /// Read off the store what there is to say. When that is nothing, the
    /// earlier record is back. The day is a new one only when what is said
    /// changed: a retry folds the same copy again, which nobody sees.
    fn decide(&mut self, be: &mut Backend) {
        let said = naming::lines(be, &self.facts);
        let last = self.state.renumbered.take().map(|last| last.at);
        let at = if said.says(&self.known.0) {
            self.known.1.clone()
        } else if said.says(&self.said) {
            last
        } else {
            None
        };
        self.state.renumbered = if said.is_empty() {
            self.earlier.clone()
        } else {
            Some(Renumbered {
                at: at.unwrap_or_else(|| crate::clock::now().to_string()),
                open: true,
                facts: self.facts.clone(),
            })
        };
        self.said = said;
    }

    fn write_facts(&mut self) {
        self.unwritten = match write_state(&self.path, &self.state) {
            Ok(()) => {
                self.kept = self.facts.clone();
                None
            }
            Err(e) => Some(e.message),
        };
    }

    /// The sync ended well: its record is closed.
    pub(super) fn synced(&mut self, be: &mut Backend, synced: &Synced) -> Result<(), ApiError> {
        self.decide(be);
        if let Some(last) = &mut self.state.renumbered {
            last.open = false;
        }
        self.state.version = Some(synced.version.clone());
        self.state.event = Some(synced.event.clone());
        self.state.synced_at = Some(crate::clock::now().to_string());
        write_state(&self.path, &self.state)
    }

    /// The sync ended badly: write once more what could not be written before.
    pub(super) fn failed(&mut self) {
        if self.unwritten.is_some() {
            self.write_facts();
        }
    }

    /// What this sync has to say: each number that changed, but not what a sync
    /// that did not finish said before it.
    pub(super) fn news(&self, be: &mut Backend) -> Changed {
        naming::lines(be, &self.facts).beyond(&self.known.0)
    }

    /// What a sync that ended in `error` answers. Its `data` holds every number
    /// that changed, each with whether the record has it, and its words
    /// say where to read them. The rows that are not kept are for the caller to
    /// print: nothing will name them again.
    ///
    /// Its text is cleaned, and keeps its lines: the way out of two passphrases
    /// is a list. A word of the connector in it was put on one line before.
    pub(super) fn explain(&self, be: &mut Backend, error: ApiError) -> ApiError {
        let message = crate::render::san_multiline(&error.message);
        let changed = self.news(be);
        if changed.is_empty() {
            return ApiError { message, ..error };
        }
        let changed = changed.marked(&naming::lines(be, &self.kept));
        let where_to_read = self.where_to_read(&changed, &message);
        let data = error.data.filter(Value::is_object);
        let mut data = data.unwrap_or_else(|| json!({}));
        changed.put(&mut data);
        let message = format!(
            "{}. What was merged {where_to_read}",
            message.trim_end_matches('.')
        );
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
