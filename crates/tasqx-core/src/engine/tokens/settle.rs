//! What two stores' logs say about corrected counts, on a merge (D375).
//!
//! A merge joins the counts of both sides (D185), so the wrong count would come
//! back beside the right one with every copy from before the correction. The log
//! says which ones went: a `token.correct` has the count it wrote and those it
//! replaced, an `undo` names the correction it took back, and a `token.remove`
//! has the count it removed.
//!
//! A fold (D191) gives a count that it moves another id, and moves the event to
//! the task that stays. So each of these events names the `task` it was written
//! on, and its ids are read as ids on that task ([`owner`]), however many folds
//! came after.

use super::*;
use crate::engine::field_merge::{self, LoggedEvent};
use crate::engine::recur_dedupe::{id_on, original_id};

/// The counts of one task that must not be there, and those that must.
///
/// Counts are known by the id they had before a fold moved them (D191).
#[derive(Default)]
pub(in crate::engine) struct Corrections {
    gone: HashSet<String>,
    stand: Vec<Value>,
}

/// One `token.correct`.
struct Correction<'a> {
    event: &'a LoggedEvent,
    /// The task that the ids in the event belong to.
    on: &'a str,
    /// The id of the count it wrote.
    count: &'a str,
    replaced: Vec<String>,
    undone: bool,
}

impl Corrections {
    /// Read the union of both logs, which the events pass has already written.
    pub(in crate::engine) fn read(tx: &Transaction, task_id: &str) -> Result<Self, ApiError> {
        Ok(Self::of(&token_log(tx, task_id)?, task_id))
    }

    /// Of the corrections that stand, one that was itself corrected gives way to
    /// its own correction. Two that go back to the same count were made on two
    /// machines: the later one stays, in the order every merge uses (D189).
    /// Either way all that they replaced is gone, whether or not the correction
    /// in between was undone. What only undone ones replaced comes back
    /// ([`first_counts`]).
    fn of(log: &[LoggedEvent], task_id: &str) -> Self {
        let removed: HashSet<String> = log
            .iter()
            .filter(|e| e.op == "token.remove")
            .filter_map(|e| {
                let id = e.payload["removed"]["id"].as_str()?;
                Some(original_id(id, owner(&e.payload, task_id)))
            })
            .collect();
        let mut all = corrections(log, task_id);
        all.sort_by(|a, b| field_merge::order(b.event).cmp(&field_merge::order(a.event)));

        let origins: Vec<HashSet<&str>> = all.iter().map(|c| origins(c, &all)).collect();
        let undone = all.iter().filter(|c| c.undone).map(|c| c.count);
        let replaced: HashSet<&str> = all
            .iter()
            .zip(&origins)
            .filter(|(c, _)| !c.undone)
            .flat_map(|(_, from)| from.iter().copied())
            .collect();
        let mut gone = removed.clone();
        gone.extend(undone.chain(replaced.iter().copied()).map(String::from));

        let mut stand = Vec::new();
        let mut settled: HashSet<&str> = HashSet::new();
        for (c, from) in all.iter().zip(&origins) {
            if c.undone || replaced.contains(c.count) {
                continue;
            }
            if !settled.is_disjoint(from) {
                gone.insert(c.count.to_string());
                continue;
            }
            settled.extend(from);
            if !removed.contains(c.count) {
                stand.push(on_task(&c.event.payload, c.on, task_id));
            }
        }
        stand.extend(first_counts(&all, &gone, task_id));
        Corrections { gone, stand }
    }

    /// Whether count `id` of `task_id` was replaced or removed.
    pub(in crate::engine) fn took(&self, id: &str, task_id: &str) -> bool {
        !self.gone.is_empty() && self.gone.contains(&original_id(id, task_id))
    }

    /// Bring the rows of `task_id` in line, and answer whether one changed. A
    /// count that stands and is not here comes from the log: its row went for a
    /// correction that was undone since.
    pub(in crate::engine) fn apply(
        &self,
        tx: &Transaction,
        task_id: &str,
    ) -> Result<bool, ApiError> {
        if self.gone.is_empty() && self.stand.is_empty() {
            return Ok(false);
        }
        let mut changed = false;
        let mut held = HashSet::new();
        for id in row_ids(tx, task_id)? {
            if self.took(&id, task_id) {
                tx.execute("DELETE FROM token_usage WHERE id = ?1", params![id])?;
                changed = true;
            } else {
                held.insert(original_id(&id, task_id));
            }
        }
        for m in &self.stand {
            let id = m["id"].as_str().unwrap_or_default();
            if !held.contains(&original_id(id, task_id)) && !exists(tx, id)? {
                // An event can come from a document, and one that is not a whole
                // count must not stop every later sync.
                changed |= restore_measurement(tx, task_id, m, None).is_ok();
            }
        }
        Ok(changed)
    }
}

