//! Tests for the dashboard's data layer and geometry.
//!
//! Both halves are pure, so all of this is ordinary unit testing with no
//! terminal anywhere — which is the whole reason the split exists. The JSON
//! fixtures below are copied from real `--json` output against a seeded store,
//! not invented: a mapper tested against a shape the engine does not produce is
//! a mapper that passes and then reads nothing.

mod geometry;
mod mappers;
mod projects_and_tokens;

use jiff::civil::date;
use jiff::Timestamp;
use serde_json::{json, Value};

use super::build::build_sorted;
use super::*;

fn now() -> Timestamp {
    "2026-08-05T12:00:00Z".parse().unwrap()
}

fn today() -> jiff::civil::Date {
    date(2026, 8, 5)
}

/// One task row with every key `task.list {}` really emits, defaults matching a
/// minimal task. Nulls are emitted rather than omitted, which is why every
/// nullable key is present and set to `null` here.
fn task_row(short_id: i64, title: &str) -> Value {
    json!({
        "_rev": 1,
        "active_since": null,
        "blocked": false,
        "completed": null,
        "created": "2026-08-01T09:00:00Z",
        "due": null,
        "estimate": null,
        "id": format!("019fd213-0000-7000-8000-{short_id:012}"),
        "modified": "2026-08-01T09:00:00Z",
        "priority": null,
        "project": "work",
        "recurrence": null,
        "remind": null,
        "scheduled": null,
        "short_id": short_id,
        "status": "pending",
        "tags": [],
        "title": title,
        "tracked": "PT0S",
        "urgency": 0.0,
        "wait": null
    })
}

fn with(mut row: Value, key: &str, v: Value) -> Value {
    row[key] = v;
    row
}

fn task_list(rows: Vec<Value>) -> Value {
    json!({ "count": rows.len(), "tasks": rows })
}

/// A `report.summary {group_by:"project"}` result in the observed shape: the
/// group key is a field named after the grouping, metrics sit flat beside it,
/// and `count` arrives whether asked for or not.
fn summary(groups: Vec<Value>) -> Value {
    json!({ "generated": "2026-08-05T12:00:00Z", "groups": groups })
}

fn group(project: &str, est: &str, tracked: &str, buckets: [i64; 4]) -> Value {
    json!({
        "count": 1,
        "project": project,
        "est_total": est,
        "tracked_total": tracked,
        "tokens_cache_read": buckets[0],
        "tokens_cache_creation": buckets[1],
        "tokens_in": buckets[2],
        "tokens_out": buckets[3],
    })
}

fn project_list(rows: Vec<Value>) -> Value {
    json!({ "count": rows.len(), "projects": rows })
}

fn project(name: &str, default: bool, archived: bool) -> Value {
    json!({
        "archived": archived,
        "default": default,
        "description": null,
        "id": format!("019fd213-0001-7000-8000-{}", name.len()),
        "name": name
    })
}

fn no_events() -> Value {
    json!({ "count": 0, "events": [] })
}

fn build_with(tasks: Value, summary: Value, projects: Value) -> Dashboard {
    build_sorted_with(tasks, summary, projects, Sort::default())
}

/// [`build_with`] in a chosen order, for the tests about what an order changes
/// — `touched` is the one that also changes WHICH rows are in the list.
fn build_sorted_with(tasks: Value, summary: Value, projects: Value, sort: Sort) -> Dashboard {
    build_sorted(
        Sources {
            tasks: &tasks,
            summary: &summary,
            projects: &projects,
            events: &no_events(),
            event_limit: 100,
            days: 7,
        },
        now(),
        today(),
        sort,
    )
}

/// Every panel this ladder can place, in display order.
/// Every task row the list holds, in draw order. What the cursor walks and
/// what the panel draws, which is the only ordering worth asserting against.
fn rows(d: &Dashboard) -> Vec<&Task> {
    d.tasks.groups.iter().flat_map(|g| &g.rows).collect()
}

fn all_panels() -> Vec<PanelId> {
    vec![
        PanelId::Tasks,
        PanelId::Projects,
        PanelId::Burndown,
        PanelId::Pulse,
        PanelId::Effort,
        PanelId::Tokens,
        PanelId::Activity,
    ]
}
