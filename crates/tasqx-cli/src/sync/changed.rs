//! Lists of numbers that changed on this machine, in the shapes `store.import`
//! answers and under its keys: what the state file holds ([`super::facts`]) and
//! what is said of it ([`super::naming`]) are both spelled this way.

use serde_json::{json, Value};

const TASKS: &str = "renumbered";
const NOTES: &str = "notes_renumbered";
const FOLDS: &str = "deduplicated";

/// What tells two entries apart: which number of what, and where it leads. A
/// title, a status or a mark does not.
const SAME: [&str; 7] = [
    "id",
    "from",
    "to",
    "dropped_id",
    "dropped",
    "kept_id",
    "kept",
];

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
        let list = |key: &str, ids: &[&str]| {
            let all = from[key].as_array().into_iter().flatten();
            all.filter(|entry| ids.iter().all(|id| entry[id].is_string()))
                .cloned()
                .collect()
        };
        Changed {
            tasks: list(TASKS, &["id"]),
            notes: list(NOTES, &["id"]),
            folds: list(FOLDS, &["dropped_id", "kept_id"]),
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

    /// The entries that `known` does not have.
    pub(super) fn beyond(&self, known: &Changed) -> Changed {
        let new = |list: &[Value], known: &[Value]| {
            let new = list.iter().filter(|entry| !has(known, entry));
            new.cloned().collect()
        };
        Changed {
            tasks: new(&self.tasks, &known.tasks),
            notes: new(&self.notes, &known.notes),
            folds: new(&self.folds, &known.folds),
        }
    }

    /// Whether both name the same numbers and where they lead.
    pub(super) fn says(&self, other: &Changed) -> bool {
        self.len() == other.len() && self.beyond(other).is_empty()
    }

    /// The same with a mark on every entry: whether `record` has it too. It is
    /// `kept` (D349), but `recorded` on a fold, whose `kept` is a number.
    pub(super) fn marked(&self, record: &Changed) -> Changed {
        let mark = |list: &[Value], recorded: &[Value], key: &str| {
            let one = |entry: &Value| {
                let mut marked = entry.clone();
                marked[key] = json!(has(recorded, entry));
                marked
            };
            list.iter().map(one).collect()
        };
        Changed {
            tasks: mark(&self.tasks, &record.tasks, "kept"),
            notes: mark(&self.notes, &record.notes, "kept"),
            folds: mark(&self.folds, &record.folds, "recorded"),
        }
    }

    /// How many entries [`Changed::marked`] found in no record.
    pub(super) fn lost(&self) -> usize {
        let all = self.lists().into_iter().flat_map(|(_, list)| list);
        all.filter(|entry| entry["kept"] == false || entry["recorded"] == false)
            .count()
    }
}

fn has(list: &[Value], entry: &Value) -> bool {
    let same = |other: &Value| SAME.iter().all(|key| other[key] == entry[key]);
    list.iter().any(same)
}
