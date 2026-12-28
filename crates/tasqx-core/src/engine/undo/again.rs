//! The call that wrote a step, built again from what the log says of it.

use std::collections::HashMap;

use super::change::Change;
use super::*;

type Run = fn(&Engine, &Value) -> Result<Value, ApiError>;

/// The handler that runs a step again, with its params.
pub(super) struct Again {
    pub(super) run: Run,
    pub(super) params: Value,
}

/// The call behind the changes of an undone step (D394).
///
/// It asks for the values the first run resolved, so `tomorrow` stays the day it
/// was. What a call writes beside its own change, such as the timer a `start`
/// stopped, it writes again by itself.
pub(super) fn call(tx: &Transaction, changes: &[Change]) -> Result<Again, ApiError> {
    let beside = |op: &str| ["annotation.add", "stop"].contains(&op);
    let own: Vec<&Change> = changes.iter().filter(|c| !beside(&c.op)).collect();
    let change = match (own.as_slice(), changes) {
        ([one], _) => *one,
        ([], [one, ..]) => one,
        ([], []) => return Err(ApiError::conflict("it wrote nothing.")),
        (several, _) => return bulk(several),
    };
    let (run, with) = match plain(change) {
        Some((_, run, with)) => (run, with),
        None => with_the_rest(tx, change, changes)?,
    };
    let mut params = json!({ "ref": change.entity_id, "actor": storage::current_actor() });
    for (key, value) in with.as_object().into_iter().flatten() {
        params[key] = value.clone();
    }
    Ok(Again { run, params })
}

/// The changes that say all of their call by themselves, by the name of its
/// method. `task.bulk` runs these, and `done`.
fn plain(change: &Change) -> Option<(&'static str, Run, Value)> {
    let p = &change.payload;
    Some(match change.op.as_str() {
        "cancel" if p["from"] != "triage" => ("task.cancel", Engine::task_cancel, json!({})),
        "modify" => (
            "task.modify",
            Engine::task_modify,
            json!({ "set": set_again(p) }),
        ),
        "tag.add" => ("tag.add", Engine::tag_add, named(p, &["tags"])),
        "tag.remove" => ("tag.remove", Engine::tag_remove, named(p, &["tags"])),
        _ => return None,
    })
}

/// Several changes in one step are of a `task.bulk` (D393): the same ones on each
/// of its tasks.
fn bulk(newest_first: &[&Change]) -> Result<Again, ApiError> {
    let refused = || {
        ApiError::conflict(
            "it made several changes in one call, and `redo` cannot make them together again.",
        )
    };
    let forced = newest_first.iter().any(|c| c.payload["forced"] == true);
    let mut tasks: Vec<&str> = Vec::new();
    let mut calls: HashMap<&str, Vec<Value>> = HashMap::new();
    for change in newest_first.iter().rev() {
        let (method, params) = match plain(change) {
            Some((method, _, params)) => (method, params),
            None if change.op == "done" => ("task.done", json!({ "force": forced })),
            None => return Err(refused()),
        };
        let id = change.entity_id.as_str();
        let of_task = calls.entry(id).or_insert_with(|| {
            tasks.push(id);
            Vec::new()
        });
        of_task.push(json!({ "method": method, "params": params }));
    }
    let changes = &calls[tasks[0]];
    if calls.values().any(|other| other != changes) {
        return Err(refused());
    }
    let refs: Vec<Value> = tasks.iter().map(|id| json!({ "ref": id })).collect();
    Ok(Again {
        run: Engine::task_bulk,
        params: json!({ "tasks": refs, "changes": changes }),
    })
}

