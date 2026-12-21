//! Tests for the dashboard's data layer and geometry.
//!
//! Both halves are pure, so all of this is ordinary unit testing with no
//! terminal anywhere — which is the whole reason the split exists. The JSON
//! fixtures below are copied from real `--json` output against a seeded store,
//! not invented: a mapper tested against a shape the engine does not produce is
//! a mapper that passes and then reads nothing.

use super::{build::build_sorted, demand::SELECTED_ROOM, layout::wide, screen::rung_for, *};

/// Unbounded demand: these tests assert about GEOMETRY, so every panel is
/// treated as having more content than any terminal could hold. The
/// content-aware ceiling has its own tests — mixing the two here would make a
/// pure-arithmetic assertion depend on a fixture's task count.
const ANY: &dyn Fn(PanelId) -> u16 = &|_| u16::MAX;
use jiff::civil::date;
use jiff::Timestamp;
use serde_json::{json, Value};

// ============================================================================
// Fixtures
// ============================================================================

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

// ============================================================================
// Geometry
// ============================================================================

/// The invariants that make a layout drawable at all, asserted over the whole
/// range of terminal sizes rather than at a handful of sampled points.
///
/// A violation of any of these is a panel drawn on top of another, a panel
/// hanging off the screen, or a box with nothing inside it — the three things
/// that read as a broken program rather than a small screen.
#[test]
fn every_placement_is_inside_the_frame_and_overlaps_nothing() {
    for w in [56u16, 60, 72, 80, 95, 96, 100, 120, 150, 200] {
        for h in [14u16, 18, 22, 24, 27, 28, 32, 40, 50] {
            for focus in all_panels() {
                let Some(screen) = layout(w, h, &all_panels(), focus, ANY) else {
                    panic!("{w}x{h} is at or above the floor and must produce a layout");
                };
                for p in &screen.panels {
                    assert!(
                        p.x + p.w <= w && p.y + p.h <= h,
                        "{w}x{h}: {:?} at ({},{}) {}x{} escapes the frame",
                        p.id,
                        p.x,
                        p.y,
                        p.w,
                        p.h
                    );
                    assert!(p.y >= 1, "{w}x{h}: {:?} overwrites the status bar", p.id);
                    assert!(
                        p.y + p.h <= screen.rule_y,
                        "{w}x{h}: {:?} runs into the footer chrome",
                        p.id
                    );
                    assert!(
                        p.body().3 >= 1,
                        "{w}x{h}: {:?} was placed with no room for content",
                        p.id
                    );
                }
                for (i, a) in screen.panels.iter().enumerate() {
                    for b in &screen.panels[i + 1..] {
                        let disjoint = a.x + a.w <= b.x
                            || b.x + b.w <= a.x
                            || a.y + a.h <= b.y
                            || b.y + b.h <= a.y;
                        assert!(disjoint, "{w}x{h}: {:?} and {:?} overlap", a.id, b.id);
                    }
                }
            }
        }
    }
}

/// Below the floor the alternate screen is never entered (D58), and the boundary
/// is exact rather than approximately right.
#[test]
fn the_layout_refuses_below_the_floor_and_accepts_exactly_at_it() {
    let t = PanelId::Tasks;
    assert!(layout(55, 14, &all_panels(), t, ANY).is_none(), "55 wide");
    assert!(layout(56, 13, &all_panels(), t, ANY).is_none(), "13 high");
    assert!(
        layout(56, 14, &all_panels(), t, ANY).is_some(),
        "56x14 is the floor itself and must draw"
    );
}

/// Under the wide size one rectangle takes every row between the status bar
/// and the closing rule, at the full width (D313).
#[test]
fn a_narrow_frame_is_one_full_width_rectangle_the_panels_take_turns_in() {
    for (w, h) in [
        (56u16, 14u16),
        (56, 16),
        (60, 20),
        (80, 24),
        (95, 40),
        (200, 27),
    ] {
        let screen = layout(w, h, &all_panels(), PanelId::Tasks, ANY).unwrap();
        assert_eq!(screen.rung, Rung::Narrow, "{w}x{h}");
        assert_eq!(rung_for(w, h), Rung::Narrow, "{w}x{h}");
        assert!(screen.has_slot(), "{w}x{h}");
        let [p] = screen.panels.as_slice() else {
            panic!("{w}x{h}: one rectangle, got {:?}", screen.panels);
        };
        assert_eq!((p.x, p.y, p.w), (0, 1, w), "{w}x{h}");
        assert_eq!(
            p.y + p.h,
            screen.rule_y,
            "{w}x{h}: down to the closing rule"
        );
        assert_eq!((screen.rule_y, screen.footer_y), (h - 2, h - 1));
    }
}

