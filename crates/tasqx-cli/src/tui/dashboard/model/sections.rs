//! The panels' submodels: what each one counts.

use jiff::civil::Date;
use jiff::Timestamp;

use super::groups::Tasks;
use crate::chart;

/// The header line: the numbers that say whether anything needs attention now.
#[derive(Clone, Debug, Default)]
pub struct StatusBar {
    pub(super) project: Option<String>,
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

/// How the work is MOVING, as opposed to what is on the list (D80).
///
/// Every figure is derived from the snapshot the other panels already read —
/// no call was added for it, which is what the spec checked before naming it.
#[derive(Clone, Debug, Default)]
pub struct Pulse {
    /// Completions in the last 7, 14 and 30 days: local days, today among them,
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
    pub(super) name: Option<String>,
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
    pub(super) name: Option<String>,
    pub buckets: [i64; 4],
    // #217: D50's trust hierarchy, carried from `report.summary`'s
    // `tokens_confidence` — the group's WORST measurement, since the four
    // buckets above are already a blend across every measurement that fed
    // them and cannot answer "how sure are we" on their own.
    pub(super) confidence: Option<String>,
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
