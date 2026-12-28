//! The model: one record per exported task.

use std::collections::{HashMap, HashSet};

use jiff::civil::Date;
use jiff::Timestamp;
use serde_json::Value;
use tasqx_core::datetime::duration_secs;

use crate::chart;
use crate::chart::{Lifecycle, Member};
use crate::html::period::{day_of, Period};
use crate::html::values::{array_at, parse_ts};

pub(super) struct Task<'a> {
    pub(super) v: &'a Value,
    pub(super) short: i64,
    pub(super) title: &'a str,
    pub(super) project: &'a str,
    pub(super) status: &'a str,
    pub(super) priority: &'a str,
    pub(super) created: Timestamp,
    pub(super) completed: Option<Timestamp>,
    pub(super) due: Option<Timestamp>,
    pub(super) est: Option<i64>,
    pub(super) tracked: i64,
    /// Indexes of the in-export tasks this one depends on, and of the ones
    /// that depend on it.
    pub(super) deps: Vec<usize>,
    pub(super) blocks: Vec<usize>,
    /// The engine says it is blocked now, by something this export does not
    /// carry (a filter drops edges that leave its scope).
    pub(super) blocked_outside: bool,
    pub(super) blocked_now: bool,
    pub(super) working: bool,
    pub(super) started: Option<Timestamp>,
    pub(super) reopened: Option<Timestamp>,
    pub(super) checks: (usize, usize),
    pub(super) member: Option<&'a Member>,
}

pub(super) struct Model<'a> {
    pub(super) tasks: Vec<Task<'a>>,
    pub(super) moves: HashMap<&'a str, Vec<(Timestamp, Lifecycle)>>,
    pub(super) now: Timestamp,
    pub(super) p: Period,
    /// The earliest `created` in the export — the chart's left edge.
    pub(super) store_start: Date,
    /// `(project, task indexes)`, busiest first; the page's scopes.
    pub(super) projects: Vec<(&'a str, Vec<usize>)>,
}

/// The newest start and reopen per task, by its id and the op, off the export's
/// own events. One that an `undo` on the same task took back is none.
fn newest_starts(export: &Value) -> HashMap<(&str, &str), Timestamp> {
    let of_tasks = || {
        let events = array_at(export, "events").iter();
        events.filter(|ev| ev["entity"] == "task")
    };
    let undos = of_tasks().filter(|ev| ev["op"] == "undo");
    let undone: HashSet<_> = undos
        .map(|ev| (&ev["entity_id"], &ev["payload"]["reverted"]))
        .collect();
    let mut newest = HashMap::new();
    for ev in of_tasks() {
        let on = ev["entity_id"].as_str();
        let op = ev["op"]
            .as_str()
            .filter(|op| ["start", "reopen"].contains(op));
        let at = ev["ts"].as_str().and_then(parse_ts);
        let (Some(on), Some(op), Some(at)) = (on, op, at) else {
            continue;
        };
        if !undone.contains(&(&ev["entity_id"], &ev["id"])) {
            let slot = newest.entry((on, op)).or_insert(at);
            *slot = at.max(*slot);
        }
    }
    newest
}

fn read_starts(export: &Value, index: &HashMap<&str, usize>, tasks: &mut [Task]) {
    for ((id, op), at) in newest_starts(export) {
        let Some(task) = index.get(id).map(|&i| &mut tasks[i]) else {
            continue;
        };
        match op {
            "start" => task.started = Some(at),
            _ => task.reopened = Some(at),
        }
    }
}

impl<'a> Model<'a> {
    pub(super) fn new(
        export: &'a Value,
        members: &'a [Member],
        blocked: &HashSet<i64>,
        working: &HashSet<i64>,
        now: Timestamp,
        p: Period,
    ) -> Model<'a> {
        let rows = array_at(export, "tasks");
        let by_id: HashMap<&str, &Member> = members.iter().map(|m| (m.id.as_str(), m)).collect();
        let moves = chart::lifecycle_moves(export, members);
        let ts = |t: &Value, k: &str| t.get(k).and_then(Value::as_str).and_then(parse_ts);
        let s = |t: &'a Value, k: &str| t.get(k).and_then(Value::as_str).unwrap_or("");