/// On a wide frame the list is on top at the full width, PROJECTS under it
/// with ACTIVITY beside it, and the metrics side by side under that (D313,
/// D318).
#[test]
fn a_wide_frame_stacks_the_list_projects_and_the_metrics_band() {
    for (w, h) in [(96u16, 28u16), (120, 36), (200, 60)] {
        let screen = layout(w, h, &all_panels(), PanelId::Tasks, ANY).unwrap();
        assert_eq!(screen.rung, Rung::Wide, "{w}x{h}");
        assert!(!screen.has_slot(), "{w}x{h}");
        let tasks = screen.placement(PanelId::Tasks).unwrap();
        let projects = screen.placement(PanelId::Projects).unwrap();
        assert_eq!((tasks.x, tasks.y, tasks.w), (0, 1, w), "{w}x{h}");
        let activity = screen.placement(PanelId::Activity).unwrap();
        assert_eq!((projects.x, projects.w), (0, activity.x), "{w}x{h}");
        assert_eq!(activity.x + activity.w, w, "{w}x{h}");
        assert_eq!((activity.y, activity.h), (projects.y, projects.h));
        assert_eq!(projects.y, tasks.y + tasks.h, "{w}x{h}");
        let band: Vec<&Placement> = METRICS
            .iter()
            .map(|id| screen.placement(*id).unwrap())
            .collect();
        let mut x = 0;
        for m in &band {
            assert_eq!(m.y, projects.y + projects.h, "{w}x{h}: {:?}", m.id);
            assert_eq!(m.h, band[0].h, "{w}x{h}: one band, one height");
            assert_eq!(m.x, x, "{w}x{h}: {:?} follows its neighbour", m.id);
            assert!(m.w >= 20, "{w}x{h}: {:?} is {} cells", m.id, m.w);
            x += m.w;
        }
        assert_eq!(x, w, "{w}x{h}: the band covers the width");
    }
}

/// The charts get the rows they read at while the list keeps half of the frame
/// (D318); past that the list grows before anything under it.
#[test]
fn the_list_takes_the_rows_first_and_the_bands_keep_their_floor() {
    let screen = layout(120, 36, &all_panels(), PanelId::Tasks, ANY).unwrap();
    let body = |id| screen.placement(id).unwrap().body().3;
    assert_eq!(body(PanelId::Activity), 8);
    assert_eq!(body(PanelId::Burndown), 6);
    assert_eq!(body(PanelId::Tasks), 16, "the rest is the list's");

    // Where the list's share leaves less than both charts want, the metrics
    // come before the heatmap, and nothing under the list goes below its
    // floor.
    let screen = layout(120, 28, &all_panels(), PanelId::Tasks, ANY).unwrap();
    let body = |id| screen.placement(id).unwrap().body().3;
    assert_eq!(body(PanelId::Burndown), 6);
    assert!((3..8).contains(&body(PanelId::Activity)));
    assert!(body(PanelId::Tasks) + 1 >= 25u16.div_ceil(2));

    // A tall frame gives the metrics more and the list the rest.
    let screen = layout(120, 70, &all_panels(), PanelId::Tasks, ANY).unwrap();
    let body = |id| screen.placement(id).unwrap().body().3;
    assert_eq!(body(PanelId::Burndown), 12);
    assert_eq!(body(PanelId::Tasks), 67 - 3 - 8 - 12);

    // A short list hands the rest down, top to bottom, and what nobody can
    // fill goes back to the list so the bands still end on the closing rule.
    let small: &dyn Fn(PanelId) -> u16 = &|id| match id {
        PanelId::Tasks => 10,
        PanelId::Projects | PanelId::Activity => 2,
        _ => 9,
    };
    let screen = layout(120, 36, &all_panels(), PanelId::Tasks, small).unwrap();
    let body = |id| screen.placement(id).unwrap().body().3;
    assert_eq!(body(PanelId::Projects), 2, "never more than it can fill");
    assert_eq!(body(PanelId::Burndown), 9);
    assert_eq!(body(PanelId::Tasks), 33 - 3 - 10 - 1);
    let band = screen.placement(PanelId::Burndown).unwrap();
    assert_eq!(band.y + band.h, screen.rule_y, "no gap under the band");
}

/// Focusing a band serves it first, up to half the frame, so a number shows
/// what its panel holds without the list vanishing behind it.
#[test]
fn a_focused_band_is_served_first_but_never_past_half_the_frame() {
    let base = layout(120, 36, &all_panels(), PanelId::Tasks, ANY).unwrap();
    for focus in [PanelId::Projects, PanelId::Pulse] {
        let screen = layout(120, 36, &all_panels(), focus, ANY).unwrap();
        let got = screen.placement(focus).unwrap().body().3;
        assert_eq!(got, 33 / 2, "{focus:?} grows to half the budget");
        assert!(
            screen.placement(PanelId::Tasks).unwrap().body().3
                < base.placement(PanelId::Tasks).unwrap().body().3
        );
        assert!(screen.placement(PanelId::Tasks).unwrap().body().3 >= 3);
    }
}

