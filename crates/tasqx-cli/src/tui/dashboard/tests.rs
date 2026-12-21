//! Tests for the dashboard screen: the state machine, and the three assertions
//! that bind `render` to `layout`.
//!
//! The binding tests exist because of a failure `pick.rs` records against
//! itself — a pure geometry function can be right while `render` quietly
//! ignores it, and that is what shipped there once. A `contains` over the whole
//! buffer does not catch it: it is satisfied by a panel drawn one row off, in
//! the wrong column, or by a task whose title happens to read "BLOCKED on
//! legal". Three assertions are needed, and none of them alone is enough.

mod charts;
mod chrome;
mod colour;
mod cursor;
mod detail;
mod help;
mod history;
mod keys;
mod list_width;
mod panel_text;
mod scroll;
mod status_rows;
mod task_rows;
mod tiles;

use jiff::civil::date;
use model::{Dashboard, PanelId, Sources};
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyEventState, KeyModifiers};
use ratatui::Terminal;
use serde_json::json;

use super::*;
use crate::theme::{self, Caps, ColorDepth};

fn caps() -> Caps {
    Caps {
        depth: ColorDepth::Truecolor,
        ansi: true,
        unicode: true,
    }
}

fn ascii_caps() -> Caps {
    Caps {
        depth: ColorDepth::Ansi16,
        ansi: true,
        unicode: false,
    }
}

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent {
        code,
        modifiers: KeyModifiers::NONE,
        kind: KeyEventKind::Press,
        state: KeyEventState::NONE,
    }
}

/// A store with enough in it that every panel has something to draw — an empty
/// panel would satisfy a containment test trivially.
fn dash() -> Dashboard {
    let task = |id: i64, title: &str| {
        json!({
            "_rev": 1, "active_since": null, "blocked": false, "completed": null,
            "created": "2026-08-01T09:00:00Z", "due": null, "estimate": null,
            "id": format!("019fd213-0000-7000-8000-{id:012}"),
            "modified": "2026-08-01T09:00:00Z", "priority": "M", "project": "work",
            "recurrence": null, "remind": null, "scheduled": null, "short_id": id,
            "status": "pending", "tags": [], "title": title, "tracked": "PT0S",
            "urgency": id as f64, "wait": null
        })
    };
    let mut running = task(1, "the running one");
    running["status"] = json!("active");
    running["active_since"] = json!("2026-08-05T11:00:00Z");
    let mut blocked = task(2, "the blocked one");
    blocked["blocked"] = json!(true);
    let mut overdue = task(3, "the overdue one");
    overdue["due"] = json!("2026-07-01T00:00:00Z");

    model::build(
        Sources {
            tasks: &json!({ "count": 5, "tasks": [
                running, blocked, overdue, task(4, "a plain one"), task(5, "another")
            ]}),
            summary: &json!({ "groups": [{
                "count": 5, "project": "work", "est_total": "PT4H", "tracked_total": "PT1H",
                "tokens_cache_read": 900, "tokens_cache_creation": 80,
                "tokens_in": 7, "tokens_out": 5
            }]}),
            projects: &json!({ "count": 1, "projects": [{
                "archived": false, "default": true, "description": null,
                "id": "019fd213-0001-7000-8000-000000000001", "name": "work"
            }]}),
            events: &json!({ "count": 0, "events": [] }),
            event_limit: 100,
            days: 7,
        },
        "2026-08-05T12:00:00Z".parse().unwrap(),
        date(2026, 8, 5),
    )
}

