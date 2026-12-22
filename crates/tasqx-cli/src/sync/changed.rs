//! The numbers on this machine that a sync changed, summed over its merges.
//! None of the lists holds a title or a note's text: they are written to the
//! state file, and other users of the machine may read that and not the store.
//! [`Changed::named`] looks the words up when they are shown.

use std::collections::HashSet;

use serde_json::{json, Value};
use tasqx_core::engine::note_first_words;
use tasqx_core::ErrorCode;

use crate::backend::Backend;

const TASKS: &str = "renumbered";
const NOTES: &str = "notes_renumbered";
const FOLDS: &str = "deduplicated";

/// What changed, in the shapes `store.import` answers and under its keys.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Changed {
    /// Each task whose number here is not the one it came with: `{id, from,
    /// to}` (D177).
    pub(crate) tasks: Vec<Value>,
    /// The same for each quick-capture note (D241).
    pub(crate) notes: Vec<Value>,
    /// Each number that is gone, because its task was folded into another copy
    /// of the same occurrence (D191).
    pub(crate) folds: Vec<Value>,
    /// The numbers these merges gave out themselves. Not kept anywhere: one
    /// that is gone before the sync ends is one nobody can have noted.
    given: Vec<Value>,
}

impl Changed {
    fn lists(&self) -> [(&'static str, &Vec<Value>); 3] {
        [
            (TASKS, &self.tasks),
            (NOTES, &self.notes),
            (FOLDS, &self.folds),
        ]
    }

    pub(super) fn len(&self) -> usize {
        self.lists().iter().map(|(_, list)| list.len()).sum()
    }

    pub(super) fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The lists `from` holds. One that is not a list is empty, and an entry
    /// that names no task or note is left out.
    pub(super) fn read(from: &Value) -> Changed {
        let list = |key: &str, id: &str| {
            let all = from[key].as_array().into_iter().flatten();
            all.filter(|entry| entry[id].is_string()).cloned().collect()
        };
        Changed {
            tasks: list(TASKS, "id"),
            notes: list(NOTES, "id"),
            folds: list(FOLDS, "kept_id"),
            given: Vec::new(),
        }
    }

    /// Put each list that has an entry into `out`, an object.
    pub(super) fn put(&self, out: &mut Value) {
        for (key, list) in self.lists() {
            if !list.is_empty() {
                out[key] = json!(list);
            }
        }
    }

    /// Add what one `store.import` answered. A number that moves more than once
    /// is one entry, with its first and its last value, and one that ends where
    /// it began is none (D355).
    pub(super) fn add(&mut self, imported: &Value) {
        let list = |key: &str| imported[key].as_array().into_iter().flatten();
        self.given.extend(list(TASKS).map(|m| m["to"].clone()));
        self.tasks.extend(list(TASKS).cloned());
        self.notes.extend(list(NOTES).map(numbers_only));
        list(FOLDS).for_each(|fold| self.fold(fold));
        self.tasks.retain(|m| m["from"] != m["to"]);
        self.folds.retain(|f| f["dropped"] != f["kept"]);
        // A second snapshot can bring back what the first one folded away.
        once(&mut self.tasks, ["id", "from"]);
        once(&mut self.folds, ["dropped_id", "dropped"]);
    }

    /// One task went into another. Every number that led to the first now leads
    /// to the second, and its own is gone.
    fn fold(&mut self, fold: &Value) {
        let (gone, kept) = (&fold["dropped_id"], &fold["kept_id"]);
        for m in self.tasks.iter_mut().filter(|m| m["id"] == *gone) {
            m["id"] = kept.clone();
            m["to"] = fold["kept"].clone();
        }
        for f in &mut self.folds {
            if f["kept_id"] == *gone {
                f["kept_id"] = kept.clone();
                f["kept"] = fold["kept"].clone();
            }
            if f["spawned_from"] == fold["dropped"] {
                f["spawned_from"] = fold["kept"].clone();
            }
        }
        if !self.given.contains(&fold["dropped"]) {
            self.folds.push(fold.clone());
        }
    }

    /// The same with a mark on every entry: whether `record` has it too. It is
    /// `kept` (D349), but `recorded` on a fold, whose `kept` is a number.
    pub(super) fn marked(&self, record: &Changed) -> Changed {
        let mark = |list: &[Value], recorded: &[Value], key: &str| {
            let one = |entry: &Value| {
                let mut marked = entry.clone();
                marked[key] = json!(recorded.contains(entry));
                marked
            };
            list.iter().map(one).collect()
        };
        Changed {
            tasks: mark(&self.tasks, &record.tasks, "kept"),
            notes: mark(&self.notes, &record.notes, "kept"),
            folds: mark(&self.folds, &record.folds, "recorded"),
            given: Vec::new(),
        }
    }

    /// How many entries [`Changed::marked`] found in no record.
    pub(super) fn lost(&self) -> usize {
        let all = self.lists().into_iter().flat_map(|(_, list)| list);
        all.filter(|entry| entry["kept"] == false || entry["recorded"] == false)
            .count()
    }

    /// The same with the title each task has now, each note's first words, and
    /// the status of the task that a folded one went into.
    ///
    /// What this store no longer holds is left out, because nothing has that
    /// number. If the store cannot answer, the entry stays without a name: a
    /// changed number is never dropped for that.
    pub(super) fn named(&self, be: &mut Backend) -> Changed {
        let task = |be: &mut Backend, moved: &mut Value| {
            let ask = json!({ "ref": moved["id"], "annotations_limit": 0 });
            look_up(be, "task.get", &ask, |task| {
                moved["title"] = task["title"].clone();
            })
        };
        let note = |be: &mut Backend, moved: &mut Value| {
            look_up(be, "note.get", &json!({ "id": moved["id"] }), |note| {
                let body = note["body"].as_str().unwrap_or_default();
                moved["text"] = json!(note_first_words(body));
            })
        };
        let fold = |be: &mut Backend, fold: &mut Value| {
            let ask = json!({ "ref": fold["kept_id"], "annotations_limit": 0 });
            look_up(be, "task.get", &ask, |task| {
                fold["status"] = task["status"].clone();
            })
        };
        Changed {
            tasks: kept_by(be, &self.tasks, task),
            notes: kept_by(be, &self.notes, note),
            folds: kept_by(be, &self.folds, fold),
            given: Vec::new(),
        }
    }
}

/// The entries of `list` that `name` answers true for, as it leaves them.
fn kept_by(
    be: &mut Backend,
    list: &[Value],
    name: impl Fn(&mut Backend, &mut Value) -> bool,
) -> Vec<Value> {
    let mut named = list.to_vec();
    named.retain_mut(|entry| name(be, entry));
    named
}

/// Drop every entry that has the same two values under `keys` as one before it.
fn once(list: &mut Vec<Value>, keys: [&str; 2]) {
    let mut seen = HashSet::new();
    list.retain(|entry| seen.insert(keys.map(|key| entry[key].clone())));
}

/// Hand what the store answers to `found`. False only when it holds no such row.
fn look_up(be: &mut Backend, method: &str, ask: &Value, found: impl FnOnce(&Value)) -> bool {
    match be.call(method, ask) {
        Ok(row) => found(&row),
        Err(e) if e.code == ErrorCode::NotFound => return false,
        Err(_) => {}
    }
    true
}

/// A note's entry without its text.
fn numbers_only(moved: &Value) -> Value {
    json!({ "id": moved["id"], "from": moved["from"], "to": moved["to"] })
}

#[cfg(test)]
mod tests;