/// Bands that cannot have their floor are dropped from the bottom.
#[test]
fn the_wide_rung_drops_bands_from_the_bottom_rather_than_overflowing() {
    let placed = wide(120, 9, &all_panels(), PanelId::Tasks, ANY);
    let ids: Vec<PanelId> = placed.iter().map(|p| p.id).collect();
    assert_eq!(
        ids,
        vec![PanelId::Tasks, PanelId::Projects, PanelId::Activity],
        "{placed:?}"
    );
    assert!(wide(120, 3, &all_panels(), PanelId::Tasks, ANY).is_empty());
}

/// Configuration decides what exists. A panel absent from `dashboard.panels` is
/// never placed, and removing one must not strand the others.
#[test]
fn a_panel_left_out_of_the_configured_order_is_never_placed() {
    let order = vec![PanelId::Tasks, PanelId::Pulse];
    let screen = layout(120, 40, &order, PanelId::Tasks, ANY).unwrap();
    let ids: Vec<PanelId> = screen.panels.iter().map(|p| p.id).collect();
    assert_eq!(ids, vec![PanelId::Tasks, PanelId::Pulse]);
    let pulse = screen.placement(PanelId::Pulse).unwrap();
    assert_eq!(
        (pulse.x, pulse.w),
        (0, 120),
        "a band of one is the full width"
    );

    let none = layout(80, 24, &[], PanelId::Tasks, ANY).unwrap();
    assert!(none.panels.is_empty(), "nothing configured, nothing placed");
}

/// A taller terminal never shows LESS of any panel, on either rung.
#[test]
fn a_taller_terminal_never_shrinks_a_panel() {
    // Sixty tasks over thirty live projects, the list's own demand and the
    // focused table's; a short list; and panels that take all they get.
    let many: &dyn Fn(PanelId) -> u16 = &|id| match id {
        PanelId::Tasks => 93,
        PanelId::Projects => 37,
        PanelId::Burndown => 12,
        PanelId::Activity => 9,
        PanelId::Pulse => 7,
        _ => 31,
    };
    let few: &dyn Fn(PanelId) -> u16 = &|id| match id {
        PanelId::Tasks => 14,
        PanelId::Projects => 3,
        PanelId::Burndown => 5,
        PanelId::Activity => 2,
        PanelId::Pulse => 7,
        _ => 4,
    };
    for (w, focus, (name, demand)) in [56u16, 80, 96, 120, 200].into_iter().flat_map(|w| {
        all_panels().into_iter().flat_map(move |focus| {
            [("any", ANY), ("many", many), ("few", few)].map(|d| (w, focus, d))
        })
    }) {
        let mut prev: Option<(Rung, std::collections::HashMap<PanelId, u16>)> = None;
        for h in MIN_HEIGHT..=110 {
            let screen = layout(w, h, &all_panels(), focus, demand).unwrap();
            let bodies: std::collections::HashMap<PanelId, u16> =
                screen.panels.iter().map(|p| (p.id, p.body().3)).collect();
            if let Some((rung, was)) = &prev {
                if *rung == screen.rung {
                    for (id, before) in was {
                        let now = bodies.get(id).copied().unwrap_or(0);
                        assert!(
                            now >= *before,
                            "{w}x{h}, {focus:?} focused, {name}: {id:?} {before} -> {now}"
                        );
                    }
                }
            }
            prev = Some((screen.rung, bodies));
        }
    }
}

// ============================================================================
// Mappers
// ============================================================================

#[test]
fn the_status_bar_counts_agree_with_the_panels_below_it() {
    let tasks = task_list(vec![
        with(
            with(task_row(1, "active one"), "status", json!("active")),
            "active_since",
            json!("2026-08-05T11:00:00Z"),
        ),
        with(task_row(2, "blocked one"), "blocked", json!(true)),
        with(
            task_row(3, "overdue one"),
            "due",
            json!("2026-07-01T00:00:00Z"),
        ),
        with(
            with(task_row(4, "done recently"), "status", json!("done")),
            "completed",
            json!("2026-08-04T10:00:00Z"),
        ),
        with(
            with(task_row(5, "done long ago"), "status", json!("done")),
            "completed",
            json!("2026-01-01T10:00:00Z"),
        ),
    ]);
    let d = build_with(tasks, summary(vec![]), project_list(vec![]));

    assert_eq!(d.status.open, 3, "active + blocked + overdue are open");
    assert_eq!(d.status.active, 1);
    // The header used to be counted FROM the DUE and BLOCKED panels so it
    // could not disagree with them. Those panels are gone; the rule is not,
    // and it now binds the header to the rows the one list draws.
    assert_eq!(
        d.status.overdue,
        rows(&d).iter().filter(|t| t.is_overdue(now())).count(),
        "the header may never disagree with the list under it"
    );
    assert_eq!(
        d.status.blocked,
        rows(&d).iter().filter(|t| t.blocked).count(),
        "the header may never disagree with the list under it"
    );
    assert_eq!(d.status.done_week, 1, "only the recent completion counts");
}

