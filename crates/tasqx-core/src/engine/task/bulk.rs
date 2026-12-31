//! `task.bulk`: the same changes on several tasks, as one step (D393).

use std::collections::{HashMap, HashSet};

use super::bulk_refused::Refused;
use super::cancel::{cancel_ask, CancelAsk};
use super::done_ask::{done_ask, DoneAsk};
use super::modify::{modify_ask, ModifyAsk};
use super::refusal::guard_rev;
use super::*;
use crate::engine::relationships::tags::{tag_ask, TagAsk};

/// The methods a bulk runs, with the params each takes there. What says how one
/// task went (its note, its proved checks, its token count) is not among them:
/// it would be stored on every task.
const CHANGES: [(&str, &[&str]); 5] = [
    ("task.modify", &["set", "actor", "force_claim"]),
    ("task.done", &["force", "actor", "force_claim"]),
    ("task.cancel", &["actor", "force_claim"]),
    ("tag.add", &["tags"]),
    ("tag.remove", &["tags"]),
];

/// One entry of `changes`, read once for all tasks.
type Set = serde_json::Map<String, Value>;

enum Change {
    Modify(ModifyAsk),
    Done(Box<DoneAsk>),
    Cancel(CancelAsk),
    TagAdd(TagAsk),
    TagRemove(TagAsk),
}

struct BulkAsk {
    /// Each task's ref, and the revision its caller read.
    tasks: Vec<(Value, Option<i64>)>,
    changes: Vec<Change>,
    dry_run: bool,
}

fn bulk_ask(p: &Value) -> Result<BulkAsk, ApiError> {
    let tasks = req_array(p, "tasks")?;
    let changes = req_array(p, "changes")?;
    if tasks.is_empty() || changes.is_empty() {
        return Err(ApiError::bad_request(
            "`tasks` and `changes` must each hold at least one entry",
        ));
    }
    let tasks = tasks
        .iter()
        .map(task_entry)
        .collect::<Result<Vec<_>, _>>()?;
    let changes = changes
        .iter()
        .map(change_entry)
        .collect::<Result<Vec<_>, _>>()?;
    Ok(BulkAsk {
        tasks,
        changes,
        dry_run: opt_bool(p, "dry_run")?.unwrap_or(false),
    })
}

fn task_entry(entry: &Value) -> Result<(Value, Option<i64>), ApiError> {
    only_keys(entry, "an entry of `tasks`", &["ref", "expected_rev"])?;
    Ok((ref_param(entry)?.clone(), opt_i64(entry, "expected_rev")?))
}

fn change_entry(entry: &Value) -> Result<Change, ApiError> {
    only_keys(entry, "an entry of `changes`", &["method", "params"])?;
    let named = req_str(entry, "method")?;
    let Some((method, accepted)) = CHANGES.iter().find(|(m, _)| *m == named) else {
        let known = CHANGES.map(|(m, _)| m).join(", ");
        return Err(ApiError::bad_request(format!(
            "`{named}` cannot run on several tasks (accepted: {known})"
        )));
    };
    let params = entry.get("params").cloned().unwrap_or_else(|| json!({}));
    only_keys(
        &params,
        &format!("`params` of {method} in a bulk"),
        accepted,
    )?;
    Ok(match *method {
        "task.modify" => Change::Modify(modify_ask(&params)?),
        "task.done" => Change::Done(Box::new(done_ask(&params)?)),
        "task.cancel" => Change::Cancel(cancel_ask(&params)?),
        "tag.add" => Change::TagAdd(tag_ask(&params)?),
        "tag.remove" => Change::TagRemove(tag_ask(&params)?),
        other => return Err(ApiError::internal(format!("no bulk runs {other}"))),
    })
}

