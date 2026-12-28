//! The tasks that a filter or a range chooses (D393). They are read once, with
//! their revisions: what the question shows is what changes.

use serde_json::{json, Value};
use tasqx_core::engine::task::MAX_TASK_LIST_LIMIT;
use tasqx_core::filter::{from_argv, split_words, Filter};
use tasqx_core::types::Status;
use tasqx_core::ApiError;

use super::pick::{is_task, range, Picked};
use crate::backend::Backend;
use crate::now_ts;
use crate::render;
use crate::verbs::list::open_statuses_filter;

/// The chosen tasks, and what was left out.
pub(crate) struct Found {
    pub(crate) rows: Vec<Value>,
    /// Tasks that are not open, and so stay as they are.
    pub(crate) closed: u64,
    /// Numbers in a range that no task has.
    pub(crate) unused: u64,
}

/// The filter in `words`. Everything it could mean by accident is refused.
pub(crate) fn filter_of(words: &[String]) -> Result<String, ApiError> {
    let text = from_argv(words);
    let parts = split_words(&text, "filter").map_err(refused)?;
    if parts.is_empty() {
        return Err(ApiError::bad_request(
            "an empty filter would choose every task — say what they have in common, as `+urgent`",
        ));
    }
    if parts.iter().any(|part| is_task(&part.text)) {
        return Err(ApiError::bad_request(
            "choose the tasks by their numbers or with a filter, not with both",
        ));
    }
    if let Some(bare) = parts.iter().find(|part| is_bare(&part.text)) {
        return Err(ApiError::bad_request(format!(
            "`{}` is not the number of a task — to choose by a word in the title, write `title:` \
             before it",
            bare.text
        )));
    }
    Filter::parse(&text, now_ts()).map_err(refused)?;
    Ok(text)
}

/// A word that `tasqx list` would look for in the titles.
fn is_bare(word: &str) -> bool {
    let word = word.trim_matches(['(', ')']);
    !(word.is_empty()
        || word.contains(':')
        || word.starts_with(['+', '-', '@'])
        || ["and", "or"].contains(&word))
}

fn refused(e: tasqx_core::filter::FilterError) -> ApiError {
    ApiError::bad_request(String::from(e))
}

/// The tasks of `filter`; without a status in it, only the open ones.
pub(crate) fn by_filter(be: &mut Backend, filter: &str) -> Result<Found, ApiError> {
    let any = Filter::parse(filter, now_ts())
        .map_err(refused)?
        .constrains_status();
    let (asked, closed) = match any {
        true => (filter.to_string(), 0),
        false => {
            let shut = format!("({filter}) and (status:done or status:cancelled)");
            let shut = page(be, &shut, 1, 0)?["total"].as_u64().unwrap_or(0);
            (format!("({filter}) and ({})", open_statuses_filter()), shut)
        }
    };
    let listed = page(be, &asked, MAX_TASK_LIST_LIMIT, 0)?;
    let total = listed["total"].as_u64().unwrap_or(0);
    if total > MAX_TASK_LIST_LIMIT {
        return Err(too_many(total));
    }
    let found = Found {
        rows: listed["tasks"].as_array().cloned().unwrap_or_default(),
        closed,
        unused: 0,
    };
    found.or_none(&format!("`{filter}`"))
}

/// The tasks of numbers and ranges. A range takes only the open ones in it; a
/// number that stands by itself is taken as it was typed.
pub(crate) fn by_number(be: &mut Backend, picked: &Picked) -> Result<Found, ApiError> {
    let all = every_task(be)?;
    let number = |row: &Value| row["short_id"].as_i64().unwrap_or_default();
    let (mut ranges, mut alone) = (Vec::new(), Vec::new());
    for task in picked.tasks() {
        let is_it = |row: &&Value| match task.parse::<i64>() {
            Ok(n) => number(row) == n,
            Err(_) => row["id"]
                .as_str()
                .is_some_and(|id| id.eq_ignore_ascii_case(&task)),
        };
        match range(&task) {
            Some(range) => ranges.push(range),
            None => {
                alone.push(all.iter().find(is_it).map(number).ok_or_else(|| {
                    ApiError::not_found(format!("no task with number {task}"), None)
                })?)
            }
        }
    }
    let within = |n: i64| ranges.iter().any(|(from, to)| (*from..=*to).contains(&n));
    let (mut rows, mut closed, mut used) = (Vec::new(), 0, 0);
    for row in all {
        let n = number(&row);
        used += u64::from(within(n));
        if alone.contains(&n) || within(n) && is_open(&row) {
            rows.push(row);
        } else if within(n) {
            closed += 1;
        }
    }
    if rows.len() as u64 > MAX_TASK_LIST_LIMIT {
        return Err(too_many(rows.len() as u64));
    }
    let found = Found {
        rows,
        closed,
        unused: size(ranges).saturating_sub(used),
    };
    found.or_none("the range")
}

fn every_task(be: &mut Backend) -> Result<Vec<Value>, ApiError> {
    let mut all = Vec::new();
    loop {
        let rows = page(be, "status:any", MAX_TASK_LIST_LIMIT, all.len())?;
        let rows = rows["tasks"].as_array().cloned().unwrap_or_default();
        let last = (rows.len() as u64) < MAX_TASK_LIST_LIMIT;
        all.extend(rows);
        if last {
            return Ok(all);
        }
    }
}

/// How many numbers there are in `ranges`, one in two of them once.
fn size(mut ranges: Vec<(i64, i64)>) -> u64 {
    ranges.sort_unstable();
    let (mut size, mut next) = (0, i64::MIN);
    for (from, to) in ranges {
        let from = from.max(next);
        if from <= to {
            size += from.abs_diff(to) + 1;
            next = to.saturating_add(1);
        }
    }
    size
}

/// As the filter without a status has it: a proposal in triage is left out.
fn is_open(row: &Value) -> bool {
    let status = row["status"].as_str().unwrap_or_default();
    let mut open = Status::ALL.iter().filter(|s| s.is_open());
    open.any(|s| s.as_str() == status && *s != Status::Triage)
}

impl Found {
    /// The tasks that get a line of their own.
    pub(crate) fn first(&self) -> &[Value] {
        &self.rows[..self.rows.len().min(render::SHOWN)]
    }

    fn or_none(mut self, named: &str) -> Result<Found, ApiError> {
        self.rows.sort_by_key(|row| row["short_id"].as_i64());
        if !self.rows.is_empty() {
            return Ok(self);
        }
        let closed = match self.closed {
            0 => String::new(),
            n => format!(" — not open: {n}"),
        };
        let message = format!("there is no task to change in {named}{closed}");
        Err(ApiError::not_found(message, None))
    }
}

fn too_many(total: u64) -> ApiError {
    ApiError::bad_request(format!(
        "that is {total} tasks, and one command changes at most {MAX_TASK_LIST_LIMIT}"
    ))
}

/// What a line of the question can show as the old value, and the revision.
fn page(be: &mut Backend, filter: &str, limit: u64, offset: usize) -> Result<Value, ApiError> {
    let fields = [
        "id",
        "short_id",
        "title",
        "status",
        "_rev",
        "project",
        "priority",
        "due",
        "scheduled",
        "wait",
        "recurrence",
        "remind",
        "estimate",
        "tracked",
        "budget_tokens",
    ];
    let ask = json!({ "filter": filter, "fields": fields, "limit": limit, "offset": offset });
    be.call("task.list", &ask)
}
