//! The dashboard's data layer and its geometry — both pure, neither aware that
//! a terminal exists (D58).
//!
//! Two halves, and the split is the point. [`build`] turns the four JSON
//! results into typed submodels; [`layout`] turns two integers into a set of
//! absolute rectangles. Neither takes a `Frame`, neither reads the clock, and
//! neither knows a colour. Everything that draws lives in the sibling module and
//! decides nothing — the same shape `pick` and `settings` have, for the reason
//! `tui.rs` states: it is what makes a screen testable in a repo that fails the
//! build on a warning.
//!
//! **`layout` deliberately does not use `ratatui::layout::Layout`.** That is not
//! purity for its own sake. `Constraint::Length` is a *soft* cassowary
//! constraint: asked for eight panels in a twenty-row column, ratatui keeps all
//! eight and silently shrinks them, and at fourteen rows every panel becomes a
//! two-row box with nothing inside it. `Constraint::Min(n)` does not vanish
//! below its floor either — it wins and starves its neighbour. D58 requires the
//! opposite rule, *a panel that does not fit is omitted, never drawn clipped*,
//! and that is only reachable by doing the arithmetic here, in integers a test
//! can read.

use std::collections::{HashMap, HashSet};

use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::Timestamp;
use ratatui::layout::{Constraint, Layout, Rect};
use serde_json::Value;

use crate::chart;
use crate::render;
use crate::tokens::BUCKETS;

// ============================================================================
// Row-level types
// ============================================================================

/// A task's lifecycle status.
///
/// `Other` is not defensive padding: `engine.rs` passes an unrecognised stored
/// status through verbatim beside a `status_unrecognized` flag rather than
/// refusing to list the row, so a closed enum here would panic or silently drop
/// a task the store is showing everyone else.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    Backlog,
    Pending,
    Active,
    Done,
    Cancelled,
    Other(String),
}

impl Status {
    fn parse(s: &str) -> Self {
        match s {
            "backlog" => Status::Backlog,
            "pending" => Status::Pending,
            "active" => Status::Active,
            "done" => Status::Done,
            "cancelled" => Status::Cancelled,
            other => Status::Other(other.to_string()),
        }
    }

    pub fn as_str(&self) -> &str {
        match self {
            Status::Backlog => "backlog",
            Status::Pending => "pending",
            Status::Active => "active",
            Status::Done => "done",
            Status::Cancelled => "cancelled",
            Status::Other(s) => s,
        }
    }

    /// Whether this status counts as still-open work.
    ///
    /// Delegates to `render::status_is_open` rather than re-deriving the rule:
    /// one answer, and an unknown status counts as open there too.
    pub fn is_open(&self) -> bool {
        render::status_is_open(self.as_str())
    }
}

/// Priority, as the store spells it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Prio {
    H,
    M,
    L,
}

impl Prio {
    fn parse(s: &str) -> Option<Self> {
        match s {
            "H" => Some(Prio::H),
            "M" => Some(Prio::M),
            "L" => Some(Prio::L),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Prio::H => "H",
            Prio::M => "M",
            Prio::L => "L",
        }
    }
}

/// One task, projected from the shared snapshot.
///
/// There is exactly one row type; every list panel holds `Vec<Task>` and differs
/// only in how it selects and orders. The display strings are private with no
/// public constructor, which is `pick::Row`'s rule and its reason: a public
/// struct literal would let a caller build a row whose title still carries the
/// control bytes an imported or agent-authored task can contain. Eight panels
/// multiply that hole by eight.
#[derive(Clone, Debug)]
pub struct Task {
    pub short_id: i64,
    /// The UUID — the only key that joins to `event.entity_id`.
    pub id: String,
    title: String,
    project: Option<String>,
    pub priority: Option<Prio>,
    pub urgency: f64,
    pub status: Status,
    pub blocked: bool,
    pub due: Option<Timestamp>,
    pub completed: Option<Timestamp>,
    pub modified: Timestamp,
    /// When the task was created — where the burndown gets existence from, so a
    /// window that clipped the `add` event off costs nothing.
    pub created: Timestamp,
    /// `Some` exactly when the timer is running.
    pub active_since: Option<Timestamp>,
    pub estimate_secs: Option<i64>,
    pub tracked_secs: i64,
    /// What the TASKS row draws (D312): the due words, the state the right
    /// edge carries and the running clock, read at the snapshot's `now` so a
    /// renderer never reads the clock itself and disagrees with the row above
    /// it across a redraw. The clock is THIS run's, from `active_since`; the
    /// tracked total above is a different number (D166).
    ///
    /// Its tags are sanitised there like every other display string, and
    /// spelled `+tag` at draw time — the one spelling `list`'s filter grammar
    /// accepts (#228.16), so a tag read off this screen can be pasted into a
    /// query.
    pub row: crate::tui::task_row::Facts,
}

impl Task {
    /// Sanitised title. The only way to read it.
    pub fn title(&self) -> &str {
        &self.title
    }

    /// Sanitised project name, `None` for the project-less bucket.
    pub fn project(&self) -> Option<&str> {
        self.project.as_deref()
    }

    /// Open and past its deadline at `now`, by core's one definition of overdue
    /// (D131, `tasqx_core::filter::overdue_at`).
    /// A proposal waiting in triage (D238).
    pub fn is_triage(&self) -> bool {
        self.status.as_str() == tasqx_core::types::Status::Triage.as_str()
    }

    /// A proposal in triage is never overdue: nobody has agreed to its date
    /// yet (D238).
    pub fn is_overdue(&self, now: Timestamp) -> bool {
        self.status.is_open()
            && !self.is_triage()
            && self
                .due
                .is_some_and(|d| tasqx_core::filter::overdue_at(d, now))
    }

    fn from_json(v: &Value, now: Timestamp) -> Option<Self> {
        let id = v.get("id")?.as_str()?.to_string();
        let modified = v.get("modified").and_then(Value::as_str)?.parse().ok()?;
        Some(Task {
            short_id: v.get("short_id").and_then(Value::as_i64).unwrap_or(0),
            id,
            // Every display string goes through the shared sanitiser at
            // construction (D19), not at draw time — a ratatui cell is written
            // to the terminal verbatim.
            title: render::san(v.get("title").and_then(Value::as_str).unwrap_or("")),
            project: v.get("project").and_then(Value::as_str).map(render::san),
            priority: v
                .get("priority")
                .and_then(Value::as_str)
                .and_then(Prio::parse),
            urgency: v.get("urgency").and_then(Value::as_f64).unwrap_or(0.0),
            status: Status::parse(v.get("status").and_then(Value::as_str).unwrap_or("")),
            row: crate::tui::task_row::Facts::from_json(v, now),
            blocked: v.get("blocked").and_then(Value::as_bool).unwrap_or(false),
            due: v
                .get("due")
                .and_then(Value::as_str)
                .and_then(|s| s.parse().ok()),
            completed: v
                .get("completed")
                .and_then(Value::as_str)
                .and_then(|s| s.parse().ok()),
            modified,
            created: v
                .get("created")
                .and_then(Value::as_str)
                .and_then(|s| s.parse().ok())
                .unwrap_or(modified),
            active_since: v
                .get("active_since")
                .and_then(Value::as_str)
                .and_then(|s| s.parse().ok()),
            // The one checked duration reader (D17/D14). A hand-rolled parse
            // here would be the fourth copy, and the third one was a bug.
            estimate_secs: v
                .get("estimate")
                .and_then(Value::as_str)
                .and_then(tasqx_core::datetime::duration_secs),
            tracked_secs: v
                .get("tracked")
                .and_then(Value::as_str)
                .and_then(tasqx_core::datetime::duration_secs)
                .unwrap_or(0),
        })
    }
}

