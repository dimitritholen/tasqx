//! `task.bulk`: the same changes on several tasks, as one step (D393).

use std::collections::{HashMap, HashSet};

use super::bulk_refused::Refused;
use super::cancel::cancel_ask;
use super::done_ask::done_ask;
use super::modify::modify_ask;
use super::refusal::guard_rev;
use super::*;
use crate::engine::relationships::tags::tag_ask;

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

struct Change {
    method: &'static str,
    params: Value,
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
    let titled = |c: &Change| c.params["set"].get("title").is_some();
    if tasks.len() > 1 && changes.iter().any(titled) {
        return Err(ApiError::bad_request(
            "several tasks cannot get the same title — change the title of one task at a time",
        ));
    }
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
    let change = Change { method, params };
    change.check()?;
    Ok(change)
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

impl Change {
    fn on(&self, target: Value) -> Value {
        let mut p = self.params.clone();
        p["ref"] = target;
        p
    }

    /// Refuse params that no task can take, once and before the lock.
    fn check(&self) -> Result<(), ApiError> {
        let p = self.on(json!(0));
        match self.method {
            "task.modify" => modify_ask(&p).map(drop),
            "task.done" => done_ask(&p).map(drop),
            "task.cancel" => cancel_ask(&p).map(drop),
            _ => tag_ask(&p).map(drop),
        }
    }
}

impl Engine {
    /// `task.bulk {tasks: [{ref, expected_rev?}], changes: [{method, params}],
    /// dry_run?}` — run each change on each task, in one transaction and as one
    /// step, so one `undo` takes all of it back.
    ///
    /// All or nothing. Every task is tried, so the refusal names all that refuse
    /// and not only the first. `dry_run` does the same work and keeps none of it.
    pub fn task_bulk(&self, p: &Value) -> Result<Value, ApiError> {
        let ask = bulk_ask(p)?;
        let tx = self.begin_mutation()?;
        let mut refused = Refused::default();
        let tasks = self.bulk_tasks(&tx, &ask, &mut refused)?;
        let mut rows = Vec::with_capacity(tasks.len());
        for task in &tasks {
            match self.bulk_change(&tx, &ask.changes, task) {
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
    /// completing both in one call needs no `force`.
    fn bulk_tasks(
        &self,
        tx: &Transaction,
        ask: &BulkAsk,
        refused: &mut Refused,
    ) -> Result<Vec<Task>, ApiError> {
        let mut seen = HashSet::new();
        let mut tasks = Vec::new();
        for (target, rev) in &ask.tasks {
            let task = match self.resolve_ref_value_on(tx, target) {
                Ok(task) => task,
                Err(e) => {
                    refused.add(None, e)?;
                    continue;
                }
            };
            if let Err(e) = guard_rev(*rev, &task) {
                refused.add(Some(task.short_id), e)?;
            }
            if seen.insert(task.id.clone()) {
                tasks.push(task);
            }
        }
        blockers_first(tx, tasks, &seen)
    }

    fn bulk_change(
        &self,
        tx: &Transaction,
        changes: &[Change],
        task: &Task,
    ) -> Result<Value, ApiError> {
        let run = |c: &Change| self.run_change(tx, c.method, &c.on(json!(task.id)));
        let results = changes.iter().map(run).collect::<Result<Vec<_>, _>>()?;
        let now = self.task_by_id_on(tx, &task.id)?;
        Ok(json!({
            "short_id": now.short_id,
            "title": now.title,
            "_rev": now.rev,
            "results": results,
        }))
    }

    fn run_change(&self, tx: &Transaction, method: &str, p: &Value) -> Result<Value, ApiError> {
        match method {
            "task.modify" => self.modify_within(tx, modify_ask(p)?),
            // Without the hints, which advise on the completion of one task.
            "task.done" => self.done_within(tx, &done_ask(p)?).map(|(out, _)| out),
            "task.cancel" => self.cancel_within(tx, &cancel_ask(p)?),
            "tag.add" => self.tag_add_within(tx, &tag_ask(p)?),
            "tag.remove" => self.tag_remove_within(tx, &tag_ask(p)?),
            other => Err(ApiError::internal(format!("no bulk runs {other}"))),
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

/// `tasks` in their own order, except that one waits for its blockers among them.
fn blockers_first(
    tx: &Transaction,
    tasks: Vec<Task>,
    among: &HashSet<String>,
) -> Result<Vec<Task>, ApiError> {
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
