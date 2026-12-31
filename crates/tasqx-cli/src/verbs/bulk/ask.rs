//! The question before a filter or a range changes its tasks.

use std::collections::HashMap;
use std::io::{BufRead, IsTerminal, Write};

use serde_json::{json, Value};
use tasqx_core::ApiError;

use super::call_bulk;
use super::choose::{Choice, Found};
use super::suggest::Flag;
use crate::backend::Backend;
use crate::theme::{detect_stderr_cols, Caps, Ctx};
use crate::tui::discard_typed_input;
use crate::{render, CmdOutcome};

/// How a command that chooses tasks was given.
#[derive(Clone, Copy)]
pub(crate) struct How {
    /// Change them without the question.
    pub(crate) yes: bool,
    /// The answer is JSON, so nobody is there to ask.
    pub(crate) json: bool,
}

impl How {
    /// `flags`, and `--yes` when that was given.
    pub(crate) fn with(self, mut flags: Vec<Flag>) -> Vec<Flag> {
        if self.yes {
            flags.push(("yes".to_string(), None));
        }
        flags
    }
}

/// Run `changes` on the tasks of `choice`, after a yes. The revisions go
/// along, so a task that changed since it was read stops all of it.
pub(crate) fn run_found(
    be: &mut Backend,
    ctx: &Ctx,
    how: How,
    choice: &Choice,
    changes: &[(&str, Value)],
) -> CmdOutcome {
    let mut found = choice.find(be)?;
    let moves = |(_, params): &(&str, Value)| !params["set"]["move_due"].is_null();
    if changes.iter().any(moves) {
        found = found.only_dated()?;
    }
    let there = std::io::stdin().is_terminal()
        && std::io::stdout().is_terminal()
        && std::io::stderr().is_terminal();
    if !how.yes && (how.json || !there) {
        // What refuses says so here too: `--yes` would not change these tasks.
        call_bulk(be, &entries(&found), changes, true)?;
        return Err(ApiError::bad_request(format!(
            "this would change {}, and there is nobody to ask here, so nothing was changed — add \
             --yes to do it without the question",
            render::tasks(found.rows.len())
        )));
    }
    let mut person = |question: &str| {
        eprint!("{question}");
        // What was typed before the question was shown is no answer to it.
        discard_typed_input();
        let _ = std::io::stderr().flush();
        says_yes(std::io::stdin().lock())
    };
    let ask: Option<Ask> = (!how.yes).then_some(&mut person);
    after_a_yes(be, ctx, (choice, &found, changes), ask)
}

type Ask<'a> = &'a mut dyn FnMut(&str) -> bool;

fn after_a_yes(
    be: &mut Backend,
    ctx: &Ctx,
    (choice, found, changes): (&Choice, &Found, &[(&str, Value)]),
    ask: Option<Ask>,
) -> CmdOutcome {
    let entries = entries(found);
    if let Some(ask) = ask {
        // The same changes, taken back: what refuses says so before the question.
        let tried = call_bulk(be, &entries, changes, true)?;
        let to = Ctx::new(ctx.theme.clone(), Caps::detect_stderr()).with_cols(detect_stderr_cols());
        let now = crate::clock::now();
        if !ask(&render::question(&to, &tried, changes, found, now)) {
            return Err(ApiError::bad_request(
                "the answer was not yes, so nothing was changed",
            ));
        }
        still_as_shown(be, choice, &found.rows)?;
    }
    let result = call_bulk(be, &entries, changes, false)?;
    let now = crate::clock::now();
    let text = render::several(ctx, &result, changes, found.first(), now);
    Ok((result, text))
}

fn entries(found: &Found) -> Vec<Value> {
    found.rows.iter().map(entry).collect()
}

/// A number can be another task by the time of the yes, so the id goes along. One
/// from an import can read as the number of another task; that one does not.
fn entry(row: &Value) -> Value {
    let id = row["id"].as_str().filter(|id| render::is_uuid(id));
    let task = id.map_or(row["short_id"].clone(), Value::from);
    json!({ "ref": task, "expected_rev": row["_rev"] })
}

/// Refuse when a task is no longer what the question read of it. An import can
/// change it and leave the revision as it is.
fn still_as_shown(be: &mut Backend, choice: &Choice, shown: &[Value]) -> Result<(), ApiError> {
    let stopped = |e: ApiError| {
        ApiError::new(
            e.code,
            format!("nothing was changed: {}", e.message),
            e.data,
        )
    };
    let now = choice.read(be, u64::MAX).map_err(stopped)?.rows;
    let now: HashMap<_, _> = now.iter().map(|row| (row["id"].as_str(), row)).collect();
    // A clock that runs and a wait that ends change these without anybody.
    let by_itself = |field: &str| ["status", "tracked"].contains(&field);
    let same = |row: &Value| {
        let (fields, other) = (row.as_object(), now.get(&row["id"].as_str()));
        let mut fields = fields.into_iter().flatten();
        other.is_some_and(|other| fields.all(|(f, was)| by_itself(f) || other[f] == *was))
    };
    let gone: Vec<_> = shown
        .iter()
        .filter(|row| !same(row))
        .map(|row| format!("#{}", row["short_id"]))
        .collect();
    if gone.is_empty() {
        return Ok(());
    }
    Err(stopped(ApiError::conflict(format!(
        "{} changed while the question was open — repeat the command to see what it is now",
        gone.join(", ")
    ))))
}

/// Only a typed yes is one: Enter and the end of the input are a no.
fn says_yes(mut input: impl BufRead) -> bool {
    let mut line = String::new();
    let read = input.read_line(&mut line).is_ok();
    read && matches!(line.trim().to_ascii_lowercase().as_str(), "y" | "yes")
}

#[cfg(test)]
mod tests;