/// D131: bucketing by date kept a date-only deadline out of "overdue" on its
/// own day — and kept a deadline WITH a time out of it too, for the rest of
/// that day. A task due at 09:00 must be overdue at noon.
#[test]
fn a_deadline_with_a_time_earlier_today_is_overdue() {
    let tasks = task_list(vec![
        with(
            task_row(1, "due 09:00 today"),
            "due",
            json!("2026-08-05T09:00:00Z"),
        ),
        with(
            task_row(2, "due 17:00 today"),
            "due",
            json!("2026-08-05T17:00:00Z"),
        ),
        with(
            task_row(3, "due today, no time"),
            "due",
            json!("2026-08-05T00:00:00Z"),
        ),
    ]);
    let d = build_with(tasks, summary(vec![]), project_list(vec![]));
    assert_eq!(
        d.status.overdue, 1,
        "only the 09:00 deadline has passed at noon"
    );
    assert_eq!(
        d.tasks.groups.iter().map(|g| g.overdue).sum::<usize>(),
        1,
        "the group headings count the same overdue the header does"
    );
}

/// A date-only `due` normalises to midnight UTC, so a bare instant comparison
/// would call a task due TODAY overdue from one second past midnight. D131
/// counts it as due by the end of its day, here and on every other surface.
#[test]
fn a_task_due_today_at_midnight_is_today_and_not_overdue() {
    let tasks = task_list(vec![
        with(
            task_row(1, "due today"),
            "due",
            json!("2026-08-05T00:00:00Z"),
        ),
        with(
            task_row(2, "due yesterday"),
            "due",
            json!("2026-08-04T00:00:00Z"),
        ),
        with(
            task_row(3, "due tomorrow"),
            "due",
            json!("2026-08-06T00:00:00Z"),
        ),
        with(
            task_row(4, "due in a week"),
            "due",
            json!("2026-08-12T00:00:00Z"),
        ),
        with(
            task_row(5, "due next month"),
            "due",
            json!("2026-09-12T00:00:00Z"),
        ),
    ]);
    let d = build_with(tasks, summary(vec![]), project_list(vec![]));

    // D80 folded the four DUE buckets into a column and a sort, so the rule
    // is asserted where it now lives: what the header calls overdue, and what
    // each group counts as overdue. The horizon went with the buckets — the
    // list holds every open task, and a deadline next month is a row like any
    // other rather than one dropped for being far away.
    assert_eq!(
        d.status.overdue, 1,
        "midnight today is TODAY, not overdue — only yesterday's task is late"
    );
    let overdue: Vec<i64> = d
        .tasks
        .groups
        .iter()
        .flat_map(|g| &g.rows)
        .filter(|t| t.is_overdue(now()))
        .map(|t| t.short_id)
        .collect();
    assert_eq!(overdue, vec![2]);
    assert_eq!(
        d.tasks.total, 5,
        "every open task is in the list, however far off its deadline is"
    );
    assert_eq!(
        d.tasks.groups.iter().map(|g| g.overdue).sum::<usize>(),
        1,
        "the group headings count the same overdue the header does"
    );
}

/// `@working` excludes blocked work, and the dashboard does not inherit the
/// blind spot (D58) — but D80 changed where that shows.
///
/// The split was two panels. It is one list now, so a blocked task is IN it,
/// carrying the marker that says so, and counted in the header. That is a
/// better answer than the panel pair gave: the task the reader is stuck on
/// sits in urgency order among the work it is competing with, instead of in a
/// box below it.
#[test]
fn a_blocked_task_is_in_the_list_marked_rather_than_hidden_from_it() {
    let tasks = task_list(vec![
        with(task_row(1, "ready"), "urgency", json!(5.0)),
        with(
            with(task_row(2, "waiting"), "blocked", json!(true)),
            "urgency",
            json!(9.0),
        ),
        with(task_row(3, "backlog item"), "status", json!("backlog")),
    ]);
    let d = build_with(tasks, summary(vec![]), project_list(vec![]));

    let ids: Vec<i64> = d
        .tasks
        .groups
        .iter()
        .flat_map(|g| &g.rows)
        .map(|t| t.short_id)
        .collect();
    assert!(
        ids.contains(&2),
        "the blocked task is in the list, not hidden from it: {ids:?}"
    );
    assert_eq!(
        ids.iter().filter(|i| **i == 2).count(),
        1,
        "and it is in it ONCE — being drawn twice is what the fold fixed"
    );
    assert_eq!(d.status.blocked, 1, "the header counts it");
    assert!(
        d.tasks
            .groups
            .iter()
            .flat_map(|g| &g.rows)
            .find(|t| t.short_id == 2)
            .is_some_and(|t| t.blocked),
        "and the row carries the flag the marker is drawn from"
    );
}