/// Several refs can name one task, so this waits until they are resolved.
fn refuse_a_shared_title(tasks: usize, changes: &[Change]) -> Result<(), ApiError> {
    let titled = |c: &Change| matches!(c, Change::Modify(ask) if ask.set.contains_key("title"));
    if tasks > 1 && changes.iter().any(titled) {
        return Err(ApiError::bad_request(
            "several tasks cannot get the same title — change the title of one task at a time",
        ));
    }
    Ok(())
}

fn only_keys(entry: &Value, what: &str, accepted: &[&str]) -> Result<(), ApiError> {
    let takes = accepted.join(", ");
    let Some(entry) = entry.as_object() else {
        return Err(ApiError::bad_request(format!(
            "{what} must be an object (accepted keys: {takes})"
        )));
    };
    match entry.keys().find(|k| !accepted.contains(&k.as_str())) {
        Some(key) => Err(ApiError::bad_request(format!(
            "unknown key `{key}` in {what} (accepted: {takes})"
        ))),
        None => Ok(()),
    }
}

impl Engine {
    /// `task.bulk {tasks: [{ref, expected_rev?}], changes: [{method, params}],
    /// dry_run?}` — run each change on each task, in one transaction and as one
    /// step, so one `undo` takes all of it back, or refuses all of it (D391).
    ///
    /// All or nothing. Every task is tried, so the refusal names all that refuse
    /// and not only the first. `dry_run` does the same work and keeps none of it.
    pub fn task_bulk(&self, p: &Value) -> Result<Value, ApiError> {
        self.run_bulk(&bulk_ask(p)?, &Set::new())
    }

    /// [`Engine::task_bulk`] for a `redo`, with what each task has for itself by its
    /// id in `own`, one value for each change: a moved date is another one on each,
    /// and so are the tags that were new. The API has no such param.
    pub(in crate::engine) fn task_bulk_with_own(&self, p: &Value) -> Result<Value, ApiError> {
        self.run_bulk(&bulk_ask(p)?, req_object(p, "own")?)
    }

    fn run_bulk(&self, ask: &BulkAsk, own: &Set) -> Result<Value, ApiError> {
        let tx = self.begin_mutation()?;
        let mut refused = Refused::default();
        let tasks = self.bulk_tasks(&tx, ask, &mut refused)?;
        let mut rows = Vec::with_capacity(tasks.len());
        for task in &tasks {
            match self.bulk_change(&tx, (&ask.changes, own.get(&task.id)), task) {
                Ok(row) => rows.push(row),
                Err(e) => {
                    refused.add(Some(task.short_id), e)?;
                    close_for_the_others(&tx, task)?;
                }
            }
        }
        // Dropping the transaction takes back what the other tasks wrote.
        refused.none_or_error()?;
        if ask.dry_run {
            tx.rollback()?;
        } else {
            tx.commit()?;
        }
        Ok(json!({ "count": rows.len(), "dry_run": ask.dry_run, "tasks": rows }))
    }

    /// The tasks `ask` names, each once, a task after those it waits on: then
    /// completing both in one call needs no `force`. One that is not at every
    /// revision given for it refuses here and is left out.
    fn bulk_tasks(
        &self,
        tx: &Transaction,
        ask: &BulkAsk,
        refused: &mut Refused,
    ) -> Result<Vec<Task>, ApiError> {
        let mut named: Vec<(Task, Vec<Option<i64>>)> = Vec::new();
        let mut at = HashMap::new();
        for (target, rev) in &ask.tasks {
            match self.resolve_ref_value_on(tx, target) {
                Ok(task) => {
                    let i = *at.entry(task.id.clone()).or_insert(named.len());
                    if i == named.len() {
                        named.push((task, Vec::new()));
                    }
                    named[i].1.push(*rev);
                }
                Err(e) => refused.add(None, e)?,
            }
        }
        refuse_a_shared_title(named.len(), &ask.changes)?;
        let mut tasks = Vec::with_capacity(named.len());
        for (task, revs) in named {
            match revs.into_iter().try_for_each(|rev| guard_rev(rev, &task)) {
                Ok(()) => tasks.push(task),
                Err(e) => {
                    refused.add(Some(task.short_id), e)?;
                    close_for_the_others(tx, &task)?;
                }
            }
        }
        blockers_first(tx, tasks)
    }

