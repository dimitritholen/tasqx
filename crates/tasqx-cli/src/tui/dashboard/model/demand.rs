//! How many rows a panel has something to say in.

use super::groups::Sort;
use super::layout::{ACTIVITY_ROWS, METRIC_ROWS_TALL};
use super::panel_id::PanelId;
use super::sections::Dashboard;

/// The lines a selected task row may add to its one: the context line and
/// two more of title (D312).
pub(crate) const SELECTED_ROOM: usize = 3;

/// The rows a chart with nothing to draw asks for: its sentence, which wraps
/// once in a narrow column.
const EMPTY_ROWS: u16 = 2;

/// How many tasks PROJECTS lists under its table for the project the cursor
/// is on, at most.
pub const URGENT_ROWS: usize = 5;

/// How many body rows `id` could actually fill, given this data.
///
/// The ceiling [`layout`](fn@super::layout) grows a band to. It counts the lines the matching
/// builder in `panels` would produce at its richest — headers included, because
/// a heading row a ceiling forgot stops the panel one row short of its last
/// task. An over-estimate where it cannot be exact: a row too many is a blank
/// line, a row too few hides a task behind a `…1 more` the space was there for.
///
/// `focused` matters only to PROJECTS: focused, it also lists the most urgent
/// tasks of the project under its cursor, and asks for the rows that takes.
pub fn demand(dash: &Dashboard, id: PanelId, focused: bool) -> u16 {
    let n = |len: usize| -> u16 { u16::try_from(len).unwrap_or(u16::MAX).max(1) };
    match id {
        // Every task, plus a heading per group.
        PanelId::Tasks => {
            let headings = if dash.tasks.sort == Sort::Touched {
                0
            } else {
                dash.tasks.groups.len()
            };
            // Plus the selected row's room (D312): its context line and up
            // to two more lines of title. Without them a list that fits
            // exactly pushes its last rows behind `…N more` the moment the
            // cursor lands on a long title.
            let room = if dash.tasks.total > 0 {
                SELECTED_ROOM
            } else {
                0
            };
            n(dash.tasks.total + headings + room)
        }
        // A line reads better the taller it is: ten rows of plot is where a
        // swing stops being a texture and becomes a slope. Then the time axis
        // and the figures. Up to three days are hardly a line, and three
        // rows of plot hold them; no task at all is a sentence.
        PanelId::Burndown => match dash.burndown.known_from {
            None => EMPTY_ROWS,
            Some(from) if from + 3 >= dash.burndown.series.len() => 5,
            Some(_) => METRIC_ROWS_TALL,
        },
        // Under three weeks, a row of days is all there is to show, and a key.
        PanelId::Activity => match dash.activity.weeks(dash.today) {
            _ if dash.activity.done.iter().all(|n| *n == 0) => EMPTY_ROWS,
            0..=2 => 3,
            _ => ACTIVITY_ROWS,
        },
        // Only the projects with work in them, plus the line that accounts for
        // the rest — and, focused, a blank, a heading and the urgent tasks.
        PanelId::Projects => {
            let live = dash.projects.rows.iter().filter(|r| r.open > 0).count();
            let table = n(live) + u16::from(live < dash.projects.rows.len());
            if focused {
                // From the open counts the rows carry, not `urgent_in` per
                // project: this runs on every frame, over every project.
                let most = dash
                    .projects
                    .rows
                    .iter()
                    .map(|r| r.open.min(URGENT_ROWS))
                    .max()
                    .unwrap_or(0);
                table + if most > 0 { n(most) + 2 } else { 0 }
            } else {
                table
            }
        }
        PanelId::Tokens => n(dash.tokens.rows.len() + 1),
        // The tiles, a blank row, and the three lines of facts; the tiles
        // alone while there is no task to state a fact about.
        PanelId::Pulse if dash.activity.since.is_none() => 3,
        PanelId::Pulse => 7,
        // The totals, then a bar per project that has any.
        PanelId::Effort => n(dash.effort.by_project.len() + 1),
        PanelId::Slot => 1,
    }
}