/// The task that the ids in a `token.correct` or `token.remove` belong to. An
/// event from before D375 does not say: then the one it is on now.
fn owner<'a>(payload: &'a Value, task_id: &'a str) -> &'a str {
    payload["task"].as_str().unwrap_or(task_id)
}

/// The corrections in `log`, each with whether an `undo` took it back.
fn corrections<'a>(log: &'a [LoggedEvent], task_id: &'a str) -> Vec<Correction<'a>> {
    let undone: HashSet<&str> = log
        .iter()
        .filter(|e| e.op == "undo" && e.payload["reverted_op"] == "token.correct")
        .filter_map(|e| e.payload["reverted"].as_str())
        .collect();
    log.iter()
        .filter(|e| e.op == "token.correct")
        .filter_map(|event| {
            let replaced = event.payload["replaced"].as_array()?.iter();
            let on = owner(&event.payload, task_id);
            Some(Correction {
                event,
                on,
                count: event.payload["id"].as_str()?,
                replaced: replaced
                    .filter_map(|m| m["id"].as_str())
                    .map(|id| original_id(id, on))
                    .collect(),
                undone: undone.contains(event.id.as_str()),
            })
        })
        .collect()
}

/// The counts that a person or an agent first reported, and that only undone
/// corrections replaced. An undo gives back the counts of its own correction. In
/// a chain that is another correction, and when that one was undone on another
/// machine, no machine has the row of the first count any more.
///
/// The count of a correction is not one of them: its own event settles it.
fn first_counts(all: &[Correction], gone: &HashSet<String>, task_id: &str) -> Vec<Value> {
    let mut done: HashSet<&str> = all.iter().map(|c| c.count).collect();
    let mut back = Vec::new();
    for c in all.iter().filter(|c| c.undone) {
        let counts = c.event.payload["replaced"].as_array().into_iter().flatten();
        for (m, id) in counts.filter(|m| m["id"].is_string()).zip(&c.replaced) {
            if !gone.contains(id) && done.insert(id) {
                back.push(on_task(m, c.on, task_id));
            }
        }
    }
    back
}

/// The count `m`, whose id is one on task `from`, as it is on `task_id`.
fn on_task(m: &Value, from: &str, task_id: &str) -> Value {
    let mut count = m.clone();
    count["id"] = json!(id_on(m["id"].as_str().unwrap_or_default(), from, task_id));
    count
}

/// Every count `c` goes back to: those it replaced, those they replaced, and on.
fn origins<'a>(c: &'a Correction, all: &'a [Correction]) -> HashSet<&'a str> {
    let mut found = HashSet::new();
    let mut open: Vec<&str> = c.replaced.iter().map(String::as_str).collect();
    while let Some(id) = open.pop() {
        if found.insert(id) {
            let earlier = all.iter().filter(|e| e.count == id);
            open.extend(earlier.flat_map(|e| e.replaced.iter().map(String::as_str)));
        }
    }
    found
}

/// The events of `task_id` that say something about a correction.
fn token_log(tx: &Transaction, task_id: &str) -> Result<Vec<LoggedEvent>, ApiError> {
    let mut stmt = tx.prepare_cached(
        "SELECT id, op, payload, ts FROM events WHERE entity = 'task' AND entity_id = ?1 \
         AND op IN ('token.correct', 'token.remove', 'undo')",
    )?;
    let rows = stmt.query_map(params![task_id], |r| {
        Ok(LoggedEvent {
            id: r.get(0)?,
            op: r.get(1)?,
            payload: r
                .get::<_, Option<String>>(2)?
                .and_then(|p| serde_json::from_str(&p).ok())
                .unwrap_or(Value::Null),
            ts: r.get(3)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn row_ids(tx: &Transaction, task_id: &str) -> Result<Vec<String>, ApiError> {
    let mut stmt = tx.prepare("SELECT id FROM token_usage WHERE task_id = ?1")?;
    let ids = stmt.query_map(params![task_id], |r| r.get(0))?;
    Ok(ids.collect::<Result<_, _>>()?)
}

fn exists(tx: &Transaction, id: &str) -> Result<bool, ApiError> {
    let found = "SELECT EXISTS (SELECT 1 FROM token_usage WHERE id = ?1)";
    Ok(tx.query_row(found, params![id], |r| r.get(0))?)
}