/// A store whose DUE panel genuinely overflows: two tasks in each of the four
/// buckets, so twelve body lines behind four bucket names.
fn deadline_heavy() -> Dashboard {
    let due = |id: i64, title: &str, when: &str| {
        json!({
            "_rev": 1, "active_since": null, "blocked": false, "completed": null,
            "created": "2026-08-01T09:00:00Z", "due": when, "estimate": null,
            "id": format!("019fd213-0000-7000-8000-{id:012}"),
            "modified": "2026-08-01T09:00:00Z", "priority": "M", "project": "work",
            "recurrence": null, "remind": null, "scheduled": null, "short_id": id,
            "status": "pending", "tags": [], "title": title, "tracked": "PT0S",
            "urgency": id as f64, "wait": null
        })
    };
    let rows = vec![
        due(1, "overdue one", "2026-08-01T00:00:00Z"),
        due(2, "overdue two", "2026-08-02T00:00:00Z"),
        due(3, "today one", "2026-08-05T00:00:00Z"),
        due(4, "today two", "2026-08-05T00:00:00Z"),
        due(5, "tomorrow one", "2026-08-06T00:00:00Z"),
        due(6, "tomorrow two", "2026-08-06T00:00:00Z"),
        due(7, "this week one", "2026-08-09T00:00:00Z"),
        due(8, "LAST DEADLINE", "2026-08-10T00:00:00Z"),
    ];
    model::build(
        Sources {
            tasks: &json!({ "count": rows.len(), "tasks": rows }),
            summary: &json!({ "groups": [{
                "count": 8, "project": "work", "est_total": "PT4H", "tracked_total": "PT1H",
                "tokens_cache_read": 0, "tokens_cache_creation": 0,
                "tokens_in": 0, "tokens_out": 0
            }]}),
            projects: &json!({ "count": 1, "projects": [{
                "archived": false, "default": true, "description": null,
                "id": "019fd213-0001-7000-8000-000000000001", "name": "work"
            }]}),
            events: &json!({ "count": 0, "events": [] }),
            event_limit: 100,
            days: 7,
        },
        "2026-08-05T12:00:00Z".parse().unwrap(),
        date(2026, 8, 5),
    )
}

