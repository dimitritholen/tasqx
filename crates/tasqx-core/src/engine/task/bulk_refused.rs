//! What a `task.bulk` could not do, collected into one refusal.

use super::*;
use crate::ErrorCode;

/// How many reasons, and how many tasks of one reason, the message spells out.
/// `data` holds all of them.
const SHOWN: usize = 10;

/// The refusals of one call, in the order they came.
#[derive(Default)]
pub(super) struct Refused(Vec<(Option<i64>, ApiError)>);

impl Refused {
    /// Keep the refusal of `task`; `None` when its ref named none. An internal
    /// error is no refusal and ends the call: SQLite may have ended the
    /// transaction with it. A ref that names no task is kept once.
    pub(super) fn add(&mut self, task: Option<i64>, e: ApiError) -> Result<(), ApiError> {
        if e.code == ErrorCode::Internal {
            return Err(e);
        }
        let said = |(t, was): &(Option<i64>, ApiError)| t.is_none() && was.message == e.message;
        if task.is_some() || !self.0.iter().any(said) {
            self.0.push((task, e));
        }
        Ok(())
    }

    /// One error for all of them, with the code of the first.
    pub(super) fn none_or_error(self) -> Result<(), ApiError> {
        let Some((_, first)) = self.0.first() else {
            return Ok(());
        };
        let row = |(task, e): &(Option<i64>, ApiError)| json!({ "short_id": task, "code": e.code, "message": e.message, "data": e.data });
        let rows: Vec<Value> = self.0.iter().map(row).collect();
        let message = format!("nothing was changed: {}", self.reasons());
        Err(ApiError::new(
            first.code,
            message,
            Some(json!({ "refused": rows })),
        ))
    }

    /// Each reason once, after the tasks it holds for.
    fn reasons(&self) -> String {
        let mut by_reason: Vec<(&str, Vec<String>)> = Vec::new();
        for (task, e) in &self.0 {
            // Some reasons name their task by themselves.
            let task = task.map(|n| format!("#{n}"));
            let task = task.filter(|t| !e.message.starts_with(&format!("{t} ")));
            match by_reason.iter_mut().find(|(why, _)| *why == e.message) {
                Some((_, tasks)) => tasks.extend(task),
                None => by_reason.push((&e.message, task.into_iter().collect())),
            }
        }
        let said = by_reason.iter().map(|(why, tasks)| match tasks.is_empty() {
            true => why.to_string(),
            false => format!("{}: {why}", first_of(tasks, ", ")),
        });
        first_of(&said.collect::<Vec<_>>(), "; ")
    }
}

fn first_of(all: &[String], between: &str) -> String {
    let shown = all[..all.len().min(SHOWN)].join(between);
    match all.len().saturating_sub(SHOWN) {
        0 => shown,
        more => format!("{shown} and {more} more"),
    }
}