// ============================================================================
// Panel submodels
// ============================================================================

/// The header line: the numbers that say whether anything needs attention now.
#[derive(Clone, Debug, Default)]
pub struct StatusBar {
    project: Option<String>,
    pub open: usize,
    pub active: usize,
    pub overdue: usize,
    pub blocked: usize,
    /// Proposals waiting in triage (D238): `tasqx triage` lists them.
    pub triage: usize,
    pub done_week: usize,
}

impl StatusBar {
    /// The default project's name, sanitised.
    pub fn project(&self) -> Option<&str> {
        self.project.as_deref()
    }
}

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
            .then(a.due.cmp(&b.due))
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

/// How the work is MOVING, as opposed to what is on the list (D80).
///
/// Every figure is derived from the snapshot the other panels already read —
/// no call was added for it, which is what the spec checked before naming it.
#[derive(Clone, Debug, Default)]
pub struct Pulse {
    /// Completions in the last 7, 14 and 30 days: UTC days, today among them,
    /// the same days `done_days` and the heatmap count, so a tile's bars add
    /// up to its number (D318). The header says the first one too; the
    /// JSON's `done_week` stays 168 hours.
    pub done: [usize; 3],
    /// Days from `created` to `completed`, median, over everything finished —
    /// and over the last 14 days, so a change of pace is visible as one.
    pub cycle_days: Option<f64>,
    pub cycle_days_recent: Option<f64>,
    /// Whether anything was finished before those 14 days: without it the two
    /// medians are over the same tasks, and there is no pace to compare.
    pub cycle_earlier: bool,
    /// The oldest open task, in days since it was created, and its id.
    pub oldest: Option<(i64, i64)>,
    /// Open tasks nobody has touched in a fortnight.
    pub untouched: usize,
    /// Opened minus closed over the burndown's own window: is the pile growing.
    pub churn: i64,
    /// Completions in the seven days before the last seven, what `done[0]` is
    /// compared with. `None` when the store is younger than that fortnight:
    /// a comparison with days that were never recorded is a made-up one.
    pub done_before: Option<usize>,
    /// Completions on each of the 7 days `done[0]` counts, oldest first,
    /// `None` for a day before the store's first task.
    pub done_days: Vec<Option<u32>>,
    /// Tasks open at the end of each day of the burndown's window.
    pub open_days: Vec<Option<u32>>,
    /// The 14 days `cycle_days_recent` is over, two at a time: the median of
    /// what was finished in them, `None` when nothing was.
    pub cycle_by_pair: Vec<Option<f64>>,
}

/// Tasks done per day, for the heatmap (D318).
#[derive(Clone, Debug, Default)]
pub struct Activity {
    /// Completions by age: index 0 is today, 1 yesterday, [`ACTIVITY_DAYS`]
    /// of them.
    pub done: Vec<u32>,
    /// The day of the store's first task. A day before it was never recorded,
    /// which is not the same as a day nothing was done. `None`: no tasks.
    pub since: Option<Date>,
}

impl Activity {
    /// How many days ago `d` was.
    pub fn age(today: Date, d: Date) -> i64 {
        today
            .since((jiff::Unit::Day, d))
            .map_or(0, |s| i64::from(s.get_days()))
    }

    /// The calendar weeks, Monday to Sunday, from the store's first day to
    /// `today`: 1 while it is in this one, 0 with no task at all.
    pub fn weeks(&self, today: Date) -> usize {
        let Some(since) = self.since else { return 0 };
        let weekday = i64::from(today.weekday().to_monday_zero_offset());
        (Self::age(today, since) + 6 - weekday).max(0) as usize / 7 + 1
    }
}

/// How far back [`Activity`] goes: 53 weeks, the most the heatmap draws.
pub const ACTIVITY_DAYS: usize = 53 * 7;

/// What the open work is going to COST, and what it has cost.
#[derive(Clone, Debug, Default)]
pub struct Effort {
    /// Estimate summed over OPEN rows — hours left, not hours ever.
    pub est_open_secs: i64,
    /// Tracked, over the same scope `report.summary` reports it for.
    pub tracked_secs: i64,
    /// Per project, biggest estimate first and then most tracked: (name,
    /// estimate, tracked).
    pub by_project: Vec<(Option<String>, i64, i64)>,
}

/// Deadlines, bucketed by calendar date.
#[derive(Clone, Debug)]
pub struct ProjectRow {
    name: Option<String>,
    pub archived: bool,
    pub is_default: bool,
    pub open: usize,
    pub overdue: usize,
    pub est_secs: i64,
    pub tracked_secs: i64,
}

impl ProjectRow {
    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }
}

#[derive(Clone, Debug, Default)]
pub struct Projects {
    pub rows: Vec<ProjectRow>,
}

/// The remaining-open series, straight from `chart::burndown`.
#[derive(Clone, Debug, Default)]
pub struct Burndown {
    pub series: Vec<chart::RemainingPoint>,
    /// The scope on each day of `series`: open, plus done since its first day.
    pub scope: Vec<u32>,
    /// The first day of `series` the store has anything to say about; the days
    /// before it are missing, not zero. `None`: the store holds no task.
    pub known_from: Option<usize>,
    pub days: usize,
    /// The event page came back full, so the window may be incomplete.
    pub truncated: bool,
}

/// One project's four token buckets, in the fixed D48 order.
#[derive(Clone, Debug)]
pub struct TokenRow {
    name: Option<String>,
    pub buckets: [i64; 4],
    // #217: D50's trust hierarchy, carried from `report.summary`'s
    // `tokens_confidence` — the group's WORST measurement, since the four
    // buckets above are already a blend across every measurement that fed
    // them and cannot answer "how sure are we" on their own.
    confidence: Option<String>,
}

