//! The layout: rungs, floors, and that a taller terminal never shrinks a panel.

use serde_json::json;

use super::{
    all_panels, build_with, group, project, project_list, summary, task_list, task_row, with,
};
use crate::tui::dashboard::model::demand::{demand, SELECTED_ROOM};
use crate::tui::dashboard::model::layout::{layout, wide, METRICS};
use crate::tui::dashboard::model::panel_id::PanelId;
use crate::tui::dashboard::model::screen::{rung_for, Placement, Rung, MIN_HEIGHT};

/// Unbounded demand: these tests assert about GEOMETRY, so every panel is
/// treated as having more content than any terminal could hold. The
/// content-aware ceiling has its own tests — mixing the two here would make a
/// pure-arithmetic assertion depend on a fixture's task count.
const ANY: &dyn Fn(PanelId) -> u16 = &|_| u16::MAX;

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
