//! The tasks that a filter or a range chooses (D393). They are read once, with
//! their revisions: what the question shows is what changes.

use serde_json::{json, Value};
use tasqx_core::engine::task::MAX_TASK_LIST_LIMIT;
use tasqx_core::filter::{bare_words, from_argv, Filter};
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
    /// Tasks without the due date that has to move.
    pub(crate) undated: u64,
    /// The tasks that were named by a number of their own.
    pub(crate) typed: Vec<i64>,
}

/// What the words of a command choose. It can be read again after the question.
pub(crate) enum Choice {
    Filter(String),
    Numbers(Picked),
}

impl Choice {
    /// The chosen tasks in the order of their numbers, or why there are none.
    pub(crate) fn find(&self, be: &mut Backend) -> Result<Found, ApiError> {
        let found = self.read(be, MAX_TASK_LIST_LIMIT)?;
        match found.rows.len() as u64 {
            0 => Err(self.none(found.closed)),
            total => at_most(MAX_TASK_LIST_LIMIT, total).map(|()| found),
        }
    }

    /// The tasks it chooses now. A filter that has more than `most` is refused
    /// before all of them are read.
    pub(crate) fn read(&self, be: &mut Backend, most: u64) -> Result<Found, ApiError> {
        match self {
            Choice::Filter(filter) => by_filter(be, filter, most),
            Choice::Numbers(picked) => by_number(be, picked),
        }
    }

    fn none(&self, closed: u64) -> ApiError {
        let named = match self {
            Choice::Filter(filter) => format!("`{filter}`"),
            Choice::Numbers(_) => "the range".to_string(),
        };
        let closed = match closed {
            0 => String::new(),
            n => format!(" — not open: {n}"),
        };
        let message = format!("there is no task to change in {named}{closed}");
        ApiError::not_found(message, None)
    }
}

/// The filter in `words`. Everything it could mean by accident is refused.
pub(crate) fn filter_of(words: &[String]) -> Result<Choice, ApiError> {
    let text = from_argv(words);
    if text.trim().is_empty() {
        return Err(ApiError::bad_request(
            "an empty filter would choose every task — say what they have in common, as `+urgent`",
        ));
    }
    let bare = bare_words(&text, now_ts()).map_err(refused)?;
    if bare.iter().any(|word| is_task(word)) {
        return Err(ApiError::bad_request(
            "choose the tasks by their numbers or with a filter, not with both",
        ));
    }
    if let Some(word) = bare.first() {
        return Err(ApiError::bad_request(format!(
            "`{word}` is not the number of a task — to choose by a word in the title, write \
             `title:` before it"
        )));
    }
    Filter::parse(&text, now_ts()).map_err(refused)?;
    Ok(Choice::Filter(text))
}

fn refused(e: tasqx_core::filter::FilterError) -> ApiError {
    ApiError::bad_request(String::from(e))
}

/// The tasks of `filter`; without a status in it, only the open ones.
fn by_filter(be: &mut Backend, filter: &str, most: u64) -> Result<Found, ApiError> {
    let any = Filter::parse(filter, now_ts())
        .map_err(refused)?
        .constrains_status();
    let (asked, closed) = match any {
        true => (filter.to_string(), 0),
        false => {
            let shut = format!("({filter}) and (status:done or status:cancelled or status:triage)");
            let shut = page(be, &shut, 1, 0)?["total"].as_u64().unwrap_or(0);
            (format!("({filter}) and ({})", open_statuses_filter()), shut)
        }
    };
    Ok(Found {
        rows: every_task(be, &asked, most)?,
        closed,
        unused: 0,
        undated: 0,
        typed: Vec::new(),
    })
}

/// The tasks of numbers and ranges. A range takes only the open ones in it; a
/// number that stands by itself is taken as it was typed.
fn by_number(be: &mut Backend, picked: &Picked) -> Result<Found, ApiError> {
    let all = every_task(be, "status:any", u64::MAX)?;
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
    Ok(Found {
        rows,
        closed,
        unused: size(ranges).saturating_sub(used),
        undated: 0,
        typed: alone,
    })
}

fn at_most(most: u64, total: u64) -> Result<(), ApiError> {
    match total > most {
        false => Ok(()),
        true => Err(ApiError::bad_request(format!(
            "that is {total} tasks, and one command changes at most {most}"
        ))),
    }
}

/// Every task of `filter`, in the order of the numbers: that one stays the same
/// from page to page.
fn every_task(be: &mut Backend, filter: &str, most: u64) -> Result<Vec<Value>, ApiError> {
    let mut all = Vec::new();
    loop {
        let rows = page(be, filter, MAX_TASK_LIST_LIMIT, all.len())?;
        at_most(most, rows["total"].as_u64().unwrap_or(0))?;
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

    /// Leave out the tasks without a due date. One that was typed stays, so that
    /// it is refused by its number.
    pub(crate) fn only_dated(mut self) -> Result<Found, ApiError> {
        let all = self.rows.len();
        let typed = |row: &Value| self.typed.iter().any(|n| row["short_id"] == *n);
        self.rows.retain(|row| !row["due"].is_null() || typed(row));
        self.undated = (all - self.rows.len()) as u64;
        match self.rows.is_empty() {
            false => Ok(self),
            true => Err(ApiError::bad_request(format!(
                "there is no due date to move in {}",
                render::tasks(all)
            ))),
        }
    }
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
    let ask = json!({
        "filter": filter, "fields": fields, "sort": ["short_id"], "limit": limit, "offset": offset
    });
    be.call("task.list", &ask)
}