impl TokenRow {
    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    /// The blended total across all four buckets — display and sort order
    /// only; D50 removed the API's own `tokens_total` because the buckets do
    /// not mean the same thing, and this is not a second one.
    ///
    /// Saturating, not `sum()` (#209): a single `token.add` with no ceiling on
    /// its input can plant a bucket near `i64::MAX`, and plain addition then
    /// wraps NEGATIVE — sorting the biggest spender to the bottom of the one
    /// panel built to surface it, silently, in release; in debug the same
    /// unchecked `sum()` panics the whole screen instead. Saturating pins the
    /// unrepresentable total at `i64::MAX`, which is still the biggest number
    /// on the panel rather than the smallest.
    pub fn total(&self) -> i64 {
        self.buckets
            .iter()
            .fold(0i64, |acc, &n| acc.saturating_add(n))
    }

    /// The group's worst confidence, or `None` when `report.summary` sent
    /// none — no token metric was requested, or nothing was measured.
    pub fn confidence(&self) -> Option<&str> {
        self.confidence.as_deref()
    }
}

/// Token spend per project.
///
/// The four buckets are never blended into one number and never priced (D48):
/// they have different economic meanings and tasqx has no price list.
#[derive(Clone, Debug, Default)]
pub struct Tokens {
    pub rows: Vec<TokenRow>,
    /// Column-wise totals, in `BUCKETS` order. Summed here because the API has
    /// no grand total — D50 removed `tokens_total` on purpose.
    pub totals: [i64; 4],
}

/// Everything the screen draws.
#[derive(Clone, Debug, Default)]
pub struct Dashboard {
    /// The date every relative cell is measured against.
    ///
    /// Carried on the model rather than read at draw time, for the reason the
    /// mappers take it as a parameter: a renderer that called `today()` itself
    /// would be untestable at a fixed instant, and would disagree with the
    /// buckets it is drawing whenever a redraw straddles midnight.
    pub today: Date,
    /// The instant `today` was taken from, and what "overdue" is measured
    /// against (D131): a deadline with a time is late once this passes it.
    pub now: Timestamp,
    pub status: StatusBar,
    pub projects: Projects,
    pub burndown: Burndown,
    pub tokens: Tokens,
    /// The one task list D80 folds NOW, NEXT UP, DUE, BLOCKED and RECENT into.
    pub tasks: Tasks,
    pub pulse: Pulse,
    pub effort: Effort,
    pub activity: Activity,
}

// ============================================================================
// The mappers
// ============================================================================

fn rows_of<'a>(v: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    v.get(key)
        .and_then(Value::as_array)
        .map(|a| a.iter())
        .unwrap_or_else(|| [].iter())
}

/// The four results one refresh reads, plus the two bounds that shaped them.
///
/// Grouped because they are one snapshot and are only meaningful together:
/// `events` was fetched with `event_limit` and a `from` derived from `days`, so
/// mixing results from two refreshes would give a burndown whose window
/// disagreed with its own truncation flag.
pub struct Sources<'a> {
    /// `task.list {}` — unfiltered, and that matters: the burndown reconstructs
    /// backwards from current state and needs every task's status, done and
    /// cancelled included.
    pub tasks: &'a Value,
    /// `report.summary {group_by:"project", metrics:[…]}` — feeds PROJECTS and
    /// TOKENS both, in one call, because it is the heaviest read in the set.
    pub summary: &'a Value,
    /// `project.list {include_archived:true}` — an archived project can still
    /// hold tasks and still get a summary group, so hiding it here would leave
    /// that group unjoinable.
    pub projects: &'a Value,
    /// `event.list {from, limit}` — the burndown's window.
    pub events: &'a Value,
    /// The `limit` that was sent, so a full page can be recognised as possibly
    /// clipped rather than reported as complete.
    pub event_limit: usize,
    /// The burndown window, in days.
    pub days: usize,
}

/// Build every panel from one snapshot.
///
/// `now` and `today` are PARAMETERS. Every due bucket, the elapsed clock and the
/// week's completions are functions of the clock, and a mapper that read it
/// itself could not be tested at a fixed instant — the rule `datetime.rs` states
/// and `remind.rs` follows.
pub fn build(src: Sources<'_>, now: Timestamp, today: Date) -> Dashboard {
    build_sorted(src, now, today, Sort::default())
}