/// The running row's clock is THIS run's: `now` less `active_since`, and
/// nothing from the stored total (D312, #71).
///
/// It used to be `tracked`, which since D166 already includes the open
/// interval, so it said how long the task had taken in all, not how long the
/// reader has been at it now. A first run started at 11:00 read the same as a
/// task with days banked. The total is still on the row for the panels that
/// sum it.
#[test]
fn the_running_row_counts_this_run_not_the_tracked_total() {
    use crate::tui::task_row::Edge;
    let d = build_with(
        task_list(vec![task_row(1, "idle")]),
        summary(vec![]),
        project_list(vec![]),
    );
    assert!(
        rows(&d)
            .iter()
            .all(|t| !matches!(t.row.edge(), Edge::Running(_))),
        "no timer, no clock on any row"
    );

    let tasks = task_list(vec![with(
        with(
            with(task_row(1, "running"), "status", json!("active")),
            "active_since",
            json!("2026-08-05T11:00:00Z"),
        ),
        // D166: the engine's `tracked` carries the hour since 11:00 on top of
        // the 30m banked before it; the clock reads the hour alone.
        "tracked",
        json!("PT1H30M"),
    )]);
    let d = build_with(tasks, summary(vec![]), project_list(vec![]));
    let running: Vec<&Edge> = rows(&d).iter().map(|t| t.row.edge()).collect();
    assert_eq!(running, vec![&Edge::Running(3600)]);
    assert_eq!(rows(&d)[0].tracked_secs, 1800 + 3600, "the total is kept");
}

/// Estimates are stored verbatim-normalised, not canonicalised, so the one
/// checked reader is the only thing that gets them right.
#[test]
fn estimates_go_through_the_shared_duration_reader() {
    for (iso, want) in [("PT3H", 10_800), ("PT90M", 5_400), ("P2D", 172_800)] {
        let tasks = task_list(vec![with(task_row(1, "estimated"), "estimate", json!(iso))]);
        let d = build_with(tasks, summary(vec![]), project_list(vec![]));
        assert_eq!(
            rows(&d)[0].estimate_secs,
            Some(want),
            "{iso} must parse through the shared reader"
        );
    }
}

/// An unrecognised status is passed through by the engine beside a flag rather
/// than refused, so a closed enum here would drop a row the store is showing
/// everyone else.
#[test]
fn an_unrecognised_status_is_carried_rather_than_dropped() {
    let tasks = task_list(vec![with(
        task_row(1, "from the future"),
        "status",
        json!("quantum"),
    )]);
    let d = build_with(tasks, summary(vec![]), project_list(vec![]));
    assert_eq!(rows(&d).len(), 1, "the row must survive the mapping");
    assert_eq!(rows(&d)[0].status, Status::Other("quantum".into()));
    assert!(
        rows(&d)[0].status.is_open(),
        "an unknown status counts as open, as it does everywhere else"
    );
}

/// D19, one surface over: a ratatui cell is written to the terminal verbatim, so
/// a title from `store.import` or an MCP write tool must be sanitised at
/// construction — not at draw time, where eight panels would each have to
/// remember.
#[test]
fn a_row_sanitises_the_untrusted_text_it_is_built_from() {
    let hostile = "evil\u{1b}]0;pwned\u{7}title";
    let tasks = task_list(vec![with(
        with(task_row(1, hostile), "project", json!("proj\u{1b}[31m")),
        "tags",
        json!(["tag\u{7}bell"]),
    )]);
    let d = build_with(tasks, summary(vec![]), project_list(vec![]));
    let binding = rows(&d);
    let row = binding[0];
    assert!(
        !row.title().contains('\u{1b}') && !row.title().contains('\u{7}'),
        "the title still carries control bytes: {:?}",
        row.title()
    );
    assert!(
        !row.project().unwrap().contains('\u{1b}'),
        "the project name still carries control bytes"
    );
    // Tags are deliberately not carried by the model — no panel draws them, and
    // a field the model holds without showing is a field nobody sanitises on
    // the day someone starts showing it.
}

// ============================================================================
// The projects/tokens join
// ============================================================================

/// A project with no tasks has no summary group at all. It still gets a row —
/// an empty project that vanished from the panel would read as deleted.
#[test]
fn a_project_with_no_tasks_still_gets_a_row() {
    let d = build_with(
        task_list(vec![]),
        summary(vec![]),
        project_list(vec![project("empty", true, false)]),
    );
    let row = d
        .projects
        .rows
        .iter()
        .find(|r| r.name() == Some("empty"))
        .expect("an empty project keeps its row");
    assert_eq!(row.open, 0);
    assert!(row.is_default);
}

