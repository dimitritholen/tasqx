//! The child rows of a task: its tags, checks, notes and dependencies.

use super::*;

fn strings(v: &Value) -> impl Iterator<Item = &str> {
    v.as_array().into_iter().flatten().filter_map(Value::as_str)
}

/// The rows one task event writes (`false`) or removes (`true`), by key.
fn task_effects(ev: &LoggedEvent, by_id: &HashMap<&str, &LoggedEvent>) -> Vec<(String, bool)> {
    let p = &ev.payload;
    let id = |f: fn(&str) -> String, key: &str| p[key].as_str().map(f).into_iter();
    match ev.op.as_str() {
        "add" | "tag.add" => strings(&p["tags"]).map(|t| (tag_key(t), false)).collect(),
        "tag.remove" => strings(&p["tags"]).map(|t| (tag_key(t), true)).collect(),
        "check.add" | "check.set" => id(check_key, "id").map(|k| (k, false)).collect(),
        "check.remove" => id(check_key, "id").map(|k| (k, true)).collect(),
        // Final: no write to an annotation is ever counted against its
        // removal (module docs).
        "annotation.remove" => id(annotation_key, "id").map(|k| (k, true)).collect(),
        "dependency.add" => id(dependency_key, "depends_on")
            .map(|k| (k, false))
            .collect(),
        "dependency.remove" => id(dependency_key, "depends_on")
            .map(|k| (k, true))
            .collect(),
        // An undone removal puts back what the removal named: a write, at
        // the undo's own place in the order.
        "undo" => match p["reverted_op"].as_str() {
            Some("tag.remove" | "dependency.remove") => p["reverted"]
                .as_str()
                .and_then(|r| by_id.get(r))
                .map(|reverted| task_effects(reverted, by_id))
                .unwrap_or_default()
                .into_iter()
                .map(|(k, _)| (k, false))
                .collect(),
            // D215: an undone `tag.add` takes off the tags it attached.
            Some("tag.add") => strings(&p["restored"]["removed"])
                .map(|t| (tag_key(t), true))
                .collect(),
            _ => Vec::new(),
        },
        _ => Vec::new(),
    }
}

/// The ledger of one task's child rows — tags, checks, annotations and
/// dependency edges — over the union of both logs for it.
pub(in crate::engine) fn task_ledger(log: &[LoggedEvent]) -> Ledger {
    let by_id: HashMap<&str, &LoggedEvent> = log.iter().map(|e| (e.id.as_str(), e)).collect();
    let mut ledger = Ledger::default();
    for ev in log {
        for (key, removal) in task_effects(ev, &by_id) {
            ledger.note(key, ev, removal);
        }
    }
    ledger.note_undone_notes(log);
    ledger
}

impl Ledger {
    /// Count the undo of an `annotation.add` as the removal of its note.
    ///
    /// Not when an edit of the note stands: `undo` refuses to reach past one, so
    /// it was written in a store that did not have the undo yet, and the text is
    /// somebody's work.
    pub(super) fn note_undone_notes(&mut self, log: &[LoggedEvent]) {
        let undos = |op: &str| -> HashMap<&str, &LoggedEvent> {
            log.iter()
                .filter(|e| e.op == "undo" && e.payload["reverted_op"] == op)
                .filter_map(|e| Some((e.payload["reverted"].as_str()?, e)))
                .collect()
        };
        let (adds, edits) = (undos("annotation.add"), undos("annotation.update"));
        let edited: HashSet<&str> = log
            .iter()
            .filter(|e| e.op == "annotation.update" && !edits.contains_key(e.id.as_str()))
            .filter_map(|e| e.payload["id"].as_str())
            .collect();
        for add in log.iter().filter(|e| e.op == "annotation.add") {
            let (Some(undo), Some(id)) = (adds.get(add.id.as_str()), add.payload["id"].as_str())
            else {
                continue;
            };
            let key = annotation_key(id);
            if edited.contains(id) || self.removed.contains_key(&key) {
                continue;
            }
            self.undone_notes.insert(id.to_string());
            self.note(key, undo, true);
        }
    }

    /// Whether `note` went by an `undo` alone. Such a note is no secret, so its
    /// text stays in the log, as it does in the store of the undo.
    pub(in crate::engine) fn only_undone(&self, note: &str) -> bool {
        self.undone_notes.contains(note)
    }
}