/// [`build`] with the list order the reader last chose, which `r` and the
/// auto-refresh have to carry across a rebuild — a refresh that silently reset
/// the sort would be the screen undoing a keypress.
pub fn build_sorted(src: Sources<'_>, now: Timestamp, today: Date, sort: Sort) -> Dashboard {
    let Sources {
        tasks,
        summary,
        projects,
        events,
        event_limit,
        days: burndown_days,
    } = src;
    let all: Vec<Task> = rows_of(tasks, "tasks")
        .filter_map(|v| Task::from_json(v, now))
        .collect();

    // ---- the one list -----------------------------------------------------
    //
    // NOW, NEXT UP, DUE, BLOCKED and RECENT each built their own Vec over these
    // same rows, and each cloned. One grouped list replaces all five (D80);
    // what they selected on is on the row — `active_since`, `blocked`, `due`,
    // `modified` — so the marker, the column and the sort read it directly.
    let rows: Vec<Task> = all.clone();
    let overdue_now = rows.iter().filter(|t| t.is_overdue(now)).count();
    // D238: a proposal counts under triage, never under blocked.
    let blocked_now = rows
        .iter()
        .filter(|t| t.status.is_open() && !t.is_triage() && t.blocked)
        .count();

    // ---- PULSE: how the work is moving -----------------------------------
    //
    // Medians, not means: one task that sat open for a year drags a mean into
    // uselessness, and a cycle time is read to answer "how long does this
    // usually take".
    let day = 24 * 3600;
    let since = |days: i64| now.as_second() - days * day;
    fn median(mut v: Vec<f64>) -> Option<f64> {
        if v.is_empty() {
            return None;
        }
        v.sort_by(f64::total_cmp);
        let mid = v.len() / 2;
        Some(if v.len().is_multiple_of(2) {
            (v[mid - 1] + v[mid]) / 2.0
        } else {
            v[mid]
        })
    }
    let oldest = all
        .iter()
        .filter(|t| t.status.is_open())
        .min_by_key(|t| t.created)
        .map(|t| (t.short_id, (now.as_second() - t.created.as_second()) / day));
    // The first day the store knows anything about: a day before it draws as
    // missing on every chart, never as a zero nobody recorded.
    let utc = |t: Timestamp| t.to_zoned(TimeZone::UTC).date();
    let age = |d: Date| Activity::age(today, d);
    let since_day = all
        .iter()
        .map(|t| t.completed.map_or(t.created, |c| c.min(t.created)))
        .min()
        .map(utc);
    // Every completion's age in days and cycle time, read once for the tiles
    // and the heatmap, so no two of them disagree about which day it was.
    let mut done = vec![0u32; ACTIVITY_DAYS];
    let mut cycles: Vec<(usize, f64)> = Vec::new();
    for t in &all {
        let Some(c) = t.completed else { continue };
        let Ok(at) = usize::try_from(age(utc(c))) else {
            continue;
        };
        if let Some(n) = done.get_mut(at) {
            *n += 1;
        }
        let took = (c.as_second() - t.created.as_second()) as f64 / day as f64;
        cycles.push((at, took));
    }
    let cycle_of = |ages: std::ops::Range<usize>| -> Option<f64> {
        let of = cycles.iter().filter(|(at, _)| ages.contains(at));
        median(of.map(|(_, took)| *took).collect())
    };
    let done_in = |ages: std::ops::Range<usize>| done[ages].iter().sum::<u32>() as usize;
    let known = |ago: usize| since_day.is_some_and(|s| age(s) >= ago as i64);
    let done_days = (0..7)
        .rev()
        .map(|ago| known(ago).then(|| done[ago]))
        .collect();
    let cycle_by_pair = (0..7)
        .rev()
        .map(|pair| cycle_of(2 * pair..2 * pair + 2))
        .collect();
    let done_before = known(13).then(|| done_in(7..14));
    let done_counts = [7, 14, 30].map(|days| done_in(0..days));
    let (cycle_days, cycle_days_recent) = (cycle_of(0..usize::MAX), cycle_of(0..14));
    let cycle_earlier = cycles.iter().any(|(at, _)| *at >= 14);
    let activity = Activity {
        done,
        since: since_day,
    };
    let mut pulse = Pulse {
        done_before,
        done_days,
        open_days: Vec::new(),
        cycle_by_pair,
        done: done_counts,
        cycle_days,
        cycle_days_recent,
        cycle_earlier,
        oldest,
        untouched: all
            .iter()
            .filter(|t| t.status.is_open() && t.modified.as_second() < since(14))
            .count(),
        churn: {
            let from = since(burndown_days as i64);
            let opened = all.iter().filter(|t| t.created.as_second() >= from).count() as i64;
            let closed = all
                .iter()
                .filter(|t| t.completed.is_some_and(|c| c.as_second() >= from))
                .count() as i64;
            opened - closed
        },
    };

    // ---- PROJECTS + TOKENS: one summary, joined to the snapshot ----------
    let (projects_panel, tokens_panel) = build_projects_and_tokens(&all, summary, projects, now);

    // ---- BURNDOWN ---------------------------------------------------------
    // Status and creation date come from the SAME snapshot the status bar
    // counts, which is what stops the two from disagreeing about a task.
    let members: Vec<chart::Member> = all
        .iter()
        .map(|t| chart::Member {
            id: t.id.clone(),
            created: t.created.to_zoned(TimeZone::UTC).date(),
            open_now: t.status.is_open(),
            status: t.status.as_str().to_string(),
        })
        .collect();
    let event_count = events.get("count").and_then(Value::as_u64).unwrap_or(0) as usize;
    let done_on: HashMap<&str, Date> = all
        .iter()
        .filter(|t| t.status == Status::Done)
        .filter_map(|t| Some((t.id.as_str(), utc(t.completed?))))
        .collect();
    let (series, scope) =
        chart::burndown_with_scope(events, &members, &done_on, burndown_days, today);
    let known_from = since_day.map(|s| {
        series
            .iter()
            .position(|p| p.date >= s)
            .unwrap_or(series.len())
    });
    pulse.open_days = series
        .iter()
        .enumerate()
        .map(|(i, p)| known_from.is_some_and(|k| i >= k).then_some(p.remaining))
        .collect();
    let burndown = Burndown {
        series,
        scope,
        known_from,
        days: burndown_days,
        truncated: event_limit > 0 && event_count >= event_limit,
    };

    // ---- the header, counted from the panels ------------------------------
    let week_ago = now.as_second() - 7 * 24 * 3600;
    let status = StatusBar {
        project: rows_of(projects, "projects")
            .find(|p| p.get("default").and_then(Value::as_bool).unwrap_or(false))
            .and_then(|p| p.get("name").and_then(Value::as_str))
            .map(render::san),
        open: all.iter().filter(|t| t.status.is_open()).count(),
        active: all.iter().filter(|t| t.active_since.is_some()).count(),
        // Counted from the SAME rows the list draws, so the header cannot
        // disagree with the body under it — the rule that used to be "taken
        // from the panels", now that there is one panel to take them from.
        overdue: overdue_now,
        blocked: blocked_now,
        triage: all.iter().filter(|t| t.is_triage()).count(),
        done_week: all
            .iter()
            .filter(|t| t.completed.is_some_and(|c| c.as_second() >= week_ago))
            .count(),
    };

    // ---- EFFORT: what the open work will cost ----------------------------
    //
    // The estimate is summed over OPEN rows here rather than taken from
    // `report.summary`, and the difference is the point: D24's scope includes
    // finished work, so the summary's `est_total` answers "how much was ever
    // estimated" where this panel asks "how much is left".
    let mut by_project: Vec<(Option<String>, i64, i64)> = Vec::new();
    for t in all.iter().filter(|t| t.status.is_open()) {
        let key = t.project().map(str::to_string);
        match by_project.iter_mut().find(|(p, _, _)| *p == key) {
            Some(row) => {
                row.1 += t.estimate_secs.unwrap_or(0);
                row.2 += t.tracked_secs;
            }
            None => by_project.push((key, t.estimate_secs.unwrap_or(0), t.tracked_secs)),
        }
    }
    by_project.retain(|(_, est, tracked)| *est > 0 || *tracked > 0);
    // By what the bar shows: the projects behind the total come first, the
    // ones nobody estimated after them.
    by_project.sort_by_key(|(_, est, tracked)| std::cmp::Reverse((*est, *tracked)));
    let effort = Effort {
        est_open_secs: by_project.iter().map(|(_, e, _)| e).sum(),
        tracked_secs: by_project.iter().map(|(_, _, t)| t).sum(),
        by_project,
    };

    Dashboard {
        today,
        now,
        status,
        pulse,
        effort,
        tasks: group_tasks(rows, now, sort),
        projects: projects_panel,
        burndown,
        tokens: tokens_panel,
        activity,
    }
}

