//! The row under a cursor: which task, which project, and how many there are.

use super::demand::URGENT_ROWS;
use super::panel_id::PanelId;
use super::sections::{Dashboard, ProjectRow};
use super::task::Task;

/// The open tasks of `project` (`None`: the ones with no project), most
/// urgent first — what PROJECTS lists under its table.
pub fn urgent_in<'a>(dash: &'a Dashboard, project: Option<&str>) -> Vec<&'a Task> {
    let mut rows: Vec<&Task> = dash
        .tasks
        .groups
        .iter()
        .flat_map(|g| &g.rows)
        // Open, agreed work only: under `touched` the list also carries closed
        // rows and proposals in triage, and neither is waiting to be done.
        .filter(|t| t.project() == project && t.status.is_open() && !t.is_triage())
        .collect();
    rows.sort_by(|a, b| {
        b.urgency
            .total_cmp(&a.urgency)
            .then(a.short_id.cmp(&b.short_id))
    });
    rows.truncate(URGENT_ROWS);
    rows
}

/// How many SELECTABLE rows `id` has — what the cursor counts.
///
/// A sibling of [`demand`](fn@super::demand) and not a use of it: `demand` counts body LINES,
/// and a cursor clamped to the line count walks onto a heading, where `Enter`
/// has nothing to open. The panels absent from the match have no selectable
/// row at all.
pub fn row_count(dash: &Dashboard, id: PanelId) -> usize {
    match id {
        PanelId::Tasks => dash.tasks.total,
        PanelId::Projects => dash.projects.rows.len(),
        _ => 0,
    }
}

/// The task at row `idx` of `id`, or `None` where that row is not a task.
///
/// The other half of [`row_count`], and the reason the cursor counts rows: this
/// is what `⏎` opens. DUE walks its four buckets in the order `due_body` draws
/// them, so the index the reader moved is the index resolved here — the same
/// map, not a second one that agrees today.
///
/// PROJECTS answers `None` on every row. It has rows and a cursor, and they are
/// projects; a detail overlay for one is a different decision and is not this
/// one. [`project_at`] is `⏎`'s answer there instead (#204).
pub fn row_at(dash: &Dashboard, id: PanelId, idx: usize) -> Option<&Task> {
    match id {
        // Group headings are not rows: the cursor walks the tasks, and the
        // headings between them are drawn, not landed on.
        PanelId::Tasks => dash.tasks.groups.iter().flat_map(|g| &g.rows).nth(idx),
        _ => None,
    }
}

/// The project name at row `idx` of PROJECTS, for the `⏎` [`row_at`] refuses
/// there (#204).
///
/// `Option<Option<&str>>`, and both layers mean something different: the OUTER
/// `None` is "no such row" (past the end, or the wrong panel), the same
/// question `row_at` answers; the INNER `None` is the "(none)" bucket —
/// tasks with no project at all — which is a real row with a cursor on it and
/// nothing `project:VALUE` can express, because that predicate never matches a
/// task with no project (`filter::Pred::Project`). `⏎` there has nothing to
/// open either, for a different reason than an out-of-range row does.
pub fn project_at(dash: &Dashboard, id: PanelId, idx: usize) -> Option<Option<&str>> {
    match id {
        PanelId::Projects => dash.projects.rows.get(idx).map(ProjectRow::name),
        _ => None,
    }
}
