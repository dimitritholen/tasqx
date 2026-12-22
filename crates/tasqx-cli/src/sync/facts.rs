//! What the merges of a sync did to the numbers on this machine, as they
//! answered it: which task or note came with which number, and which task went
//! into which. Nothing is decided here. A later merge can bring a folded task
//! back or fold the one it went into, so what there is to say is read off the
//! store at the end ([`super::naming`]).
//!
//! None of it holds a title or a note's text: it is written to the state file,
//! and other users of the machine may read that and not the store.

use std::collections::HashSet;

use serde_json::{json, Value};

use super::changed::Changed;

/// On a fold: this sync gave out the dropped number itself, so nobody can have
/// noted it. The fold still leads from one task to the other, for which one is
/// enough: each replay of it can give the copy another number.
const GIVEN: &str = "given";

/// The numbers one run of `sync` gave out, each with the task that has it. A
/// fold ends that: the same task with the same number after it has the number on
/// another machine, where somebody can have noted it.
pub(super) type Given = HashSet<(Value, Value)>;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Facts(pub(crate) Changed);

impl Facts {
    pub(super) fn read(from: &Value) -> Facts {
        Facts(Changed::read(from))
    }

    /// Add what one `store.import` answered. One that says again what is known
    /// changes nothing.
    pub(super) fn add(&mut self, imported: &Value, given: &mut Given) {
        let Changed {
            tasks,
            notes,
            folds,
        } = Changed::read(imported);
        given.extend(tasks.iter().map(|m| (m["id"].clone(), m["to"].clone())));
        tasks.iter().for_each(|m| moved(&mut self.0.tasks, m));
        notes.iter().for_each(|m| moved(&mut self.0.notes, m));
        for fold in &folds {
            let own = (fold["dropped_id"].clone(), fold["dropped"].clone());
            self.fold(fold, given.remove(&own));
        }
    }

    fn fold(&mut self, fold: &Value, given: bool) {
        let folds = &mut self.0.folds;
        let gone = |f: &Value| f["dropped_id"] == fold["dropped_id"];
        let known = |f: &Value| gone(f) && (given || f["dropped"] == fold["dropped"]);
        if let Some(hidden) = folds.iter_mut().find(|f| gone(f) && f[GIVEN] == true) {
            if !given {
                name(hidden, &fold["dropped"]);
            }
        } else if !folds.iter().any(known) {
            let mut new = fold.clone();
            if given {
                new[GIVEN] = json!(true);
            }
            folds.push(new);
        }
        // A task that came back can go into another one the next time.
        for known in folds.iter_mut().filter(|f| gone(f)) {
            known["kept_id"] = fold["kept_id"].clone();
            known["kept"] = fold["kept"].clone();
        }
    }

    /// The fold that took the task `id` away, if one did.
    pub(super) fn fold_of(&self, id: &Value) -> Option<&Value> {
        self.0.folds.iter().find(|f| f["dropped_id"] == *id)
    }

    /// The folds whose dropped number somebody can have noted.
    pub(super) fn noted_folds(&self) -> impl Iterator<Item = &Value> {
        self.0.folds.iter().filter(|f| f[GIVEN] != true)
    }
}

/// The fold that only led the way took a number somebody can have noted.
fn name(fold: &mut Value, dropped: &Value) {
    fold["dropped"] = dropped.clone();
    if let Some(fold) = fold.as_object_mut() {
        fold.remove(GIVEN);
    }
}

/// One task or note that came with `from` has `to` here now. No title or text.
fn moved(list: &mut Vec<Value>, moved: &Value) {
    let same = |m: &&mut Value| m["id"] == moved["id"] && m["from"] == moved["from"];
    match list.iter_mut().find(same) {
        Some(known) => known["to"] = moved["to"].clone(),
        None => list.push(json!({
            "id": moved["id"], "from": moved["from"], "to": moved["to"],
        })),
    }
}