        let mut index: HashMap<&str, usize> = HashMap::new();
        let mut tasks: Vec<Task<'a>> = Vec::with_capacity(rows.len());
        for t in rows {
            let (Some(short), Some(created)) =
                (t.get("short_id").and_then(Value::as_i64), ts(t, "created"))
            else {
                continue;
            };
            let id = s(t, "id");
            index.insert(id, tasks.len());
            let checks = t
                .get("checks")
                .and_then(Value::as_array)
                .map(|cs| {
                    let passed = cs
                        .iter()
                        .filter(|c| c.get("state").and_then(Value::as_str) == Some("passed"))
                        .count();
                    (cs.len(), passed)
                })
                .unwrap_or((0, 0));
            tasks.push(Task {
                v: t,
                short,
                title: s(t, "title"),
                project: s(t, "project"),
                status: s(t, "status"),
                priority: s(t, "priority"),
                created,
                completed: ts(t, "completed"),
                due: ts(t, "due"),
                est: t
                    .get("estimate")
                    .and_then(Value::as_str)
                    .and_then(duration_secs)
                    .filter(|e| *e > 0),
                tracked: t
                    .get("tracked_seconds")
                    .and_then(Value::as_i64)
                    .unwrap_or(0),
                deps: Vec::new(),
                blocks: Vec::new(),
                blocked_outside: false,
                blocked_now: blocked.contains(&short),
                working: working.contains(&short),
                started: None,
                reopened: None,
                checks,
                member: by_id.get(id).copied(),
            });
        }
        for i in 0..tasks.len() {
            let deps: Vec<usize> = tasks[i]
                .v
                .get("depends_on")
                .and_then(Value::as_array)
                .map(|ds| {
                    ds.iter()
                        .filter_map(Value::as_str)
                        .filter_map(|d| index.get(d).copied())
                        .collect()
                })
                .unwrap_or_default();
            for &d in &deps {
                tasks[d].blocks.push(i);
            }
            tasks[i].deps = deps;
        }
        read_starts(export, &index, &mut tasks);
        let store_start = tasks
            .iter()
            .map(|t| day_of(t.created))
            .min()
            .unwrap_or_else(|| day_of(now));
        let mut m = Model {
            tasks,
            moves,
            now,
            p,
            store_start,
            projects: Vec::new(),
        };
        let today = day_of(now);
        for i in 0..m.tasks.len() {
            let outside =
                m.tasks[i].blocked_now && !m.tasks[i].deps.iter().any(|&d| m.open_on(d, today));
            m.tasks[i].blocked_outside = outside;
        }
        let mut by_project: HashMap<&'a str, Vec<usize>> = HashMap::new();
        for (i, t) in m.tasks.iter().enumerate() {
            by_project.entry(t.project).or_default().push(i);
        }
        let mut projects: Vec<(&str, Vec<usize>)> = by_project.into_iter().collect();
        let last = m.p.last;
        projects.sort_by(|a, b| {
            let open = |ix: &[usize]| ix.iter().filter(|&&i| m.open_on(i, last)).count();
            open(&b.1).cmp(&open(&a.1)).then(a.0.cmp(b.0))
        });
        m.projects = projects;
        m
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A project can carry the id of a task, and neither its start nor its undo
    /// is about that task.
    #[test]
    fn an_event_of_a_project_with_the_id_of_a_task_counts_for_nothing() {
        let event = |id: &str, entity: &str, op: &str| {
            json!({ "id": id, "entity": entity, "entity_id": "a", "op": op,
                    "ts": "2026-01-01T09:00:00Z", "payload": { "reverted": "e1" } })
        };
        let started = |events: Value| !newest_starts(&json!({ "events": events })).is_empty();
        let start = event("e1", "task", "start");
        assert!(started(json!([start, event("e2", "project", "undo")])));
        assert!(!started(json!([start, event("e2", "task", "undo")])));
        assert!(!started(json!([event("e1", "project", "start")])));
    }

    /// An `undo` takes back an event of its own task only.
    #[test]
    fn an_undo_on_another_task_hides_no_start() {
        let ts = "2026-01-01T09:00:00Z";
        let event = |id: &str, on: &str, op: &str, payload: Value| {
            json!({ "id": id, "entity": "task", "entity_id": on, "op": op, "ts": ts,
                    "payload": payload })
        };
        let started = |undo_on: &str| {
            let undo = event("e2", undo_on, "undo", json!({ "reverted": "e1" }));
            let export = json!({ "events": [event("e1", "a", "start", json!({})), undo] });
            newest_starts(&export).contains_key(&("a", "start"))
        };
        assert!(started("b"));
        assert!(!started("a"));
    }
}