/// A change whose call the log tells with something beside it, such as its note,
/// or that no bulk runs.
fn with_the_rest(
    tx: &Transaction,
    change: &Change,
    changes: &[Change],
) -> Result<(Run, Value), ApiError> {
    let note = changes.iter().find(|c| c.op == "annotation.add");
    let note = note.map(|note| text_of(tx, &note.payload)).transpose()?;
    let p = &change.payload;
    Ok(match change.op.as_str() {
        "add" => (Engine::task_reopen, json!({})),
        "start" => {
            let keep = !changes.iter().any(|c| c.op == "stop");
            (Engine::task_start, start(tx, change, keep)?)
        }
        "stop" => (Engine::task_stop, json!({})),
        "done" => (Engine::task_done, done(tx, p, note)?),
        "cancel" => {
            let how = json!({ "action": "decline", "reason": note });
            (Engine::task_triage, how)
        }
        "accept" => (Engine::task_triage, json!({ "action": "accept" })),
        "dependency.remove" => (Engine::dependency_remove, named(p, &["depends_on"])),
        "annotation.add" => (Engine::annotation_add, json!({ "body": note })),
        "annotation.update" => {
            let text = json!({ "annotation_id": p["id"], "body": p["body"] });
            (Engine::annotation_update, text)
        }
        "annotation.move" => {
            let to = json!({ "ref": p["from"], "annotation_id": p["id"], "to": p["to"] });
            (Engine::annotation_move, to)
        }
        "adjust_tracked" => {
            let delta = signed_iso_duration(p["delta_seconds"].as_i64().unwrap_or(0));
            let how = json!({ "delta": delta, "reason": p["reason"] });
            (Engine::task_adjust_tracked, how)
        }
        "token.correct" => (Engine::token_add, count(p)),
        op => {
            let why = format!("`{op}` cannot be done again by `redo`.");
            return Err(ApiError::conflict(why));
        }
    })
}

/// No claim is taken (D392), and a start by the holder of one could renew it.
fn start(tx: &Transaction, change: &Change, keep: bool) -> Result<Value, ApiError> {
    let claim = crate::engine::task::live_claim_on(tx, &change.entity_id, crate::clock::now())?;
    if let Some((by, _)) = claim {
        return Err(ApiError::conflict(format!(
            "it is claimed by {by} now, and `redo` changes no claim. Nothing was changed; \
             `tasqx start <ref> --holder {by}` starts it."
        )));
    }
    let mut params = named(
        &change.payload,
        &["holder", "actor", "session_id", "transcript_path", "client"],
    );
    // A start that stopped nothing had nothing to stop, or was told not to.
    params["keep"] = json!(keep);
    Ok(params)
}

fn done(tx: &Transaction, p: &Value, note: Option<String>) -> Result<Value, ApiError> {
    let mut params = named(
        p,
        &["session_id", "transcript_path", "client", "tool", "model"],
    );
    let checks = p["checks_before"].as_array().into_iter().flatten();
    let ids: Vec<&str> = checks.filter_map(|check| check["id"].as_str()).collect();
    let mut evidence = None;
    for id in &ids {
        evidence = evidence.or(kept(tx, id)?);
    }
    params["checks_passed"] = json!(ids);
    params["evidence"] = json!(evidence);
    params["annotation"] = json!(note);
    params["force"] = json!(p["forced"] == true);
    Ok(params)
}

/// The fields a `modify` set, with the values it stored.
fn set_again(p: &Value) -> Value {
    let before = p["before"].as_object().into_iter().flatten();
    let asked = before.filter_map(|(key, _)| Some((key, p.get(key)?)));
    let value = |(key, raw): (&String, &Value)| {
        let stored = p["after"].get(key).unwrap_or(raw);
        (key.clone(), stored.clone())
    };
    Value::Object(asked.map(value).collect())
}

/// The correction of a count, by whoever made it: a correction replaces the
/// counts of its own reporter.
fn count(p: &Value) -> Value {
    let of_it = ["tool", "model", "source", "confidence"];
    let split = [
        "input_tokens",
        "output_tokens",
        "cache_read_tokens",
        "cache_creation_tokens",
    ];
    // A row holds both, and a call names the one or the other.
    let counts: &[&str] = match p["total_tokens"].as_i64() {
        Some(1..) => &["total_tokens"],
        _ => &split,
    };
    let mut params = named(p, &[&of_it, counts].concat());
    params["actor"] = p["by"].clone();
    params["correct"] = json!(true);
    params
}

fn named(p: &Value, keys: &[&str]) -> Value {
    let found = keys.iter().filter_map(|key| Some((*key, p.get(*key)?)));
    Value::Object(found.map(|(k, v)| (k.to_string(), v.clone())).collect())
}

/// The text of an undone note (D389).
fn text_of(tx: &Transaction, note: &Value) -> Result<String, ApiError> {
    let text = kept(tx, note["id"].as_str().unwrap_or(""))?;
    text.ok_or_else(|| {
        ApiError::conflict("its note was removed for good since, so its text is gone.")
    })
}

fn kept(tx: &Transaction, id: &str) -> Result<Option<String>, ApiError> {
    let sql = "SELECT body FROM undone_notes WHERE annotation_id = ?1";
    Ok(tx.query_row(sql, [id], |r| r.get(0)).optional()?)
}