/// An archived project that still holds tasks does get a summary group, so it
/// must be shown — flagged, and after the live ones.
#[test]
fn an_archived_project_that_still_holds_tasks_is_shown_last() {
    let tasks = task_list(vec![
        with(task_row(1, "live work"), "project", json!("live")),
        with(task_row(2, "old work"), "project", json!("retired")),
    ]);
    let d = build_with(
        tasks,
        summary(vec![
            group("live", "PT0S", "PT0S", [0; 4]),
            group("retired", "PT0S", "PT0S", [0; 4]),
        ]),
        project_list(vec![
            project("live", true, false),
            project("retired", false, true),
        ]),
    );
    let names: Vec<Option<&str>> = d.projects.rows.iter().map(|r| r.name()).collect();
    assert_eq!(
        names,
        vec![Some("live"), Some("retired")],
        "archived projects sort after live ones"
    );
    assert!(d.projects.rows[1].archived);
}

/// `report.summary`'s `count` excludes cancelled work (D24) while the snapshot
/// does not. The panel counts from the SNAPSHOT, so a PROJECTS row can never
/// disagree with NEXT UP about the same project.
#[test]
fn the_project_open_count_comes_from_the_snapshot_not_from_the_summary() {
    let tasks = task_list(vec![
        with(task_row(1, "open"), "project", json!("work")),
        with(
            with(task_row(2, "cancelled"), "status", json!("cancelled")),
            "project",
            json!("work"),
        ),
    ]);
    // The summary says count:1 — D24 dropped the cancelled row.
    let d = build_with(
        tasks,
        summary(vec![group("work", "PT1H", "PT30M", [0; 4])]),
        project_list(vec![project("work", true, false)]),
    );
    let row = &d.projects.rows[0];
    assert_eq!(row.open, 1, "one open task, counted from the snapshot");
    assert_eq!(row.est_secs, 3600, "durations still come from the summary");
    assert_eq!(row.tracked_secs, 1800);
}

/// `(none)` is how the summary spells the project-less bucket — and it is also
/// a name a user can really create. The real project wins the key.
#[test]
fn the_none_bucket_maps_to_no_project_unless_a_real_project_is_named_that() {
    let d = build_with(
        task_list(vec![with(task_row(1, "loose"), "project", Value::Null)]),
        summary(vec![group("(none)", "PT0S", "PT0S", [0; 4])]),
        project_list(vec![]),
    );
    assert!(
        d.projects.rows.iter().any(|r| r.name().is_none()),
        "with no real `(none)` project the bucket is the project-less one"
    );

    let d = build_with(
        task_list(vec![with(task_row(1, "odd"), "project", json!("(none)"))]),
        summary(vec![group("(none)", "PT0S", "PT0S", [0; 4])]),
        project_list(vec![project("(none)", false, false)]),
    );
    assert!(
        d.projects.rows.iter().any(|r| r.name() == Some("(none)")),
        "a real project named `(none)` keeps its own identity"
    );
}

/// The four buckets stay apart, in the fixed D48 order, and are never summed
/// into one number — `tokens_total` was removed on purpose (D50).
#[test]
fn the_four_token_buckets_stay_in_order_and_are_never_blended() {
    let d = build_with(
        task_list(vec![with(task_row(1, "spendy"), "project", json!("work"))]),
        summary(vec![group("work", "PT0S", "PT0S", [900, 80, 7, 5])]),
        project_list(vec![project("work", true, false)]),
    );
    assert_eq!(d.tokens.rows.len(), 1);
    assert_eq!(
        d.tokens.rows[0].buckets,
        [900, 80, 7, 5],
        "cacheR, cacheW, in, out — the D48 order"
    );
    assert_eq!(d.tokens.totals, [900, 80, 7, 5]);
}

/// A project that spent nothing is not a row in TOKENS. A list of zeroes is
/// noise on a panel whose whole job is to say where the spend went.
#[test]
fn a_project_that_spent_no_tokens_is_left_out_of_the_tokens_panel() {
    let d = build_with(
        task_list(vec![
            with(task_row(1, "spendy"), "project", json!("work")),
            with(task_row(2, "free"), "project", json!("side")),
        ]),
        summary(vec![
            group("work", "PT0S", "PT0S", [10, 0, 0, 0]),
            group("side", "PT0S", "PT0S", [0, 0, 0, 0]),
        ]),
        project_list(vec![
            project("work", true, false),
            project("side", false, false),
        ]),
    );
    let names: Vec<Option<&str>> = d.tokens.rows.iter().map(|r| r.name()).collect();
    assert_eq!(names, vec![Some("work")]);
    assert_eq!(
        d.projects.rows.len(),
        2,
        "but both projects keep their PROJECTS row"
    );
}

