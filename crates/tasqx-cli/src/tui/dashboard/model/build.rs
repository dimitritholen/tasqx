//! The mappers: the JSON answers in, a [`Dashboard`] out.

use std::collections::HashMap;

use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::Timestamp;
use serde_json::Value;

use super::groups::{group_tasks, Sort};
use super::project_rows::build_projects_and_tokens;
use super::sections::{Activity, Burndown, Dashboard, Effort, Pulse, StatusBar, ACTIVITY_DAYS};
use super::task::{Status, Task};
use crate::{chart, render};

pub(super) fn rows_of<'a>(v: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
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
