//! What there is to say of the numbers a sync changed, decided from the store
//! as it is at that moment (D355): each line names a number that opens the very
//! task or note it is about, and a number that leads nowhere gets no line.

use std::collections::HashSet;

use serde_json::{json, Value};
use tasqx_core::engine::note_first_words;
use tasqx_core::{ApiError, ErrorCode};

use crate::backend::Backend;

use super::changed::Changed;
use super::facts::Facts;

/// Every line there is for `facts`, with the title each task has now and each
/// note's first words.
pub(super) fn lines(be: &mut Backend, facts: &Facts) -> Changed {
    let ask = &mut |method: &str, params: &Value| be.call(method, params);
    Names { facts, ask }.lines()
}

#[derive(Clone, Copy)]
enum Kind {
    Task,
    Note,
}

/// What the store has under an id or a number.
enum Row {
    Here(Value),
    Gone,
    /// The store could not answer.
    Unknown,
}

/// Where the task or note that had a number is now.
enum End {
    /// As the store has it.
    At(Value),
    Nowhere,
    /// The store could not answer, and this is what the merges said last. A
    /// changed number is never dropped for that.
    Said {
        id: Value,
        number: Value,
    },
}

/// The line for a number that a fold took away.
enum Line {
    /// Its task is back, or was never the one to go: another number.
    Moved(Value),
    Folded(Value),
}

struct Names<'a> {
    facts: &'a Facts,
    ask: &'a mut dyn FnMut(&str, &Value) -> Result<Value, ApiError>,
}

impl Names<'_> {
    fn lines(&mut self) -> Changed {
        let facts = self.facts;
        let (mut folds, mut back, mut said) = (Vec::new(), Vec::new(), HashSet::new());
        for fold in facts.noted_folds() {
            match self.fold(fold) {
                Some(Line::Folded(line)) => {
                    said.insert((&fold["dropped_id"], &fold["dropped"]));
                    folds.push(line);
                }
                Some(Line::Moved(line)) => back.push(line),
                None => {}
            }
        }
        let moved = facts.0.tasks.iter();
        let moved = moved.filter(|m| !said.contains(&(&m["id"], &m["from"])));
        let mut tasks: Vec<_> = moved.filter_map(|m| self.moved(Kind::Task, m)).collect();
        tasks.extend(back);
        once(&mut tasks);
        let notes = facts.0.notes.iter();
        let notes = notes.filter_map(|m| self.moved(Kind::Note, m)).collect();
        Changed {
            tasks,
            notes,
            folds,
        }
    }

    fn moved(&mut self, kind: Kind, moved: &Value) -> Option<Value> {
        let end = self.follow(kind, &moved["id"], &moved["to"]);
        self.now_at(kind, &moved["from"], end)
    }

    /// The words of a number that is another one now: none when it is the same.
    fn now_at(&mut self, kind: Kind, from: &Value, end: End) -> Option<Value> {
        let mut line = match end {
            End::Nowhere => return None,
            End::Said { id, number } => json!({ "id": id, "from": from, "to": number }),
            End::At(row) => {
                let mut line = json!({ "id": row["id"], "from": from, "to": row["short_id"] });
                match kind {
                    Kind::Task => line["title"] = row["title"].clone(),
                    Kind::Note => {
                        let body = row["body"].as_str().unwrap_or_default();
                        line["text"] = json!(note_first_words(body));
                    }
                }
                line
            }
        };
        if line["to"] == *from {
            return None;
        }
        // The words are that it "is taken here", unless this says it was.
        if matches!(self.look(kind, from), Row::Gone) {
            line["taken"] = json!(false);
        }
        Some(line)
    }

    fn fold(&mut self, fold: &Value) -> Option<Line> {
        let (gone, dropped) = (&fold["dropped_id"], &fold["dropped"]);
        let mut line = fold.clone();
        match self.follow(Kind::Task, gone, dropped) {
            End::Nowhere => return None,
            End::At(row) if row["id"] == *gone => {
                let moved = self.now_at(Kind::Task, dropped, End::At(row));
                return moved.map(Line::Moved);
            }
            End::At(row) => {
                line["kept"] = row["short_id"].clone();
                line["kept_id"] = row["id"].clone();
                line["status"] = row["status"].clone();
                line["spawned_from"] = row["spawned_from"].clone();
            }
            End::Said { id, number } => {
                line["kept"] = number;
                line["kept_id"] = id;
            }
        }
        self.edges(fold, &mut line);
        (line["kept"] != *dropped).then_some(Line::Folded(line))
    }

    /// Name each dependency the fold dropped by where its task is now. One that
    /// leads nowhere, or whose id an older record does not have, is `null`: that
    /// it was dropped is still so, but its number can be another task's.
    fn edges(&mut self, fold: &Value, line: &mut Value) {
        let numbers = fold["dropped_dependencies"].as_array();
        let ids = &fold["dropped_dependency_ids"];
        for (i, number) in numbers.into_iter().flatten().enumerate() {
            let end = match &ids[i] {
                Value::String(_) => self.follow(Kind::Task, &ids[i], number),
                _ => End::Nowhere,
            };
            line["dropped_dependencies"][i] = match end {
                End::At(row) => row["short_id"].clone(),
                End::Said { number, .. } => number,
                End::Nowhere => Value::Null,
            };
        }
    }

    /// From `id` through the folds, but only while the store does not have it:
    /// a task that is here again is itself the answer.
    fn follow(&mut self, kind: Kind, id: &Value, number: &Value) -> End {
        let facts = self.facts;
        let (mut id, mut number) = (id.clone(), number.clone());
        let mut asked = true;
        // At most every fold once: they can lead in a circle.
        for _ in 0..=facts.0.folds.len() {
            match self.look(kind, &id) {
                Row::Here(row) => return End::At(row),
                Row::Unknown => asked = false,
                Row::Gone => {}
            }
            let Some(fold) = facts.fold_of(&id) else {
                break;
            };
            (id, number) = (fold["kept_id"].clone(), fold["kept"].clone());
        }
        if asked {
            End::Nowhere
        } else {
            End::Said { id, number }
        }
    }

    fn look(&mut self, kind: Kind, of: &Value) -> Row {
        let answer = match kind {
            Kind::Task => (self.ask)("task.get", &json!({ "ref": of, "annotations_limit": 0 })),
            Kind::Note => (self.ask)("note.get", &json!({ "id": of })),
        };
        match answer {
            Ok(row) => Row::Here(row),
            Err(e) if e.code == ErrorCode::NotFound => Row::Gone,
            Err(_) => Row::Unknown,
        }
    }
}

/// Two copies can have come with one number and be one task now: one line.
fn once(tasks: &mut Vec<Value>) {
    let mut seen = HashSet::new();
    tasks.retain(|line| seen.insert((line["id"].clone(), line["from"].clone())));
}

#[cfg(test)]
mod tests;