/// The full-outer join between the snapshot, `report.summary` and `project.list`.
///
/// Three mismatches, each with a stated rule:
///
/// 1. A project with **no tasks** has no summary group — emit the row with zeros.
/// 2. An **archived** project that still holds tasks *does* get a summary group —
///    emit it, flagged, sorted after the live ones.
/// 3. Summary `count` **excludes cancelled work** (D24) while the snapshot does
///    not, so `open` and `overdue` are derived from the snapshot instead. That is
///    not a preference: a PROJECTS row that disagreed with NEXT UP about the same
///    project would make both untrustworthy. `est_total`/`tracked_total` stay on
///    the summary, because deriving those locally would fork the D24 rule itself.
fn build_projects_and_tokens(
    all: &[Task],
    summary: &Value,
    projects: &Value,
    now: Timestamp,
) -> (Projects, Tokens) {
    // `report.summary` spells the project-less bucket "(none)" — a name a user
    // can really create, so it only maps to `None` when no real project owns it.
    let real_names: HashSet<&str> = rows_of(projects, "projects")
        .filter_map(|p| p.get("name").and_then(Value::as_str))
        .collect();
    let key_of = |raw: &str| -> Option<String> {
        if raw == "(none)" && !real_names.contains("(none)") {
            None
        } else {
            Some(raw.to_string())
        }
    };

    struct Agg {
        est: i64,
        tracked: i64,
        buckets: [i64; 4],
        confidence: Option<String>,
    }
    let mut agg: HashMap<Option<String>, Agg> = HashMap::new();
    for g in rows_of(summary, "groups") {
        let Some(raw) = g.get("project").and_then(Value::as_str) else {
            continue;
        };
        let mut buckets = [0i64; 4];
        for (i, (metric, _, _)) in BUCKETS.iter().enumerate() {
            buckets[i] = g.get(*metric).and_then(Value::as_i64).unwrap_or(0);
        }
        agg.insert(
            key_of(raw),
            Agg {
                est: g
                    .get("est_total")
                    .and_then(Value::as_str)
                    .and_then(tasqx_core::datetime::duration_secs)
                    .unwrap_or(0),
                tracked: g
                    .get("tracked_total")
                    .and_then(Value::as_str)
                    .and_then(tasqx_core::datetime::duration_secs)
                    .unwrap_or(0),
                buckets,
                confidence: g
                    .get("tokens_confidence")
                    .and_then(Value::as_str)
                    .map(str::to_string),
            },
        );
    }

    // Every key any of the three sources knows about.
    let mut keys: Vec<Option<String>> = Vec::new();
    let mut seen: HashSet<Option<String>> = HashSet::new();
    let mut remember = |k: Option<String>, keys: &mut Vec<Option<String>>| {
        if seen.insert(k.clone()) {
            keys.push(k);
        }
    };
    for p in rows_of(projects, "projects") {
        if let Some(n) = p.get("name").and_then(Value::as_str) {
            remember(Some(n.to_string()), &mut keys);
        }
    }
    for t in all {
        remember(t.project().map(str::to_string), &mut keys);
    }
    for k in agg.keys() {
        remember(k.clone(), &mut keys);
    }

    let meta: HashMap<&str, (bool, bool)> = rows_of(projects, "projects")
        .filter_map(|p| {
            Some((
                p.get("name").and_then(Value::as_str)?,
                (
                    p.get("archived").and_then(Value::as_bool).unwrap_or(false),
                    p.get("default").and_then(Value::as_bool).unwrap_or(false),
                ),
            ))
        })
        .collect();

    let mut rows: Vec<ProjectRow> = keys
        .iter()
        .map(|k| {
            let (archived, is_default) = k
                .as_deref()
                .and_then(|n| meta.get(n).copied())
                .unwrap_or((false, false));
            let mine = || all.iter().filter(|t| t.project().map(str::to_string) == *k);
            let a = agg.get(k);
            ProjectRow {
                name: k.as_ref().map(|n| render::san(n)),
                archived,
                is_default,
                open: mine().filter(|t| t.status.is_open()).count(),
                overdue: mine().filter(|t| t.is_overdue(now)).count(),
                est_secs: a.map(|a| a.est).unwrap_or(0),
                tracked_secs: a.map(|a| a.tracked).unwrap_or(0),
            }
        })
        .collect();
    // Live projects first, then by open count, then by name — a stable order, so
    // a refresh does not reshuffle rows under the reader's eye.
    rows.sort_by(|a, b| {
        a.archived
            .cmp(&b.archived)
            .then(b.open.cmp(&a.open))
            .then(a.name.cmp(&b.name))
    });

    let mut token_rows: Vec<TokenRow> = keys
        .iter()
        .filter_map(|k| {
            let a = agg.get(k)?;
            (a.buckets.iter().any(|&n| n > 0)).then(|| TokenRow {
                name: k.as_ref().map(|n| render::san(n)),
                buckets: a.buckets,
                confidence: a.confidence.clone(),
            })
        })
        .collect();
    token_rows.sort_by_key(|r| std::cmp::Reverse(r.total()));
    let mut totals = [0i64; 4];
    for r in &token_rows {
        for (i, n) in r.buckets.iter().enumerate() {
            totals[i] = totals[i].saturating_add(*n);
        }
    }

    (
        Projects { rows },
        Tokens {
            rows: token_rows,
            totals,
        },
    )
}

// ============================================================================
// Geometry
// ============================================================================

/// The panels, in the order they are numbered on screen.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum PanelId {
    /// The one task list (D80). NOW, NEXT UP, DUE, BLOCKED and RECENT were
    /// five panels over the same rows — a task could be drawn three times on
    /// one screen while the panel answering "what now" truncated at fifteen of
    /// twenty-four — and they fold in here as a marker, a column and a sort.
    Tasks,
    Projects,
    Burndown,
    /// How the work is moving: throughput, cycle time, what is aging.
    Pulse,
    /// What the open work will cost, and what it has cost.
    Effort,
    Tokens,
    /// Tasks done per day over the last weeks, as a heatmap (D318).
    Activity,
    /// The one rectangle of the narrow rung, drawn as whichever panel is
    /// focused (D313): the panels take turns in the space the list has.
    Slot,
}

/// The panels `dashboard.panels` may name, in the built-in order.
///
/// Hand-written because a `&'static [&'static str]` cannot be derived from the
/// enum at const time — so a test binds the two instead
/// (`the_panel_vocabulary_round_trips`), the shape `docs.rs` already uses
/// against clap. `Slot` is absent on purpose: it is a layout artefact, not a
/// panel anyone can ask for.
pub const PANEL_NAMES: &[&str] = &[
    "tasks", "projects", "burndown", "pulse", "effort", "tokens", "activity",
];

/// The panel names D80 retired, and the panel each now means.
///
/// A config that says `dashboard.panels = "now,next,due"` was written against a
/// screen that existed; rejecting it as five unknown words would be the tool
/// telling a reader their setting is wrong when what happened is that it moved.
/// They all resolve to `tasks`, which is where their rows went.
pub const RETIRED_PANEL_NAMES: [&str; 5] = ["now", "next", "due", "blocked", "recent"];

