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

/// What changed, in the shapes `store.import` answers and under its keys.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Changed {
    /// Each task that got another number here and still has it: `{id, from,
    /// to}` (D177).
    pub(crate) tasks: Vec<Value>,
    /// The same for each quick-capture note (D241).
    pub(crate) notes: Vec<Value>,
}

impl Changed {
    fn lists(&self) -> [(&'static str, &Vec<Value>); 2] {
        [(TASKS, &self.tasks), (NOTES, &self.notes)]
    }

    pub(super) fn len(&self) -> usize {
        self.lists().iter().map(|(_, list)| list.len()).sum()
    }

    pub(super) fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The lists `from` holds. One that is not a list is empty.
    pub(super) fn read(from: &Value) -> Changed {
        let list = |key: &str| from[key].as_array().cloned().unwrap_or_default();
        Changed {
            tasks: list(TASKS),
            notes: list(NOTES),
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

    /// Add what one `store.import` answered. A task it folded into an older
    /// copy of itself (D191), its own or of a merge before it, goes out.
    pub(super) fn add(&mut self, imported: &Value) {
        let list = |key: &str| imported[key].as_array().into_iter().flatten();
        let folded: HashSet<_> = list("deduplicated")
            .filter_map(|d| d["dropped_id"].as_str())
            .collect();
        self.tasks.extend(list(TASKS).cloned());
        self.tasks
            .retain(|m| id_of(m).is_some_and(|id| !folded.contains(id)));
        self.notes.extend(list(NOTES).map(numbers_only));
    }

    /// The same with `kept` on every entry: whether `record` has it too.
    pub(super) fn marked(&self, record: &Changed) -> Changed {
        let mark = |list: &[Value], kept: &[Value]| {
            let one = |entry: &Value| {
                let mut marked = entry.clone();
                marked["kept"] = json!(kept.contains(entry));
                marked
            };
            list.iter().map(one).collect()
        };
        Changed {
            tasks: mark(&self.tasks, &record.tasks),
            notes: mark(&self.notes, &record.notes),
        }
    }

    /// How many entries [`Changed::marked`] found in no record.
    pub(super) fn lost(&self) -> usize {
        let all = self.lists().into_iter().flat_map(|(_, list)| list);
        all.filter(|entry| entry["kept"] == false).count()
    }

    /// The same with the title each task has now, and each note's first words.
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
        Changed {
            tasks: kept_by(be, &self.tasks, task),
            notes: kept_by(be, &self.notes, note),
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
    named.retain_mut(|entry| id_of(entry).is_some() && name(be, entry));
    named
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

fn id_of(moved: &Value) -> Option<&str> {
    moved.get("id")?.as_str()
}

/// A note's entry without its text.
fn numbers_only(moved: &Value) -> Value {
    json!({ "id": moved["id"], "from": moved["from"], "to": moved["to"] })
}
