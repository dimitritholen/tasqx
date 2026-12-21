//! One task of the list: what it draws and what a query searches in it.

use serde_json::Value;

use crate::render;
use crate::tui::fuzzy;

/// One candidate task: the `task.list` row as the store sent it, for
/// `render::task_row` to lay out, plus what the search reads.
///
/// Constructed only through [`Row::new`], which is where the searchable
/// `fields` are derived FROM the sanitised text (D19), so a query cannot match
/// on bytes the screen never draws. The drawn text is sanitised where it is
/// drawn, by the same `render::task_row` and `render::task_detail` the printed
/// commands go through; [`painted_line`](crate::tui::painted_line) then honours only
/// the painter's own escapes.
pub struct Row {
    /// What the screen shows, and what the reader and the agent call the task.
    pub short_id: i64,
    /// The task's UUID: what a read, a start or a launch acts on (D320). A
    /// short id can pass to another task while the screen is open.
    pub id: String,
    /// Sanitised: the scrollback line after `s` names the task by it.
    pub title: String,
    pub(super) task: Value,
    /// The id, the title, the project and the tag list, lowercased and kept
    /// SEPARATE: a term matches this row when it is a subsequence of any ONE
    /// of them.
    ///
    /// One concatenated haystack was the first version and it was wrong in a
    /// way that only shows up on real data: a subsequence may take each letter
    /// from a different field, so with every task in `work.tasqx` the query
    /// `wac` matched "Publish API docs" — `w` from the project, `a` from
    /// `tasqx`, `c` from `docs`. Per field, the letters have to come from one
    /// thing the reader can see.
    ///
    /// Priority is deliberately absent: `H` is one letter that also appears in
    /// half the titles in any store.
    pub(super) fields: [String; 4],
}

impl Row {
    pub fn new(task: Value) -> Self {
        let text = |key: &str| render::san(task.get(key).and_then(Value::as_str).unwrap_or(""));
        let short_id = task.get("short_id").and_then(Value::as_i64).unwrap_or(0);
        let title = text("title");
        let project = text("project");
        let tags = render::san(
            &task
                .get("tags")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join(" ")
                })
                .unwrap_or_default(),
        );
        let fields = [
            short_id.to_string(),
            title.to_lowercase(),
            project.to_lowercase(),
            tags.to_lowercase(),
        ];
        Row {
            short_id,
            id: text("id"),
            title,
            task,
            fields,
        }
    }

    /// How well this row matches every term of an already-lowercased query,
    /// or `None` when some term matches no field (D100, with D121's
    /// whole-term bonus, D124).
    pub(super) fn score(&self, terms: &[&str]) -> Option<i64> {
        fuzzy::score_terms(&self.fields, &FIELD_WEIGHT, terms)
    }
}

/// Per-field bonus on top of a term's match score, in `fields`' order (id,
/// title, project, tags): the thing with a name outranks incidental metadata
/// (audit #203).
const FIELD_WEIGHT: [i64; 4] = [250, 250, 50, 50];

/// What is said when a task shown on this screen is no longer in the store:
/// `done` names what therefore did not happen.
pub(crate) fn gone(short_id: i64, done: &str) -> String {
    format!("#{short_id} no longer exists; nothing {done}")
}