/// Every word `dashboard.panels` accepts: the panels, plus the names D80
/// retired.
///
/// Separate from [`PANEL_NAMES`] because the two answer different questions.
/// `PANEL_NAMES` is what the setting OFFERS — what `config list` prints and
/// what a reader should type. This is what it TOLERATES, so a file written
/// against the eight-panel screen still validates instead of being refused
/// word by word for naming panels that used to exist.
pub const ACCEPTED_PANEL_NAMES: [&str; 12] = [
    "tasks", "projects", "burndown", "pulse", "effort", "tokens", "activity", "now", "next", "due",
    "blocked", "recent",
];

impl PanelId {
    /// The name this panel goes by in config and in the `--json` document.
    /// `Slot` has none — nothing configures it.
    pub fn slug(self) -> Option<&'static str> {
        Some(match self {
            PanelId::Tasks => "tasks",
            PanelId::Projects => "projects",
            PanelId::Pulse => "pulse",
            PanelId::Effort => "effort",
            PanelId::Burndown => "burndown",
            PanelId::Tokens => "tokens",
            PanelId::Activity => "activity",
            PanelId::Slot => return None,
        })
    }

    /// The panel a config value names, or `None` for a word that is not one.
    pub fn from_slug(s: &str) -> Option<PanelId> {
        if RETIRED_PANEL_NAMES.contains(&s) {
            return Some(PanelId::Tasks);
        }
        // Walked over `PANEL_NAMES` rather than a second list of the same
        // panels written out here — that pair is exactly the drift
        // `the_panel_vocabulary_round_trips` exists to catch, and the cheapest
        // way to pass it is not to have the pair.
        PANEL_NAMES
            .iter()
            .find(|name| **name == s)
            .and_then(|name| {
                [
                    PanelId::Tasks,
                    PanelId::Projects,
                    PanelId::Burndown,
                    PanelId::Pulse,
                    PanelId::Effort,
                    PanelId::Tokens,
                    PanelId::Activity,
                ]
                .into_iter()
                .find(|p| p.slug() == Some(*name))
            })
    }

    /// The digit that focuses (or, in the slot, places) this panel.
    pub fn digit(self) -> Option<u8> {
        Some(match self {
            PanelId::Tasks => 1,
            PanelId::Projects => 2,
            PanelId::Burndown => 3,
            PanelId::Pulse => 4,
            PanelId::Effort => 5,
            PanelId::Tokens => 6,
            PanelId::Activity => 7,
            PanelId::Slot => return None,
        })
    }

    pub fn title(self) -> &'static str {
        match self {
            PanelId::Tasks => "TASKS",
            PanelId::Projects => "PROJECTS",
            PanelId::Pulse => "PULSE",
            PanelId::Effort => "EFFORT",
            PanelId::Burndown => "BURNDOWN",
            PanelId::Tokens => "TOKENS",
            PanelId::Activity => "ACTIVITY",
            PanelId::Slot => "ANALYTICS",
        }
    }
}

/// Where one panel goes. Coordinates are absolute and OUTER: row `y` is the
/// panel's title rule, and [`Placement::body`] is what may hold task text.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Placement {
    pub id: PanelId,
    pub x: u16,
    pub y: u16,
    pub w: u16,
    pub h: u16,
}

impl Placement {
    /// `(x, y, w, h)` of the rows this panel may write into. Never zero-height
    /// for a placed panel — that is the invariant the fit exists to keep.
    pub fn body(&self) -> (u16, u16, u16, u16) {
        (self.x, self.y + 1, self.w, self.h.saturating_sub(1))
    }
}

/// The two arrangements the screen has (D313).
///
/// Both give the task list the full width. They differ in where everything
/// else goes: under the list on a wide screen, and in the list's own place,
/// one panel at a time, on a narrow one.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Rung {
    /// One panel fills the frame, the focused one; the closing rule names
    /// the others and the number that brings each in.
    Narrow,
    /// The list on top, PROJECTS and ACTIVITY under it, and BURNDOWN, PULSE,
    /// EFFORT and TOKENS side by side under that.
    Wide,
}

/// The smallest frame the wide arrangement is used at.
///
/// Four metric panels side by side need 20 cells each to say anything, and
/// the list keeps at least ten rows above the two bands under it.
pub const WIDE_WIDTH: u16 = 96;
pub const WIDE_HEIGHT: u16 = 28;

/// Which arrangement a terminal of this size gets. Both axes must allow the
/// wide one: a 200x16 tmux split has room for columns and none for bands.
pub fn rung_for(width: u16, height: u16) -> Rung {
    if width >= WIDE_WIDTH && height >= WIDE_HEIGHT {
        Rung::Wide
    } else {
        Rung::Narrow
    }
}

/// The whole screen's geometry.
#[derive(Clone, Debug)]
pub struct Screen {
    pub rung: Rung,
    /// Row 0, full width.
    pub status: Placement,
    pub panels: Vec<Placement>,
    /// The frame's closing rule.
    pub rule_y: u16,
    /// The key line.
    pub footer_y: u16,
}

impl Screen {
    pub fn placement(&self, id: PanelId) -> Option<&Placement> {
        self.panels.iter().find(|p| p.id == id)
    }

    /// Whether the panels take turns in one rectangle — the narrow rung, where
    /// a digit brings its panel into the space the list had.
    pub fn has_slot(&self) -> bool {
        self.placement(PanelId::Slot).is_some()
    }
}

/// Rows the frame always spends: the status bar, the closing rule, the footer.
const CHROME_ROWS: u16 = 3;

/// Each column's `(x, width)`, left to right, covering the full width with no
/// gap, an uneven division's remainder spread by ratatui's `Fill`. A column's
/// weight is its share: the two panels with a time axis get a third more than
/// a name and a number need (D318).
pub(crate) fn column_extents(width: u16, weights: &[u16]) -> Vec<(u16, u16)> {
    Layout::horizontal(weights.iter().map(|w| Constraint::Fill(*w)))
        .split(Rect::new(0, 0, width, 1))
        .iter()
        .map(|r| (r.x, r.width))
        .collect()
}

/// The floor below which the alternate screen is never entered (D58).
pub const MIN_WIDTH: u16 = 56;
pub const MIN_HEIGHT: u16 = 14;

/// The four panels that share the band under PROJECTS on the wide rung.
pub const METRICS: [PanelId; 4] = [
    PanelId::Burndown,
    PanelId::Pulse,
    PanelId::Effort,
    PanelId::Tokens,
];

/// Body rows each band keeps on the wide rung before the list grows past its
/// own floor. Three is what a burndown needs to be a line and not a dot, and
/// what PROJECTS needs to show more than the one project the cursor is on.
const BAND_FLOOR: u16 = 3;

