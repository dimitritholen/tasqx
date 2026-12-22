//! The one line about active tasks nobody made progress on (D359).

use jiff::Timestamp;
use serde_json::Value;

use super::cells::str_of;
use super::time::{humanize_span, whole_units};
use crate::engine::task::cut_chars;

/// How much of a title the line keeps: it names the task, it does not show it.
const TITLE_CHARS: usize = 60;

/// The words that differ between a terminal and a tool answer.
pub struct StalledWords {
    /// How to see the tasks the line only counts.
    pub all: &'static str,
    /// What to do about them, each way with its command.
    pub act: &'static str,
}

/// The tools, for `tasqx_next`.
pub(crate) const STALLED_TOOLS: StalledWords = StalledWords {
    all: "tasqx_list_tasks, filter \"@stalled\"",
    act: "Finish with tasqx_complete_task, stop with tasqx_work (action \"stop\"), \
          or go on and say so with tasqx_annotate_task.",
};

/// Name the tasks of a `stalled` object (`task.next`,
/// [`crate::engine::task::stalled_of`]), how long each was silent and who else
/// holds it, then what to do.
///
/// Tasks of other holders come last, so when the first one is somebody else's
/// they all are, and the line asks nothing of its reader.
pub fn stalled_line(stalled: &Value, now: Timestamp, words: &StalledWords) -> String {
    let tasks = stalled["tasks"].as_array().map_or(&[][..], Vec::as_slice);
    let named: Vec<String> = tasks.iter().map(|t| name(t, now)).collect();
    let total = stalled["total"].as_u64().unwrap_or(0);
    let more = match total.saturating_sub(named.len() as u64) {
        0 => String::new(),
        n => format!(" and {n} more ({})", words.all),
    };
    let act = match tasks.first() {
        Some(t) if t["claimed_by"].is_null() => format!(" {}", words.act),
        _ => String::new(),
    };
    format!("No progress on {}{more}.{act}", named.join(", "))
}

fn name(task: &Value, now: Timestamp) -> String {
    let silent = silent_secs(task, now).unwrap_or(0);
    let holder = match task["claimed_by"].as_str() {
        Some(who) => format!(", claimed by {who}: leave it to them"),
        None => String::new(),
    };
    format!(
        "#{} {} ({}{holder})",
        task["short_id"],
        cut_chars(&str_of(task, "title"), TITLE_CHARS),
        humanize_span(silent)
    )
}

/// How long the task of a `task.list` row has been without progress, down to
/// the whole minute, hour or day, `None` when it is not stalled. Whole, so the
/// mark in a table and the line under it say the same number.
fn silent_secs(task: &Value, now: Timestamp) -> Option<i64> {
    let since: Timestamp = task["stalled_since"].as_str()?.parse().ok()?;
    let secs = (now.as_second() - since.as_second()).max(0);
    let (count, unit) = whole_units(secs);
    Some(count * unit)
}

/// The same time in a table cell: `40m`, `5h`, `3d`, and `14w` from a hundred
/// days on, so the cell keeps its width.
pub fn silent_short(task: &Value, now: Timestamp) -> Option<String> {
    let secs = silent_secs(task, now)?;
    Some(match secs {
        0..3_600 => format!("{}m", secs / 60),
        3_600..86_400 => format!("{}h", secs / 3_600),
        86_400..8_640_000 => format!("{}d", secs / 86_400),
        _ => format!("{}w", secs / 604_800),
    })
}

/// The same time as words: `3 days`.
pub fn silent_words(task: &Value, now: Timestamp) -> Option<String> {
    silent_secs(task, now).map(humanize_span)
}
