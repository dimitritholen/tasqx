//! One command on several tasks: which it names, and the one step that changes
//! them (`task.bulk`, D393).

use serde_json::{json, Value};
use tasqx_core::{ApiError, ErrorCode};

use crate::backend::Backend;
use crate::theme::Ctx;
use crate::{render, sugar, CmdOutcome};

/// How many of `words` stand before the first that is no task number.
pub(super) fn leading_numbers(words: &[String]) -> usize {
    words.iter().take_while(|w| numbers(w).is_some()).count()
}

/// The numbers in one word. One with a space in it was quoted, so it is a title.
fn numbers(word: &str) -> Option<Vec<&str>> {
    match word.contains(char::is_whitespace) {
        true => None,
        false => sugar::task_numbers(word),
    }
}

/// The refs in `words`, each once: `1 3`, `1,3`, `#3` or an id.
pub(super) fn chosen(verb: &str, words: &[String]) -> Result<Vec<String>, ApiError> {
    if words.iter().any(|w| is_filter(w)) {
        return Err(no_filter(words, &format!("tasqx {verb} <numbers>")));
    }
    let mut refs: Vec<String> = Vec::new();
    for word in words {
        for one in numbers(word).unwrap_or_else(|| vec![word]) {
            if !refs.iter().any(|r| r == one) {
                refs.push(one.to_string());
            }
        }
    }
    Ok(refs)
}

fn is_filter(word: &str) -> bool {
    word.contains(':') || word.starts_with(['+', '@'])
}

fn no_filter(filter: &[String], then: &str) -> ApiError {
    let filter: Vec<_> = filter.iter().map(|w| quoted(w)).collect();
    ApiError::bad_request(format!(
        "a filter cannot choose the tasks here — `tasqx list {}` shows their numbers, then run \
         `{then}`",
        filter.join(" ")
    ))
}

/// `word` as a shell takes it back.
fn quoted(word: &str) -> String {
    let plain = |c: char| c.is_alphanumeric() || "-_./:@+,".contains(c);
    if !word.is_empty() && word.chars().all(plain) {
        return word.to_string();
    }
    // Inside double quotes a shell still reads these.
    match word.contains(['"', '$', '`', '!', '\\']) {
        true => format!("'{}'", word.replace('\'', r"'\''")),
        false => format!("\"{word}\""),
    }
}

/// Refuse the flags of `tasqx done` that say how one completion went: every
/// task would get them, and a token count would be counted once for each.
pub(super) fn one_at_a_time(tasks: &[String], own: &Value) -> Result<(), ApiError> {
    let Some(flag) = own.as_object().and_then(|own| own.keys().next()) else {
        return Ok(());
    };
    Err(ApiError::bad_request(format!(
        "--{} is about one completion, and each of these tasks would get it — leave it out, as \
         `tasqx done {}`, or finish the tasks one at a time",
        flag.replace('_', "-"),
        tasks.join(" ")
    )))
}

/// `task.bulk`, or the way out when the daemon is from before that method.
fn call_bulk(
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
            false => e,
        }
    })
}

/// Run `changes` on all `tasks` as one step, and name each task it changed.
pub(super) fn run_bulk(
    be: &mut Backend,
    ctx: &Ctx,
    tasks: &[String],
    changes: &[(&str, Value)],
) -> CmdOutcome {
    let entries: Vec<_> = tasks.iter().map(|t| json!({ "ref": t })).collect();
    let result = call_bulk(be, &entries, changes)?;
    let text = render::several(ctx, &result, changes, crate::clock::now());
    Ok((result, text))
}

#[cfg(test)]
mod tests;