/// The body rows the heatmap reads best at: a month line, seven days and the
/// key. One fewer puts the key beside the days and loses nothing.
const ACTIVITY_ROWS: u16 = 9;
/// The body rows the metrics keep on a frame that is not tall, and the most
/// they are given before the list has all it can fill.
const METRIC_ROWS: u16 = 6;
const METRIC_ROWS_TALL: u16 = 12;

/// A panel's share of the width in the band it stands in.
fn weight(id: PanelId) -> u16 {
    match id {
        PanelId::Burndown | PanelId::Pulse => 4,
        PanelId::Projects => 3,
        PanelId::Activity => 2,
        _ => 3,
    }
}

/// Turn a terminal size into a set of absolute rectangles, or `None` when the
/// terminal is too small to draw on at all.
///
/// `order` is the configured panel order (`dashboard.panels`); a panel absent
/// from it is never placed. `focus` is the panel the keys act on: on the wide
/// rung its band is served first, so a digit that focuses PROJECTS or a metric
/// also gives it the rows to show what it holds. The returned rectangles are
/// final — the renderer does no splitting of its own.
pub fn layout(
    width: u16,
    height: u16,
    order: &[PanelId],
    focus: PanelId,
    demand: &dyn Fn(PanelId) -> u16,
) -> Option<Screen> {
    if width < MIN_WIDTH || height < MIN_HEIGHT {
        return None;
    }
    let rung = rung_for(width, height);
    let budget = height - CHROME_ROWS;
    let panels = match rung {
        // One rectangle, full width and full height, for whichever panel is
        // focused. The list is the panel a narrow screen opens on, and it
        // keeps every cell of it.
        Rung::Narrow if order.is_empty() => Vec::new(),
        Rung::Narrow => vec![Placement {
            id: PanelId::Slot,
            x: 0,
            y: 1,
            w: width,
            h: budget,
        }],
        Rung::Wide => wide(width, budget, order, focus, demand),
    };
    Some(Screen {
        rung,
        status: Placement {
            id: PanelId::Tasks, // the status bar is not a panel; `id` is unused
            x: 0,
            y: 0,
            w: width,
            h: 1,
        },
        panels,
        rule_y: height - 2,
        footer_y: height - 1,
    })
}

/// The wide rung: three full-width bands, top to bottom — the list, PROJECTS
/// with ACTIVITY beside it, and the metric panels side by side.
///
/// Every band first gets its floor, and a band that cannot have its floor is
/// dropped from the bottom, never drawn clipped (D58). Then the charts get the
/// rows they read at, the metrics before the heatmap, while the list keeps half
/// of the frame (D318): on a store with a long list they never left their
/// floor of three rows, and a chart of three rows says nothing. The rows left over go
/// one band at a time, the focused band first and then top to bottom, each up
/// to what its content can fill (`demand`); rows nobody can use go to the
/// list, so the bands always end on the closing rule. A focused band other than the list stops at half the
/// budget, so the list never shrinks to a stub behind a Tab.
fn wide(
    width: u16,
    budget: u16,
    order: &[PanelId],
    focus: PanelId,
    demand: &dyn Fn(PanelId) -> u16,
) -> Vec<Placement> {
    let metrics: Vec<PanelId> = order
        .iter()
        .copied()
        .filter(|id| METRICS.contains(id))
        .collect();
    let mut bands: Vec<Vec<PanelId>> = Vec::new();
    for pair in [
        &[PanelId::Tasks][..],
        &[PanelId::Projects, PanelId::Activity],
    ] {
        let band: Vec<PanelId> = pair
            .iter()
            .copied()
            .filter(|id| order.contains(id))
            .collect();
        if !band.is_empty() {
            bands.push(band);
        }
    }
    if !metrics.is_empty() {
        bands.push(metrics);
    }
    let want =
        |band: &[PanelId]| -> u16 { band.iter().map(|id| demand(*id)).max().unwrap_or(1).max(1) };
    let floor = |band: &[PanelId]| -> u16 {
        if band.iter().any(|id| METRICS.contains(id)) {
            BAND_FLOOR
        } else {
            BAND_FLOOR.min(want(band))
        }
    };
    while !bands.is_empty() && bands.iter().map(|b| floor(b) + 1).sum::<u16>() > budget {
        bands.pop();
    }
    let mut rows: Vec<u16> = bands.iter().map(|b| floor(b)).collect();
    let mut leftover = budget - rows.iter().map(|r| r + 1).sum::<u16>();
    // The charts' rows, out of what the list does not need for its share. A
    // fixed order of steps, so a taller frame never takes a row away.
    let list = bands.iter().position(|b| b.contains(&PanelId::Tasks));
    let share = budget.div_ceil(2);
    let mut spare = match list {
        Some(i) => (leftover + rows[i] + 1).saturating_sub(share),
        None => leftover,
    };
    let steps = [
        (PanelId::Burndown, METRIC_ROWS),
        (PanelId::Activity, ACTIVITY_ROWS - 1),
        (PanelId::Burndown, METRIC_ROWS_TALL),
    ];
    for (id, reads_at) in steps {
        // A metric band is named by its place, whichever metrics are in it.
        let at = bands.iter().position(|b| {
            b.contains(&id) || (METRICS.contains(&id) && b.iter().any(|m| METRICS.contains(m)))
        });
        if let Some(i) = at {
            let take = want(&bands[i])
                .min(reads_at)
                .saturating_sub(rows[i])
                .min(spare);
            rows[i] += take;
            spare -= take;
            leftover -= take;
        }
    }
    let focused = bands.iter().position(|b| b.contains(&focus));
    let serve: Vec<usize> = focused
        .into_iter()
        .chain((0..bands.len()).filter(|i| Some(*i) != focused))
        .collect();
    for i in serve {
        let mut cap = want(&bands[i]).max(rows[i]);
        if Some(i) == focused && !bands[i].contains(&PanelId::Tasks) {
            // Half, stepping on odd budgets: the charts' share above steps on
            // even ones, and both at once took a row from the list on a frame
            // one row taller.
            cap = cap.min((budget.saturating_sub(1) / 2).max(rows[i]));
        }
        let take = cap.saturating_sub(rows[i]).min(leftover);
        rows[i] += take;
        leftover -= take;
    }
    // Whatever nobody could fill goes to the list, so the bands stay under
    // it and end on the closing rule: a blank stretch at the foot of the
    // list reads as a short list, one under the metrics as a broken frame.
    if let Some(i) = bands.iter().position(|b| b.contains(&PanelId::Tasks)) {
        rows[i] += leftover;
    }

    let mut out = Vec::new();
    let mut y = 1u16; // row 0 is the status bar
    for (band, body) in bands.iter().zip(rows) {
        let h = body + 1;
        let weights: Vec<u16> = band.iter().map(|id| weight(*id)).collect();
        let extents = column_extents(width, &weights);
        for (id, (x, w)) in band.iter().zip(extents) {
            out.push(Placement {
                id: *id,
                x,
                y,
                w,
                h,
            });
        }
        y += h;
    }
    out
}

