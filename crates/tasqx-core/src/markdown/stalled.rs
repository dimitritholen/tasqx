//! The one line about active tasks nobody made progress on (D359).

use jiff::Timestamp;
use serde_json::Value;

use super::cells::str_of;
use super::time::{humanize_span, whole_units};
use crate::engine::task::{cut_chars, one_line};

/// How much of a title the line keeps: it names the task, it does not show it.
const TITLE_CHARS: usize = 60;

/// The words that differ between a terminal and a tool answer.
pub struct StalledWords {
    /// How to see the tasks the line only counts.
    pub all: &'static str,
    /// What to do about the reader's own, each way with its command.
    pub own: String,
    /// What to do about one that nobody holds and somebody else started: ask
    /// first. tasqx refuses no stop there, so these words are the only guard.
    pub loose: &'static str,
}

/// The tools, for `tasqx_next`. `actor` is the name its caller passed, which
/// the calls on the caller's own claim must pass too.
pub(crate) fn stalled_tools(actor: Option<&str>) -> StalledWords {
    let named = actor.map(|a| format!("actor {}", Value::from(a)));
    let (done, stop) = match &named {
        Some(named) => (format!(" ({named})"), format!(", {named}")),
        None => (String::new(), String::new()),
    };
    StalledWords {
        all: "tasqx_list_tasks, filter \"@stalled\"",
        own: format!(
            "Finish with tasqx_complete_task{done}, stop with tasqx_work (action \"stop\"{stop}), \
             or go on and say so with tasqx_annotate_task."
        ),
        loose: "Before anything else, confirm with whoever started it, or with the user, that \
                the work has stopped; only then tasqx_complete_task or tasqx_work (action \"stop\").",
    }
}

/// Name the tasks of a `stalled` object (`task.next`,
/// [`crate::engine::task::stalled_of`]), how long each was silent and whose it
/// is. The reader's own, those nobody holds and those of another holder have a
/// sentence each, so what it says to do is about no other task.
pub fn stalled_line(stalled: &Value, now: Timestamp, words: &StalledWords) -> String {
    let tasks = stalled["tasks"].as_array().map_or(&[][..], Vec::as_slice);
    let of = |own: bool, held: bool| {
        let mine = tasks
            .iter()
            .filter(|t| t["own"] == own && t["claimed_by"].is_string() == held);
        mine.map(|t| name(t, now)).collect::<Vec<_>>().join(", ")
    };
    let mut said: Vec<String> = [
        (of(true, false), words.own.as_str()),
        (of(false, false), words.loose),
        (of(false, true), "Leave it to them."),
    ]
    .into_iter()
    .filter(|(named, _)| !named.is_empty())
    .map(|(named, act)| format!("No progress on {named}. {act}"))
    .collect();
    let total = stalled["total"].as_u64().unwrap_or(0);
    match total.saturating_sub(tasks.len() as u64) {
        0 => {}
        1 => said.push(format!("1 more is stalled: {}.", words.all)),
        n => said.push(format!("{n} more are stalled: {}.", words.all)),
    }
    said.join(" ")
}

fn name(task: &Value, now: Timestamp) -> String {
    let silent = silent_secs(task, now).unwrap_or(0);
    let who = |key: &str| task[key].as_str().map(one_line);
    let holder = match (who("claimed_by"), who("started_by")) {
        (Some(who), _) => format!(", claimed by {who}"),
        (None, Some(who)) if task["own"] == false => format!(", started by {who}"),
        (None, None) if task["own"] == false => ", no record of who started it".to_string(),
        _ => String::new(),
    };
    format!(
        "#{} {} ({}{holder})",
        task["short_id"],
        cut_chars(&one_line(&str_of(task, "title")), TITLE_CHARS),
        humanize_span(silent)
    )
}

/// How long the task of a `task.list` row has been without progress, down to
/// the whole second, minute, hour or day, `None` when it is not stalled. Whole, so the
/// mark in a table and the line under it say the same number.
fn silent_secs(task: &Value, now: Timestamp) -> Option<i64> {
    let since: Timestamp = task["stalled_since"].as_str()?.parse().ok()?;
    let secs = (now.as_second() - since.as_second()).max(0);
    let (count, unit) = whole_units(secs);
    Some(count * unit)
}

/// The same time in a table cell: `45s`, `40m`, `5h`, `3d`, and `14w` from a hundred
/// days on, so the cell keeps its width.
pub fn silent_short(task: &Value, now: Timestamp) -> Option<String> {
    let secs = silent_secs(task, now)?;
    Some(match secs {
        0..60 => format!("{secs}s"),
        60..3_600 => format!("{}m", secs / 60),
        3_600..86_400 => format!("{}h", secs / 3_600),
        86_400..8_640_000 => format!("{}d", secs / 86_400),
        _ => format!("{}w", secs / 604_800),
    })
}

/// The same time as words: `3 days`.
pub fn silent_words(task: &Value, now: Timestamp) -> Option<String> {
    silent_secs(task, now).map(humanize_span)
}
