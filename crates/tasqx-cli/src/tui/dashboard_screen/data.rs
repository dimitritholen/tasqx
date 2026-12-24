//! The reads behind a frame, and the mark that says whether to read again.

use serde_json::{json, Value};
use tasqx_core::datetime::local_day::{local_date, local_midnight};
use tasqx_core::{dispatch, ApiError, Engine};

use crate::backend::Backend;
use crate::{chart, tui};

/// The four reads one dashboard refresh makes.
///
/// One `task.list {}` — UNFILTERED, because the burndown reconstructs backwards
/// from current state and needs every task's status — feeding five panels, and
/// one `report.summary` feeding two. `Engine::task_list` loads every row and
/// filters in Rust, so five limited calls would be five full scans; and two
/// summaries would double the heaviest read in the set.
pub(crate) fn dashboard_data(
    be: &mut Backend,
    days: usize,
    now: jiff::Timestamp,
    today: jiff::civil::Date,
) -> Result<tui::dashboard::model::Dashboard, ApiError> {
    use jiff::ToSpan;
    const EVENT_LIMIT: usize = 100_000;
    #[cfg(test)]
    FULL_READS.with(|n| n.set(n.get() + 1));

    // `task.list` answers one page (100 rows) when no `limit` is named, and the
    // header counts and every panel are drawn from these rows, so walk the
    // pages: a store past one page opened on "5 open · 0 active" (#1112).
    let tasks = crate::tui::pick_screen::candidates_in_pages(
        be,
        "",
        tasqx_core::engine::task::MAX_TASK_LIST_LIMIT,
        None,
    )?;
    let summary = be.call(
        "report.summary",
        &json!({
            "group_by": "project",
            "metrics": [
                "est_total", "tracked_total",
                "tokens_cache_read", "tokens_cache_creation", "tokens_in", "tokens_out"
            ]
        }),
    )?;
    // Archived projects still hold tasks and still get a summary group, so
    // hiding them here would leave that group unjoinable.
    let projects = be.call("project.list", &json!({ "include_archived": true }))?;
    let from = today.saturating_sub((days as i64 + 1).days());
    let events = be.call(
        "event.list",
        &json!({ "limit": EVENT_LIMIT, "from": local_midnight(from).to_string(),
                 "ops": chart::LIFECYCLE_OPS }),
    )?;

    Ok(tui::dashboard::model::build(
        tui::dashboard::model::Sources {
            tasks: &tasks,
            summary: &summary,
            projects: &projects,
            events: &events,
            event_limit: EVENT_LIMIT,
            days,
        },
        now,
        today,
    ))
}