/// Every task row the list holds, in draw order — what the cursor walks.
fn task_rows(d: &Dashboard) -> Vec<&model::Task> {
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

fn app() -> App {
    App::new(dash(), all_panels(), 7, true)
}

fn draw_at(app: &App, w: u16, h: u16, caps: &Caps) -> Buffer {
    let th = theme::load("nord", None);
    let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
    term.draw(|f| render(app, &th, caps, f)).unwrap();
    term.backend().buffer().clone()
}

fn all_text(buf: &Buffer) -> String {
    (0..buf.area().height)
        .map(|y| {
            (0..buf.area().width)
                .map(|x| buf[(x, y)].symbol())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The text inside one rect, rows joined.
///
/// `pick`'s `line_at` reads a FULL terminal row, which on a three-column
/// dashboard crosses NEXT UP, DUE and BLOCKED at once — every existing
/// assertion idiom in this repo is single-column and does not transfer.
fn cell_text(buf: &Buffer, x: u16, y: u16, w: u16, h: u16) -> String {
    (y..y + h)
        .map(|row| {
            (x..x + w)
                .map(|col| buf[(col, row)].symbol())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Every rung, plus the floor.
const SIZES: [(u16, u16); 6] = [(160, 44), (120, 32), (96, 28), (80, 24), (60, 16), (56, 14)];

/// A `task.get` payload for the fixture's blocked task, waiting on two others.
fn blocked_card() -> model::TaskDetail {
    model::TaskDetail::from_json(&json!({
        "short_id": 2, "id": "019fd213-0000-7000-8000-000000000002",
        "title": "the blocked one", "project": "work",
        "status": "pending", "priority": "M", "urgency": 2.0, "blocked": true,
        "created": "2026-08-01T09:00:00Z", "modified": "2026-08-01T09:00:00Z",
        "due": null, "scheduled": null, "wait": null,
        "estimate": "PT2H", "tracked": "PT0S", "recurrence": null,
        "completed": null, "active_since": null,
        "depends_on": [1, 3],
        "unmet_blockers": [
            { "short_id": 1, "title": "the first blocker" },
            { "short_id": 3, "title": "the second blocker" },
        ],
        "tags": ["api"],
        "annotations": [{ "created": "2026-08-02T09:00:00Z", "body": "waiting on the API freeze" }],
    }))
    .expect("the fixture payload must parse")
}

/// The title the width tests read: long enough that no frame shows it whole
/// below 120 columns.
const LONG_TITLE: &str =
    "Keep the last ferry timetable available offline when the harbor connection drops";

/// Two projects, a long title, and more tasks than a 56x16 frame can show.
fn harbor() -> Dashboard {
    harbor_in("harbor")
}

/// [`harbor`], with the busy project under another name.
fn harbor_in(name: &str) -> Dashboard {
    let task = |id: i64, title: &str, project: &str, urgency: f64| {
        json!({
            "_rev": 1, "active_since": null, "blocked": false, "completed": null,
            "created": "2026-08-01T09:00:00Z", "due": null, "estimate": "PT1H",
            "id": format!("019fd213-0000-7000-8000-{id:012}"),
            "modified": "2026-08-01T09:00:00Z", "priority": "M", "project": project,
            "recurrence": null, "remind": null, "scheduled": null, "short_id": id,
            "status": "pending", "tags": [], "title": title, "tracked": "PT0S",
            "urgency": urgency, "wait": null
        })
    };
    let mut rows = vec![task(42, LONG_TITLE, name, 20.0)];
    for i in 0..13 {
        rows.push(task(
            50 + i,
            &format!("harbor chore {i}"),
            name,
            10.0 - i as f64 * 0.5,
        ));
    }
    rows.push(task(90, "a work task", "work", 1.0));
    model::build(
        Sources {
            tasks: &json!({ "count": rows.len(), "tasks": rows }),
            summary: &json!({ "groups": [
                { "count": 14, "project": name, "est_total": "PT14H", "tracked_total": "PT0S",
                  "tokens_cache_read": 0, "tokens_cache_creation": 0, "tokens_in": 0, "tokens_out": 0 },
                { "count": 1, "project": "work", "est_total": "PT1H", "tracked_total": "PT0S",
                  "tokens_cache_read": 0, "tokens_cache_creation": 0, "tokens_in": 0, "tokens_out": 0 }
            ]}),
            projects: &json!({ "count": 2, "projects": [
                { "archived": false, "default": true, "description": null,
                  "id": "019fd213-0001-7000-8000-000000000001", "name": name },
                { "archived": false, "default": false, "description": null,
                  "id": "019fd213-0001-7000-8000-000000000002", "name": "work" }
            ]}),
            events: &json!({ "count": 0, "events": [] }),
            event_limit: 100,
            days: 7,
        },
        "2026-08-05T12:00:00Z".parse().unwrap(),
        date(2026, 8, 5),
    )
}

fn harbor_app() -> App {
    App::new(harbor(), all_panels(), 7, true)
}

/// Feed the state machine what a draw at this size placed, as the loop does.
fn settle(a: &mut App, w: u16, h: u16) {
    if let Some(s) = a.screen(w, h) {
        let placed: Vec<PanelId> = s.panels.iter().map(|p| p.id).collect();
        a.observe(&placed, s.has_slot());
    }
}

fn rows_of(buf: &Buffer) -> Vec<String> {
    all_text(buf).lines().map(str::to_string).collect()
}

/// The row a panel's label sits on, by its title.
fn rule_row(buf: &Buffer, title: &str) -> Option<usize> {
    rows_of(buf)
        .iter()
        .position(|r| r.contains(&format!("─ {title} ")) || r.contains(&format!("▸{title} ")))
}

/// The text of a panel body built at `w`x`h`, a line per row.
fn body_lines(id: PanelId, d: &Dashboard, w: u16, h: u16, cursor: panels::Cursor) -> Vec<String> {
    panels::body(
        id,
        d,
        ratatui::layout::Size::new(w, h),
        cursor,
        &theme::load("nord", None),
        &caps(),
        true,
    )
    .iter()
    .map(|l| l.to_string())
    .collect()
}

const FERRY: &str =
    "Keep the last ferry timetable available offline when the harbor connection drops";

/// The terminal study's harbor queue at 12:00 UTC: the ferry task due today
/// 17:00 with a two-hour estimate, an overdue task above it, a blocked one,
/// and a long title below. With `running`, the ferry task's timer started at
/// 11:48 after five hours tracked in earlier runs.
fn ferry_queue(running: bool) -> Dashboard {
    let task = |id: i64, title: &str, urgency: f64| {
        json!({
            "_rev": 1, "active_since": null, "blocked": false, "completed": null,
            "created": "2026-09-01T09:00:00Z", "due": null, "estimate": null,
            "id": format!("019fd213-0000-7000-8000-{id:012}"),
            "modified": "2026-09-10T09:00:00Z", "priority": "M", "project": "harbor",
            "recurrence": null, "remind": null, "scheduled": null, "short_id": id,
            "status": "pending", "tags": [], "title": title, "tracked": "PT0S",
            "urgency": urgency, "wait": null
        })
    };
    let mut late = task(38, "Correct Sunday departures at East Pier", 15.3);
    late["due"] = json!("2026-09-15T12:00:00Z");
    late["priority"] = json!("H");
    let mut ferry = task(42, FERRY, 13.5);
    ferry["due"] = json!("2026-09-16T17:00:00Z");
    ferry["estimate"] = json!("PT2H");
    ferry["priority"] = json!("H");
    ferry["tags"] = json!(["mobile", "offline"]);
    if running {
        ferry["status"] = json!("active");
        ferry["active_since"] = json!("2026-09-16T11:48:00Z");
        ferry["tracked"] = json!("PT5H12M");
    }
    let mut stuck = task(48, "Confirm bicycle capacity on the night boat", 11.7);
    stuck["blocked"] = json!(true);
    let rows = vec![
        late,
        task(51, "Recheck transfer times at North Quay", 14.4),
        ferry,
        task(37, "Add a route key to the pocket map", 12.6),
        stuck,
        task(
            53,
            "Check ferry fares against the ticket office and the kiosk prices",
            9.9,
        ),
    ];
    model::build(
        Sources {
            tasks: &json!({ "count": rows.len(), "tasks": rows }),
            summary: &json!({ "groups": [{
                "count": 6, "project": "harbor", "est_total": "PT2H", "tracked_total": "PT5H",
                "tokens_cache_read": 0, "tokens_cache_creation": 0,
                "tokens_in": 0, "tokens_out": 0
            }]}),
            projects: &json!({ "count": 1, "projects": [{
                "archived": false, "default": true, "description": null,
                "id": "019fd213-0001-7000-8000-000000000001", "name": "harbor"
            }]}),
            events: &json!({ "count": 0, "events": [] }),
            event_limit: 100,
            days: 7,
        },
        "2026-09-16T12:00:00Z".parse().unwrap(),
        date(2026, 9, 16),
    )
}

/// The dashboard under slate, the default theme, with the cursor `down`
/// rows into the list.
fn slate_at(d: Dashboard, down: usize, w: u16, h: u16, caps: &Caps) -> Buffer {
    let panels = all_panels();
    let mut a = App::new(d, panels.clone(), 7, true);
    a.observe(&panels, false);
    for _ in 0..down {
        a.on_key(key(KeyCode::Char('j')));
    }
    let th = theme::builtin("slate").unwrap();
    let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
    term.draw(|f| render(&a, &th, caps, f)).unwrap();
    term.backend().buffer().clone()
}

fn rgb(c: theme::Rgb) -> ratatui::style::Color {
    ratatui::style::Color::Rgb(c.r, c.g, c.b)
}

/// A store at noon on Wednesday 2026-08-05 with `ages` of finished tasks (days
/// since each was done, a day's work each), `open` open ones created
/// `open_age` days ago, and an estimate on every other one.
fn chart_store(ages: &[i64], open: usize, open_age: i64, days: usize) -> Dashboard {
    let now: jiff::Timestamp = "2026-08-05T12:00:00Z".parse().unwrap();
    let ago = |d: i64| (now - jiff::SignedDuration::from_hours(24 * d)).to_string();
    let mut tasks = Vec::new();
    let mut events = Vec::new();
    let mut add = |created: i64, done: Option<i64>| {
        let n = tasks.len() + 1;
        let id = format!("019fd213-0000-7000-8000-{n:012}");
        events.push(json!({
            "op": "add", "entity": "task", "entity_id": id, "ts": ago(created),
            "payload": { "status": "pending" }
        }));
        if let Some(d) = done {
            events.push(json!({
                "op": "done", "entity": "task", "entity_id": id, "ts": ago(d),
                "payload": { "status": "done" }
            }));
        }
        tasks.push(json!({
            "_rev": 1, "active_since": null, "blocked": false,
            "completed": done.map(ago), "created": ago(created), "due": null,
            "estimate": (n % 2 == 0).then_some("PT3H"), "id": id, "modified": ago(created),
            "priority": "M", "project": (["harbor", "a-project-with-a-long-name"][n % 2]),
            "recurrence": null, "remind": null, "scheduled": null, "short_id": n,
            "status": if done.is_some() { "done" } else { "pending" }, "tags": [],
            "title": format!("t{n}"), "tracked": "PT0S", "urgency": 1.0, "wait": null
        }));
    };
    for a in ages {
        add(a + 1, Some(*a));
    }
    for _ in 0..open {
        add(open_age, None);
    }
    let group = |name: &str| {
        json!({ "count": 1, "project": name, "est_total": "PT900H", "tracked_total": "PT12H34M",
                "tokens_cache_read": 1_234_567, "tokens_cache_creation": 98_765,
                "tokens_in": 4_321, "tokens_out": 9 })
    };
    let project = |i: u8, name: &str| {
        json!({ "archived": false, "default": i == 1, "description": null,
                "id": format!("019fd213-0001-7000-8000-00000000000{i}"), "name": name })
    };
    let some = !tasks.is_empty();
    model::build(
        Sources {
            tasks: &json!({ "count": tasks.len(), "tasks": tasks }),
            summary: &json!({ "groups": if some {
                vec![group("harbor"), group("a-project-with-a-long-name")]
            } else { vec![] } }),
            projects: &json!({ "count": 2, "projects": if some {
                vec![project(1, "harbor"), project(2, "a-project-with-a-long-name")]
            } else { vec![] } }),
            events: &json!({ "count": events.len(), "events": events }),
            event_limit: 100_000,
            days,
        },
        now,
        date(2026, 8, 5),
    )
}

/// The panels D318 draws.
const CHARTS: [PanelId; 6] = [
    PanelId::Projects,
    PanelId::Burndown,
    PanelId::Pulse,
    PanelId::Effort,
    PanelId::Tokens,
    PanelId::Activity,
];

/// A chart's body with no cursor on it, in `theme`.
fn chart_body(
    id: PanelId,
    d: &Dashboard,
    (w, h): (u16, u16),
    theme: &str,
    caps: &Caps,
    braille: bool,
) -> Vec<ratatui::text::Line<'static>> {
    let cursor = panels::Cursor {
        row: 0,
        shown: false,
    };
    let theme = theme::builtin(theme).unwrap();
    let size = ratatui::layout::Size::new(w, h);
    panels::body(id, d, size, cursor, &theme, caps, braille)
}

fn strings(lines: &[ratatui::text::Line<'static>]) -> Vec<String> {
    lines.iter().map(|l| l.to_string()).collect()
}

/// The stores a chart has to survive: nothing, one day, zeroes, a busy half
/// year, and counts in the tens of thousands.
fn chart_stores() -> Vec<(&'static str, Dashboard)> {
    let busy: Vec<i64> = (0..180).flat_map(|d| vec![d; (d % 5) as usize]).collect();
    let mut huge = chart_store(&busy, 60, 40, 30);
    huge.pulse.done = [1_234_567, 2_345_678, 3_456_789];
    huge.pulse.done_before = Some(1);
    huge.pulse.churn = -9_876_543;
    huge.pulse.cycle_days = Some(98_765.4);
    huge.pulse.cycle_days_recent = Some(12_345.6);
    huge.status.open = 7_654_321;
    huge.projects.rows[0].open = 7_654_321;
    huge.projects.rows[1].overdue = 123_456;
    huge.effort.by_project[0].1 = 999_999_999;
    huge.effort.est_open_secs = 999_999_999;
    huge.activity.done[3] = u32::MAX;
    for (p, s) in huge
        .burndown
        .series
        .iter_mut()
        .zip(&mut huge.burndown.scope)
    {
        p.remaining = 7_654_321;
        *s = u32::MAX;
    }
    vec![
        ("empty", chart_store(&[], 0, 0, 7)),
        ("one day", chart_store(&[], 2, 0, 7)),
        ("nothing done", chart_store(&[], 9, 60, 14)),
        ("busy", chart_store(&busy, 60, 40, 30)),
        ("huge", huge),
    ]
}
