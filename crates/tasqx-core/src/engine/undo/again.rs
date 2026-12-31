//! The call that wrote a step, built again from what the log says of it.
//!
//! What a guess here gets wrong does not come through: `require_same` compares
//! what the call wrote with the step before it is kept.

use std::collections::HashMap;

use super::change::Change;
use super::*;

type Run = fn(&Engine, &Value) -> Result<Value, ApiError>;

/// The handler that runs a step again, with its params.
pub(super) struct Again {
    pub(super) run: Run,
    pub(super) params: Value,
}

/// The call behind the changes of an undone step, or why it cannot be repeated
/// exactly (D394).
///
/// It asks for the values the first run resolved, so `tomorrow` stays the day it
/// was. What a call writes beside its own change, such as the timer a `start`
/// stopped, it writes again by itself.
pub(super) fn call(tx: &Transaction, changes: &[Change]) -> Result<Again, ApiError> {
    for change in changes {
        require_no_claim(tx, change)?;
    }
    let beside = |op: &str| ["annotation.add", "stop"].contains(&op);
    let own: Vec<&Change> = changes.iter().filter(|c| !beside(&c.op)).collect();
    let change = match (own.as_slice(), changes) {
        ([one], _) => *one,
        ([], [one, ..]) => one,
        ([], []) => return refused("it wrote nothing"),
        (several, _) => return bulk(tx, several),
    };
    let note = changes.iter().find(|c| c.op == "annotation.add");
    let note = note.map(|note| text_of(tx, &note.payload)).transpose()?;
    let (run, mut params) = match plain(change)? {
        Some((_, run, params)) if note.is_none() => (run, params),
        _ => alone(tx, change, changes, note)?,
    };
    params["ref"] = match change.op.as_str() {
        "annotation.move" => number_of(tx, &change.payload["from"])?,
        _ => number_of(tx, &json!(change.entity_id))?,
    };
    // The actor of a `start` has the clock, so its event says whether one was named.
    if change.op != "start" {
        params["actor"] = json!(storage::current_actor());
    }
    Ok(Again { run, params })
}

fn refused<T>(why: &str) -> Result<T, ApiError> {
    Err(ApiError::conflict(format!("{why}. Nothing was changed.")))
}

/// The task with this id, by its number: what a person types as a `ref` is read
/// in more ways than one.
fn number_of(tx: &Transaction, id: &Value) -> Result<Value, ApiError> {
    let sql = "SELECT short_id FROM tasks WHERE id = ?1";
    let found: Option<i64> = tx.query_row(sql, [id.as_str()], |r| r.get(0)).optional()?;
    match found {
        Some(number) => Ok(json!(number)),
        None => refused("a task it changed is gone. A redo gives a next task a new id"),
    }
}

/// No redo changes a claim (D392), and these end the one on their task or renew
/// it.
fn require_no_claim(tx: &Transaction, change: &Change) -> Result<(), ApiError> {
    let closes = change.op == "modify" && !change.payload["status"].is_null();
    if !closes && !["start", "done", "cancel"].contains(&change.op.as_str()) {
        return Ok(());
    }
    let id = &change.entity_id;
    let Some((by, _)) = crate::engine::task::live_claim_on(tx, id, crate::clock::now())? else {
        return Ok(());
    };
    let on = way_back::fill(tx, id, &Value::Null, "#<ref>");
    refused(&format!(
        "{on} is claimed by {by} now, and `redo` changes no claim"
    ))
}

/// The changes that say all of their call by themselves, by the name of its
/// method. `task.bulk` runs these, and `done`.
fn plain(change: &Change) -> Result<Option<(&'static str, Run, Value)>, ApiError> {
    let p = &change.payload;
    Ok(Some(match change.op.as_str() {
        "cancel" => ("task.cancel", Engine::task_cancel, json!({})),
        "modify" => {
            let set = json!({ "set": set_again(p)? });
            ("task.modify", Engine::task_modify, set)
        }
        "tag.add" => {
            // It adds the tags that were new, or none again when all were there.
            let none_new = p["added"].as_array().is_some_and(Vec::is_empty);
            let tags = json!({ "tags": if none_new { &p["tags"] } else { &p["added"] } });
            ("tag.add", Engine::tag_add, tags)
        }
        "tag.remove" => ("tag.remove", Engine::tag_remove, named(p, &["tags"])),
        _ => return Ok(None),
    }))
}

/// Several changes in one step are of a `task.bulk` (D393): the same ones on each
/// of its tasks.
fn bulk(tx: &Transaction, newest_first: &[&Change]) -> Result<Again, ApiError> {
    let forced = newest_first.iter().any(|c| c.payload["forced"] == true);
    let mut tasks: Vec<&str> = Vec::new();
    let mut calls: HashMap<&str, Vec<Value>> = HashMap::new();
    for change in newest_first.iter().rev() {
        let (method, params) = match plain(change)? {
            Some((method, _, params)) => (method, params),
            None if change.op == "done" => ("task.done", json!({ "force": forced })),
            None => return refused("it made changes that `redo` cannot make in one call"),
        };
        let id = change.entity_id.as_str();
        let of_task = calls.entry(id).or_insert_with(|| {
            tasks.push(id);
            Vec::new()
        });
        of_task.push(json!({ "method": method, "params": params }));
    }
    let mut own = json!({});
    if calls.values().any(|other| other != &calls[tasks[0]]) {
        own = take_own(&mut calls, tasks[0]);
    }
    let changes = &calls[tasks[0]];
    if calls.values().any(|other| other != changes) {
        return refused("it did not change all of its tasks in the same way");
    }
    let refs = tasks
        .iter()
        .map(|id| Ok(json!({ "ref": number_of(tx, &json!(id))? })));
    let refs: Vec<Value> = refs.collect::<Result<_, ApiError>>()?;
    Ok(Again {
        run: Engine::task_bulk_with_own,
        params: json!({ "tasks": refs, "changes": changes, "own": own }),
    })
}