#[cfg(test)]
thread_local! {
    /// How many times `dashboard_data` ran on this thread: what the refresh
    /// tests count.
    pub(super) static FULL_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The store's write watermark: the newest event in append order, or `None`
/// on a store with none. Every write logs an event (a token measurement and an
/// attribution included), so an unchanged mark means nothing the dashboard
/// draws was written (#33, D286). One indexed row, against the four reads
/// `dashboard_data` makes.
pub(crate) fn data_mark(be: &mut Backend) -> Result<Option<String>, ApiError> {
    let page = be.call("event.list", &json!({ "limit": 1, "order": "append" }))?;
    Ok(page["events"][0]["id"].as_str().map(str::to_string))
}

/// The dashboard's data, and the mark it was read at. The mark is read FIRST,
/// so a write landing between the two moves the mark past the one kept and
/// the next tick reads again, rather than the write being taken as seen.
pub(super) fn marked_data(
    be: &mut Backend,
    days: usize,
) -> Result<(tui::dashboard::model::Dashboard, Option<String>), ApiError> {
    let mark = data_mark(be)?;
    // One instant per data fetch, `today` DERIVED from it — never a second
    // clock read beside it, and never captured once for the process: a session
    // left open across midnight kept bucketing DUE against yesterday
    // (OVERDUE/TODAY wrong until restart) while `now` moved on without it.
    let now = crate::clock::now();
    let today = local_date(now);
    Ok((dashboard_data(be, days, now, today)?, mark))
}

/// The event log from `days_back` days before `anchor`, for a chart that only
/// draws that far (D59).
///
/// Before `event.list` took a bound, every chart read `{limit: 100000}` — a full
/// scan of a log that is append-only and never pruned, on a table that grows
/// with every mutation the store has ever recorded. The bound is per-arm and not
/// hoisted: throughput, heatmap and burndown draw three different windows, and
/// one shared `from` would silently be the narrowest of them.
///
/// `days_back` is passed generously by callers (a week of slack on the
/// week-bucketed charts). The bound is an optimisation and not semantics —
/// which became TRUE only with D60: under the forwards reconstruction a
/// narrower window really did change the answer, and this comment claimed
/// otherwise for as long as that was the case. Backwards, existence comes from
/// `created` and today's state from the snapshot, so a clipped window costs
/// only the days whose changes it hid.
///
/// `limit` stays as the belt to this parameter's braces: `ORDER BY id DESC
/// LIMIT n` drops the OLDEST rows if it ever binds, which is the direction the
/// burndown can absorb.
pub(crate) fn events_since(
    engine: &Engine,
    anchor: jiff::civil::Date,
    days_back: usize,
) -> Result<Value, ApiError> {
    dispatch(engine, "event.list", &since(anchor, days_back))
}

/// [`events_since`], cut to the closes and reopens a burndown replays, so
/// tags and notes cannot fill the page (D339).
pub(crate) fn lifecycle_events_since(
    engine: &Engine,
    anchor: jiff::civil::Date,
    days_back: usize,
) -> Result<Value, ApiError> {
    let mut params = since(anchor, days_back);
    params["ops"] = json!(chart::LIFECYCLE_OPS);
    dispatch(engine, "event.list", &params)
}

fn since(anchor: jiff::civil::Date, days_back: usize) -> Value {
    use jiff::ToSpan;
    let from = anchor.saturating_sub((days_back as i64).days());
    json!({ "limit": 100000, "from": format!("{from}T00:00:00Z") })
}

/// Resolve the task ids a burndown/throughput/heatmap chart covers, plus a
/// label for it. Split out of the `run_chart` arms so the scope rule is
/// testable on its own.
///
/// `filter` (#663/D173) is the SAME argv a caller would hand `run_list`: the
/// positional filter-DSL tail `tasqx chart <kind>` now takes, joined through
/// `filter::from_argv` rather than composed here — a project name with a
/// space is the caller's own quoting to get right (`chart burndown
/// 'project:"Home Renovation"'`), the identical rule `list`/`report`/`agenda`
/// already hold callers to, superseding the bespoke `--project`
/// quote-and-compose this function used to do for `burndown` alone.
///
/// Every branch goes through `task.list` with no status filter (D60). An
/// empty `filter` previously used an unfiltered `store.export`, which is what
/// let cancelled tasks inflate the whole-store burndown's "remaining work"
/// line.
pub(crate) fn burndown_members(
    engine: &Engine,
    filter: &[String],
) -> Result<(Vec<chart::Member>, String), ApiError> {
    let joined = tasqx_core::filter::from_argv(filter);
    let (filter, label) = if joined.trim().is_empty() {
        (None, "all tasks".to_string())
    } else {
        (Some(joined.clone()), joined)
    };
    // No `NOT_CANCELLED` any more. It existed because the old reconstruction
    // guessed "open" for a task whose closing event it could not see, so a
    // cancelled task hung open on the chart forever and had to be excluded
    // wholesale. Reconstructing backwards from the snapshot status closes it on
    // its cancel date instead — and keeping the filter would now DELETE the task
    // from the days it was genuinely open, which is a different wrong answer.
    //
    // Every page, not the first (#1111): a `task.list` naming no `limit` gets
    // D110's default page of 100, and a done task past it was out of scope, so
    // its completion vanished from every chart. `next_offset` walks to the end
    // however large the store grows past `MAX_TASK_LIST_LIMIT`.
    let mut params = json!({
        "fields": ["id", "status", "created", "completed"],
        "limit": tasqx_core::engine::task::MAX_TASK_LIST_LIMIT,
    });
    if let Some(f) = filter {
        params["filter"] = Value::String(f);
    }
    let pages =
        crate::tui::pick_screen::task_list_pages(|p| dispatch(engine, "task.list", p), params)?;
    let today = chart::today();
    let members = pages
        .iter()
        .flat_map(|page| chart::members_of(page, today))
        .collect();
    Ok((members, label))
}