/// #217: `report.summary` carries the group's WORST confidence (D50's trust
/// hierarchy) in `tokens_confidence` whenever a token metric was requested,
/// but the dashboard model dropped it on the floor when joining a group into
/// a `TokenRow` — `tasqx --json dashboard | grep -c confidence` found zero
/// hits even against a store the daemon had flagged low-confidence.
#[test]
fn a_token_rows_confidence_survives_the_summary_join() {
    let mut low = group("work", "PT0S", "PT0S", [900, 80, 7, 5]);
    low["tokens_confidence"] = json!("low");
    let d = build_with(
        task_list(vec![with(task_row(1, "spendy"), "project", json!("work"))]),
        summary(vec![low]),
        project_list(vec![project("work", true, false)]),
    );
    assert_eq!(
        d.tokens.rows[0].confidence(),
        Some("low"),
        "the group's low confidence never reached the TokenRow"
    );
}

/// A group with no `tokens_confidence` field (no token metric requested, or a
/// store with nothing to measure) must not fabricate one.
#[test]
fn a_token_row_with_no_confidence_field_reports_none() {
    let d = build_with(
        task_list(vec![with(task_row(1, "spendy"), "project", json!("work"))]),
        summary(vec![group("work", "PT0S", "PT0S", [900, 80, 7, 5])]),
        project_list(vec![project("work", true, false)]),
    );
    assert_eq!(d.tokens.rows[0].confidence(), None);
}

/// The event page coming back full means the window may be incomplete, and the
/// panel has to be able to say so rather than drawing a confident wrong line.
#[test]
fn a_full_event_page_marks_the_burndown_as_truncated() {
    let events = json!({ "count": 100, "events": [] });
    let d = build(
        Sources {
            tasks: &task_list(vec![]),
            summary: &summary(vec![]),
            projects: &project_list(vec![]),
            events: &events,
            event_limit: 100,
            days: 7,
        },
        now(),
        today(),
    );
    assert!(
        d.burndown.truncated,
        "count == limit means possibly clipped"
    );

    let events = json!({ "count": 12, "events": [] });
    let d = build(
        Sources {
            tasks: &task_list(vec![]),
            summary: &summary(vec![]),
            projects: &project_list(vec![]),
            events: &events,
            event_limit: 100,
            days: 7,
        },
        now(),
        today(),
    );
    assert!(!d.burndown.truncated);
}

/// The cycle time is a MEDIAN, and the difference is not cosmetic.
///
/// One task that sat open for a year drags a mean into uselessness, and this
/// figure is read to answer "how long does this usually take". A fixture with
/// nine one-day tasks and one four-hundred-day one has a median of 1 and a mean
/// of about 41 — no reader would accept either number as a description of the
/// other.
#[test]
fn the_cycle_time_is_a_median_so_one_ancient_task_cannot_move_it() {
    let mut rows = Vec::new();
    for i in 1..=9i64 {
        rows.push(with(
            with(
                with(task_row(i, "quick"), "status", json!("done")),
                "created",
                json!("2026-08-03T12:00:00Z"),
            ),
            "completed",
            json!("2026-08-04T12:00:00Z"),
        ));
    }
    rows.push(with(
        with(
            with(task_row(10, "ancient"), "status", json!("done")),
            "created",
            json!("2025-07-01T12:00:00Z"),
        ),
        "completed",
        json!("2026-08-04T12:00:00Z"),
    ));
    let d = build_with(task_list(rows), summary(vec![]), project_list(vec![]));
    let cycle = d.pulse.cycle_days.expect("ten finished tasks have a cycle");
    assert!(
        (cycle - 1.0).abs() < 0.01,
        "the median of nine 1-day tasks and one 400-day one is 1, got {cycle}"
    );
}

/// EFFORT sums the estimate over OPEN rows, not over the store.
///
/// `report.summary`'s `est_total` is scoped by D24, which counts finished work
/// — so it answers "how much was ever estimated". This panel asks "how much is
/// left", and the two differ by everything already done. Taking the summary's
/// number would have been one line shorter and a different question.
#[test]
fn effort_counts_the_estimate_left_not_the_estimate_ever() {
    let d = build_with(
        task_list(vec![
            with(task_row(1, "open"), "estimate", json!("PT2H")),
            with(
                with(task_row(2, "finished"), "estimate", json!("PT10H")),
                "status",
                json!("done"),
            ),
        ]),
        summary(vec![group("work", "PT12H", "PT0S", [0, 0, 0, 0])]),
        project_list(vec![project("work", true, false)]),
    );
    assert_eq!(
        d.effort.est_open_secs, 7200,
        "only the open task's two hours are left to do"
    );
    assert!(
        d.effort.by_project.iter().all(|(_, est, _)| *est == 7200),
        "the finished task's ten hours must not reach the per-project rows: {:?}",
        d.effort.by_project
    );
}

