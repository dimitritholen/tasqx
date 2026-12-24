//! The TASKS list: how it is sorted and grouped.

use jiff::Timestamp;
use tasqx_core::datetime::local_day::clock_instant;

use super::task::Task;

/// The one task list, grouped by project.
///
/// D80's ruling, and the reason it is one: NOW, NEXT UP, DUE, BLOCKED and
/// RECENT were five panels over the same rows, so the same task could be drawn
/// three times on one screen while the panel that answers "what now" truncated
/// at fifteen of twenty-four. They fold in as a marker, a column and a sort.
#[derive(Clone, Debug, Default)]
pub struct Tasks {
    pub groups: Vec<TaskGroup>,
    /// Every row across every group, so a panel can size itself without
    /// walking them.
    pub total: usize,
    pub sort: Sort,
    /// The ID and right-edge widths every row shares (D312), measured once
    /// per read over all of them, so the titles do not move as the viewport
    /// scrolls past a wider ID or a longer deadline.
    pub cols: crate::tui::task_row::Columns,
}

/// One project's tasks, and the two counts its heading carries.
#[derive(Clone, Debug)]
pub struct TaskGroup {
    project: Option<String>,
    pub overdue: usize,
    pub rows: Vec<Task>,
}

impl TaskGroup {
    /// Sanitised project name, `None` for the project-less bucket.
    pub fn project(&self) -> Option<&str> {
        self.project.as_deref()
    }
}

/// What the list is ordered by. `RECENT` was a panel; it is this.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Sort {
    /// Hottest first — the question the screen exists to answer.
    #[default]
    Urgency,
    /// Soonest deadline first, undated last.
    Due,
    /// Most recently touched first. What RECENT drew, without a panel.
    Touched,
}

impl Sort {
    pub fn label(self) -> &'static str {
        match self {
            Sort::Urgency => "urgency",
            Sort::Due => "due",
            Sort::Touched => "touched",
        }
    }

    /// The next one `s` cycles to.
    pub fn next(self) -> Sort {
        match self {
            Sort::Urgency => Sort::Due,
            Sort::Due => Sort::Touched,
            Sort::Touched => Sort::Urgency,
        }
    }
}

/// Group `rows` by project and order both the groups and the rows in them.
///
/// Groups are ordered by their hottest task, not alphabetically: the list is
/// read from the top, and a project whose most urgent row is a 0.1 does not
/// belong above one holding an 18.5 because its name starts earlier.
///
/// Under `Sort::Touched` the grouping is DROPPED — "what did I touch last" is a
/// question about the store, not about a project, and grouping it would sort
/// the answer away from the top of the screen.
pub fn group_tasks(rows: Vec<Task>, now: Timestamp, sort: Sort) -> Tasks {
    // Which rows belong in the list is a property of the ORDER it is in.
    //
    // Under urgency and due it is open work: a finished task has no urgency to
    // rank and no deadline left to meet. Under `touched` it is everything —
    // that ordering is what RECENT was a panel for, and RECENT's whole point
    // was that "a task finished four minutes ago is exactly what this answers".
    // Dropping closed rows there would fold the panel in and lose the question
    // it existed to answer.
    // D238: a proposal is not ranked and has no agreed deadline, so the urgency
    // and due orders leave it out; `touched` still shows it.
    let mut rows: Vec<Task> = match sort {
        Sort::Touched => rows,
        _ => rows
            .into_iter()
            .filter(|t| t.status.is_open() && !t.is_triage())
            .collect(),
    };
    let total = rows.len();
    let overdue_of = |t: &Task| t.is_overdue(now);

    let order = |a: &Task, b: &Task| match sort {
        Sort::Urgency => b
            .urgency
            .partial_cmp(&a.urgency)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.short_id.cmp(&b.short_id)),
        // Undated last rather than first: `None` sorts before `Some` by
        // default, which would open the list with every task that has no
        // deadline at all under a heading about deadlines.
        Sort::Due => a
            .due
            .is_none()
            .cmp(&b.due.is_none())
            .then_with(|| a.due.map(clock_instant).cmp(&b.due.map(clock_instant)))
            .then(a.short_id.cmp(&b.short_id)),
        Sort::Touched => b
            .modified
            .cmp(&a.modified)
            .then(a.short_id.cmp(&b.short_id)),
    };
    rows.sort_by(order);
    let cols = crate::tui::task_row::Columns::of(rows.iter().map(|t| &t.row));

    if sort == Sort::Touched {
        let overdue = rows.iter().filter(|t| overdue_of(t)).count();
        return Tasks {
            groups: vec![TaskGroup {
                project: None,
                overdue,
                rows,
            }],
            total,
            sort,
            cols,
        };
    }

    let mut groups: Vec<TaskGroup> = Vec::new();
    for t in rows {
        let key = t.project().map(str::to_string);
        match groups.iter_mut().find(|g| g.project == key) {
            Some(g) => g.rows.push(t),
            None => groups.push(TaskGroup {
                project: key,
                overdue: 0,
                rows: vec![t],
            }),
        }
    }
    for g in &mut groups {
        g.overdue = g.rows.iter().filter(|t| overdue_of(t)).count();
    }
    // The first row of each group is its hottest (or soonest), so the groups
    // are already comparable by it.
    groups.sort_by(|a, b| match (a.rows.first(), b.rows.first()) {
        (Some(x), Some(y)) => order(x, y),
        _ => std::cmp::Ordering::Equal,
    });

    Tasks {
        groups,
        total,
        sort,
        cols,
    }
}
