//! One command on several tasks: the one step that changes them (`task.bulk`,
//! D393).

use serde_json::{json, Value};
use tasqx_core::{ApiError, ErrorCode};

use crate::backend::Backend;
use crate::theme::Ctx;
use crate::{render, CmdOutcome};

pub(super) mod pick;
pub(super) mod suggest;

/// The tasks of a command whose words are all tasks.
pub(super) fn only_tasks(be: &mut Backend, words: &[String]) -> Result<pick::Picked, ApiError> {
    let first = words
        .first()
        .filter(|w| suggest::is_filter(w) && w.parse::<i64>().is_err());
    let mut picked = pick::pick(be, words)?;
    let rest = &words[picked.taken..];
    if first.is_some() || rest.iter().any(|w| suggest::is_filter(w)) {
        let filter = if first.is_some() { words } else { rest };
        return Err(suggest::no_filter(filter));
    }
    // No task either; the core says so.
    picked.typed.extend_from_slice(rest);
    Ok(picked)
}

/// `task.bulk`, or the way out when the daemon is from before that method.
pub(super) fn call_bulk(
    be: &mut Backend,
    tasks: &[Value],
    changes: &[(&str, Value)],
) -> Result<Value, ApiError> {
    let changes: Vec<_> = changes
        .iter()
        .map(|(method, params)| json!({ "method": method, "params": params }))
        .collect();
    let params = json!({ "tasks": tasks, "changes": changes });
    be.call("task.bulk", &params).map_err(|e| {
        let unknown = e.message.starts_with("unknown method: task.bulk");
        match unknown && e.code == ErrorCode::BadRequest {
            true => ApiError::bad_request(
                "nothing was changed: the running tasqx daemon is older than this tasqx and \
                 cannot make these changes as one step — stop the daemon, start it again with \
                 `tasqx daemon`, and repeat the command",
            ),
            false => name_all(e),
        }
    })
}

/// The refusal with every task in it, each reason once. The message of the core
/// stops at ten; its `data` has all of them.
fn name_all(e: ApiError) -> ApiError {
    let refused = e.data.as_ref().and_then(|d| d["refused"].as_array());
    let Some(refused) = refused.filter(|all| !all.is_empty()) else {
        return e;
    };
    let mut by_reason: Vec<(&str, Vec<String>)> = Vec::new();
    for one in refused {
        let why = one["message"].as_str().unwrap_or_default();
        let task = one["short_id"].as_i64().map(|n| format!("#{n}"));
        match by_reason.iter_mut().find(|(reason, _)| *reason == why) {
            Some((_, tasks)) => tasks.extend(task),
            None => by_reason.push((why, task.into_iter().collect())),
        }
    }
    let said = by_reason.iter().map(|(why, tasks)| match tasks.is_empty() {
        true => why.to_string(),
        false => format!("{}: {why}", tasks.join(", ")),
    });
    let message = format!(
        "nothing was changed: {}",
        said.collect::<Vec<_>>().join("; ")
    );
    ApiError::new(e.code, message, e.data)
}

/// Run `changes` on all `tasks` as one step, and name the tasks it changed.
pub(super) fn run_bulk(
    be: &mut Backend,
    ctx: &Ctx,
    tasks: &[String],
    changes: &[(&str, Value)],
) -> CmdOutcome {
    run_bulk_shown(be, ctx, tasks, changes, &[])
}

/// [`run_bulk`], with the tasks as they were `before` for the `was` of a change.
pub(super) fn run_bulk_shown(
    be: &mut Backend,
    ctx: &Ctx,
    tasks: &[String],
    changes: &[(&str, Value)],
    before: &[Value],
) -> CmdOutcome {
    let entries: Vec<_> = tasks.iter().map(|t| json!({ "ref": t })).collect();
    let result = call_bulk(be, &entries, changes)?;
    let text = render::several(ctx, &result, changes, before, crate::clock::now());
    Ok((result, text))
}

#[cfg(test)]
mod tests;