/// What each task has for itself in `calls`, by its id, with one value for each of
/// its changes, because a step can move a date more than once: the date that
/// `move_due` came to, and the tags that were new on it. In `calls` all of them
/// have those of `first` then.
fn take_own(calls: &mut HashMap<&str, Vec<Value>>, first: &str) -> Value {
    let shared = calls[first].clone();
    let mut own = json!({});
    for (id, of_task) in calls {
        let values = of_task.iter_mut().zip(&shared).map(|(call, shared)| {
            let at = match call["method"] == "tag.add" {
                true => "/params/tags",
                false => "/params/set/due",
            };
            match (call.pointer_mut(at), shared.pointer(at)) {
                (Some(value), Some(shared)) => std::mem::replace(value, shared.clone()),
                _ => Value::Null,
            }
        });
        own[*id] = values.collect();
    }
    own
}

/// A change whose call the log tells with something beside it, such as its note,
/// or that no bulk runs.
fn alone(
    tx: &Transaction,
    change: &Change,
    changes: &[Change],
    note: Option<String>,
) -> Result<(Run, Value), ApiError> {
    let p = &change.payload;
    Ok(match change.op.as_str() {
        "add" => (Engine::task_reopen, json!({})),
        "start" => {
            let mut params = named(
                p,
                &["holder", "actor", "session_id", "transcript_path", "client"],
            );
            // A start that stopped nothing had nothing to stop, or was told not to.
            params["keep"] = json!(!changes.iter().any(|c| c.op == "stop"));
            (Engine::task_start, params)
        }
        "stop" => (Engine::task_stop, json!({})),
        "done" => (Engine::task_done, done(p, note)?),
        "cancel" => {
            let how = json!({ "action": "decline", "reason": note });
            (Engine::task_triage, how)
        }
        "accept" => (Engine::task_triage, json!({ "action": "accept" })),
        "dependency.remove" => {
            let on = number_of(tx, &p["depends_on"])?;
            (Engine::dependency_remove, json!({ "depends_on": on }))
        }
        "annotation.add" => (Engine::annotation_add, json!({ "body": note })),
        "annotation.update" => {
            let text = json!({ "annotation_id": note_on(tx, p)?, "body": p["body"] });
            (Engine::annotation_update, text)
        }
        "annotation.move" => {
            let to = json!({ "annotation_id": note_on(tx, p)?, "to": number_of(tx, &p["to"])? });
            (Engine::annotation_move, to)
        }
        "adjust_tracked" => {
            let delta = signed_iso_duration(p["delta_seconds"].as_i64().unwrap_or(0));
            let how = json!({ "delta": delta, "reason": p["reason"] });
            (Engine::task_adjust_tracked, how)
        }
        "token.correct" => return refused("a count is not redone; give the correction again"),
        op => return refused(&format!("`redo` does not know `{op}`")),
    })
}

fn done(p: &Value, note: Option<String>) -> Result<Value, ApiError> {
    if p["checks_before"].is_array() {
        return refused("it passed checks, and the log does not keep their evidence");
    }
    let mut params = named(
        p,
        &["session_id", "transcript_path", "client", "tool", "model"],
    );
    params["annotation"] = json!(note);
    params["force"] = json!(p["forced"] == true);
    Ok(params)
}

/// The fields a `modify` set, with the values it stored. `tracked` is stored
/// under other names, so that one is asked for as it was.
fn set_again(p: &Value) -> Result<Value, ApiError> {
    let mut set = json!({});
    for (key, asked) in p.as_object().into_iter().flatten() {
        set[key] = match (key.as_str(), p["after"].get(key)) {
            ("before" | "after" | "claim", _) => continue,
            ("tracked", _) => asked.clone(),
            (_, Some(stored)) => stored.clone(),
            _ => return refused(&format!("the log does not say what it set `{key}` to")),
        };
    }
    Ok(set)
}

fn named(p: &Value, keys: &[&str]) -> Value {
    let found = keys.iter().filter_map(|key| Some((*key, p.get(*key)?)));
    Value::Object(found.map(|(k, v)| (k.to_string(), v.clone())).collect())
}

/// The note a change was on, if it is still there under its id.
fn note_on(tx: &Transaction, p: &Value) -> Result<Value, ApiError> {
    let sql = "SELECT EXISTS(SELECT 1 FROM annotations WHERE id = ?1 AND removed IS NULL)";
    match tx.query_row(sql, [p["id"].as_str()], |r| r.get(0))? {
        true => Ok(p["id"].clone()),
        false => refused("its note is not there any more. A redo gives a note a new id"),
    }
}

/// The text of an undone note (D389).
fn text_of(tx: &Transaction, note: &Value) -> Result<String, ApiError> {
    let sql = "SELECT body FROM undone_notes WHERE annotation_id = ?1";
    let text = tx.query_row(sql, [note["id"].as_str()], |r| r.get(0));
    match text.optional()? {
        Some(text) => Ok(text),
        None => refused("its note was removed for good since, so its text is gone"),
    }
}