/// The `touched` order is deliberately unfiltered by status: a task finished
/// four minutes ago is exactly what "where was I" means.
///
/// RECENT was a panel for this and D80 folded it into the sort. What must NOT
/// fold with it is the unfiltered part — a `touched` list of open work only
/// would answer a different question from the one the panel answered.
#[test]
fn the_touched_order_is_newest_first_and_keeps_finished_work() {
    let tasks = task_list(vec![
        with(
            task_row(1, "old"),
            "modified",
            json!("2026-08-01T09:00:00Z"),
        ),
        with(
            with(task_row(2, "just done"), "status", json!("done")),
            "modified",
            json!("2026-08-05T11:56:00Z"),
        ),
        with(
            task_row(3, "middle"),
            "modified",
            json!("2026-08-03T09:00:00Z"),
        ),
    ]);
    let d = build_sorted_with(tasks, summary(vec![]), project_list(vec![]), Sort::Touched);
    let touched = &d.tasks;
    let ids: Vec<i64> = touched
        .groups
        .iter()
        .flat_map(|g| &g.rows)
        .map(|t| t.short_id)
        .collect();
    assert_eq!(ids, vec![2, 3, 1], "newest `modified` first");
    assert_eq!(
        touched.groups[0].rows[0].status,
        Status::Done,
        "finished work belongs here"
    );
    assert_eq!(
        touched.groups.len(),
        1,
        "`touched` is a question about the store, so it is not grouped by project"
    );
}

/// The list asks for a row per task, a heading per group and the selected
/// row's room (D312), and no more.
///
/// This replaced a test about the idle NOW card asking for one row rather than
/// three. The card is gone; the rule it stood for is the same one — a panel
/// asks for what it can fill, and an empty screen must not open with blank
/// lines under a heading.
#[test]
fn the_list_asks_for_its_rows_plus_its_headings() {
    let empty = build_with(
        task_list(vec![]),
        summary(vec![]),
        project_list(vec![project("a", true, false)]),
    );
    assert_eq!(
        demand(&empty, PanelId::Tasks, false),
        1,
        "an empty list asks for the one line it draws"
    );

    let full = build_with(
        task_list(vec![
            with(task_row(1, "one"), "project", json!("a")),
            with(task_row(2, "two"), "project", json!("a")),
            with(task_row(3, "three"), "project", json!("b")),
        ]),
        summary(vec![group("a", "PT1H", "PT0S", [0, 0, 0, 0])]),
        project_list(vec![project("a", true, false), project("b", false, false)]),
    );
    assert_eq!(
        demand(&full, PanelId::Tasks, false) as usize,
        full.tasks.total + full.tasks.groups.len() + SELECTED_ROOM,
        "three tasks in two groups is three rows, two headings and the selection's room"
    );
}

/// #209: one bucket at `i64::MAX` blows `TokenRow::total`'s `sum()` past
/// `i64::MAX`, which wraps to a large NEGATIVE number in release and panics
/// under debug's overflow checks — either way sorting the biggest spender to
/// the BOTTOM of the one panel that exists to surface it, or worse.
#[test]
fn a_token_rows_total_saturates_instead_of_wrapping_negative() {
    let dash = build_with(
        task_list(vec![task_row(1, "a task")]),
        summary(vec![
            group("honest", "PT0S", "PT0S", [100, 100, 100, 100]),
            group("tokentest", "PT0S", "PT0S", [0, 0, i64::MAX, 1]),
        ]),
        project_list(vec![
            project("honest", false, false),
            project("tokentest", false, false),
        ]),
    );
    let rows = &dash.tokens.rows;
    let biggest = rows
        .iter()
        .find(|r| r.name() == Some("tokentest"))
        .expect("the overflowing project must still get a row");
    assert!(
        biggest.total() > 0,
        "an overflowed total must saturate positive, not wrap negative: {}",
        biggest.total()
    );
    assert_eq!(
        rows[0].name(),
        Some("tokentest"),
        "the biggest spender must sort FIRST, not last behind a negative wraparound"
    );
}

/// EFFORT's rows stand in the order of the estimate they show, so the projects
/// behind the total come before those with only time tracked.
#[test]
fn effort_ranks_its_rows_by_the_estimate_it_shows() {
    let row = |n: i64, project: &str, est: Option<&str>, tracked: &str| {
        let mut t = with(task_row(n, project), "project", json!(project));
        t["estimate"] = json!(est);
        t["tracked"] = json!(tracked);
        t
    };
    let tasks = vec![
        row(1, "a", None, "PT8H"),
        row(2, "b", None, "PT9H"),
        row(3, "small", Some("PT1H"), "PT0S"),
        row(4, "big", Some("PT2H"), "PT0S"),
    ];
    let d = build_with(task_list(tasks), summary(vec![]), project_list(vec![]));
    let names: Vec<&str> = d
        .effort
        .by_project
        .iter()
        .map(|(n, _, _)| n.as_deref().unwrap())
        .collect();
    assert_eq!(names, ["big", "small", "b", "a"]);
}