/// How many tasks PROJECTS lists under its table for the project the cursor
/// is on, at most.
pub const URGENT_ROWS: usize = 5;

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

/// How many body rows `id` could actually fill, given this data.
///
/// The ceiling [`layout`] grows a band to. It counts the lines the matching
/// builder in `panels` would produce at its richest — headers included, because
/// a heading row a ceiling forgot stops the panel one row short of its last
/// task. An over-estimate where it cannot be exact: a row too many is a blank
/// line, a row too few hides a task behind a `…1 more` the space was there for.
///
/// `focused` matters only to PROJECTS: focused, it also lists the most urgent
/// tasks of the project under its cursor, and asks for the rows that takes.
/// The lines a selected task row may add to its one: the context line and
/// two more of title (D312).
pub(crate) const SELECTED_ROOM: usize = 3;

/// The rows a chart with nothing to draw asks for: its sentence, which wraps
/// once in a narrow column.
const EMPTY_ROWS: u16 = 2;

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

/// How many SELECTABLE rows `id` has — what the cursor counts.
///
/// A sibling of [`demand`] and not a use of it: `demand` counts body LINES,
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

/// One annotation, as `task.get` returns it.
#[derive(Clone, Debug)]
pub struct Note {
    pub created: Option<Timestamp>,
    pub body: String,
}

/// What `⏎` shows: one `task.get`, mapped.
///
/// A second reader beside [`Task`] rather than fields bolted onto it, because
/// the two come from different calls and the difference matters. `task.list`
/// fills every panel and carries no `depends_on`, no tags and no annotations;
/// `task.get` is one row, fetched once, and carries all three. Widening `Task`
/// would give every row on the screen three fields that are `None` for all of
/// them and populated for one.
///
/// `depends_on` is why this exists. It lives on `task.get` alone, so it is the
/// first thing on this screen that can answer BLOCKED's question.
#[derive(Clone, Debug)]
pub struct TaskDetail {
    pub short_id: i64,
    title: String,
    project: Option<String>,
    pub status: Status,
    pub priority: Option<Prio>,
    pub urgency: f64,
    pub blocked: bool,
    pub due: Option<Timestamp>,
    pub scheduled: Option<Timestamp>,
    pub wait: Option<Timestamp>,
    pub created: Timestamp,
    pub modified: Timestamp,
    pub completed: Option<Timestamp>,
    pub active_since: Option<Timestamp>,
    pub estimate_secs: Option<i64>,
    pub tracked_secs: i64,
    recurrence: Option<String>,
    depends_on: Vec<i64>,
    unmet_blockers: Vec<i64>,
    tags: Vec<String>,
    annotations: Vec<Note>,
}

impl TaskDetail {
    /// Sanitised title. The only way to read it.
    pub fn title(&self) -> &str {
        &self.title
    }

    /// Sanitised project name, `None` for the project-less bucket.
    pub fn project(&self) -> Option<&str> {
        self.project.as_deref()
    }

    /// Sanitised recurrence rule, `None` where the task does not repeat.
    pub fn recurrence(&self) -> Option<&str> {
        self.recurrence.as_deref()
    }

    /// The short_ids this task waits on — the answer BLOCKED could never give.
    pub fn depends_on(&self) -> &[i64] {
        &self.depends_on
    }

    /// The short_ids of `depends_on` edges still unmet (D145: `blocked` is
    /// exactly this list being non-empty). Unlike `depends_on`, a done or
    /// cancelled blocker does not appear here, so this is what "blocked by"
    /// must be drawn from — `depends_on` alone cannot tell a live block from
    /// a satisfied edge the task never dropped.
    pub fn unmet_blockers(&self) -> &[i64] {
        &self.unmet_blockers
    }

    /// Sanitised tag names.
    pub fn tags(&self) -> &[String] {
        &self.tags
    }

    /// Annotations, newest last, bodies sanitised.
    pub fn annotations(&self) -> &[Note] {
        &self.annotations
    }

    /// Map one `task.get` result.
    ///
    /// Every display string goes through the shared sanitiser HERE (D19), not
    /// at draw time — a ratatui cell is written to the terminal verbatim, and
    /// annotation bodies and tag names arrive on this call and on no other, so
    /// [`Task::from_json`]'s care does not cover them.
    pub fn from_json(v: &Value) -> Option<Self> {
        let ts = |k: &str| {
            v.get(k)
                .and_then(Value::as_str)
                .and_then(|s| s.parse().ok())
        };
        let modified: Timestamp = ts("modified")?;
        Some(TaskDetail {
            short_id: v.get("short_id").and_then(Value::as_i64)?,
            title: render::san(v.get("title").and_then(Value::as_str).unwrap_or("")),
            project: v.get("project").and_then(Value::as_str).map(render::san),
            status: Status::parse(v.get("status").and_then(Value::as_str).unwrap_or("")),
            priority: v
                .get("priority")
                .and_then(Value::as_str)
                .and_then(Prio::parse),
            urgency: v.get("urgency").and_then(Value::as_f64).unwrap_or(0.0),
            blocked: v.get("blocked").and_then(Value::as_bool).unwrap_or(false),
            due: ts("due"),
            scheduled: ts("scheduled"),
            wait: ts("wait"),
            created: ts("created").unwrap_or(modified),
            modified,
            completed: ts("completed"),
            active_since: ts("active_since"),
            // The one checked duration reader (D17/D14), for the reason
            // `Task::from_json` gives: a hand-rolled parse here would be the
            // next copy, and a previous copy was a bug.
            estimate_secs: v
                .get("estimate")
                .and_then(Value::as_str)
                .and_then(tasqx_core::datetime::duration_secs),
            tracked_secs: v
                .get("tracked")
                .and_then(Value::as_str)
                .and_then(tasqx_core::datetime::duration_secs)
                .unwrap_or(0),
            recurrence: v.get("recurrence").and_then(Value::as_str).map(render::san),
            depends_on: v
                .get("depends_on")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_i64).collect())
                .unwrap_or_default(),
            unmet_blockers: v
                .get("unmet_blockers")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|b| b.get("short_id").and_then(Value::as_i64))
                        .collect()
                })
                .unwrap_or_default(),
            tags: v
                .get("tags")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .map(render::san)
                        .collect()
                })
                .unwrap_or_default(),
            annotations: v
                .get("annotations")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .map(|n| Note {
                            created: n
                                .get("created")
                                .and_then(Value::as_str)
                                .and_then(|s| s.parse().ok()),
                            body: render::san(n.get("body").and_then(Value::as_str).unwrap_or("")),
                        })
                        .collect()
                })
                .unwrap_or_default(),
        })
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

#[cfg(test)]
mod tests;