    fn bulk_change(
        &self,
        tx: &Transaction,
        (changes, own): (&[Change], Option<&Value>),
        task: &Task,
    ) -> Result<Value, ApiError> {
        let mut results = Vec::with_capacity(changes.len());
        for (place, change) in changes.iter().enumerate() {
            let own = own.and_then(|own| own.get(place));
            // Again for each change: the one before it moved the revision.
            let now = self.task_by_id_on(tx, &task.id)?;
            results.push(self.run_change(tx, now, (change, own))?);
        }
        let now = self.task_by_id_on(tx, &task.id)?;
        Ok(json!({
            "short_id": now.short_id,
            "title": now.title,
            "_rev": now.rev,
            "results": results,
        }))
    }

    fn run_change(
        &self,
        tx: &Transaction,
        task: Task,
        (change, own): (&Change, Option<&Value>),
    ) -> Result<Value, ApiError> {
        match change {
            Change::Modify(ask) => {
                let mut ask = ask.clone();
                if let (Some(own), Some(shared)) = (own, ask.set.get_mut("due")) {
                    shared.clone_from(own);
                }
                self.modify_within(tx, &task, ask)
            }
            // Without the hints, which advise on the completion of one task.
            Change::Done(ask) => self.done_within(tx, task, ask).map(|(out, _)| out),
            Change::Cancel(ask) => self.cancel_within(tx, &task, ask),
            Change::TagAdd(ask) => match own {
                Some(tags) => self.tag_add_within(tx, &task, &tag_ask(&json!({ "tags": tags }))?),
                None => self.tag_add_within(tx, &task, ask),
            },
            Change::TagRemove(ask) => self.tag_remove_within(tx, &task, ask),
        }
    }
}

/// Let the tasks that wait on `task`, which refused, be judged on their own:
/// they could go once it can. Nothing of a call with a refusal is kept.
fn close_for_the_others(tx: &Transaction, task: &Task) -> Result<(), ApiError> {
    tx.execute(
        "UPDATE tasks SET status = 'cancelled' WHERE id = ?1",
        [&task.id],
    )?;
    Ok(())
}

/// `tasks` in layers: first those that wait on none of the others, then those
/// that wait only on earlier ones. Within a layer they keep their own order.
fn blockers_first(tx: &Transaction, tasks: Vec<Task>) -> Result<Vec<Task>, ApiError> {
    let among: HashSet<String> = tasks.iter().map(|t| t.id.clone()).collect();
    let mut edges =
        tx.prepare_cached("SELECT depends_on_id FROM dependencies WHERE task_id = ?1")?;
    let mut waits_on: HashMap<String, Vec<String>> = HashMap::new();
    for task in &tasks {
        let on = edges.query_map([&task.id], |r| r.get::<_, String>(0))?;
        let on = on.collect::<Result<Vec<_>, _>>()?;
        let on = on.into_iter().filter(|id| among.contains(id)).collect();
        waits_on.insert(task.id.clone(), on);
    }
    let mut placed = HashSet::new();
    let mut ordered = Vec::with_capacity(tasks.len());
    let mut rest = tasks;
    while !rest.is_empty() {
        let free = |t: &Task| waits_on[&t.id].iter().all(|on| placed.contains(on));
        let (ready, later): (Vec<_>, Vec<_>) = rest.into_iter().partition(free);
        if ready.is_empty() {
            // `dependency.add` refuses a cycle, so this is a damaged store.
            return Err(ApiError::internal(
                "the dependencies of these tasks form a cycle",
            ));
        }
        placed.extend(ready.iter().map(|t| t.id.clone()));
        ordered.extend(ready);
        rest = later;
    }
    Ok(ordered)
}
