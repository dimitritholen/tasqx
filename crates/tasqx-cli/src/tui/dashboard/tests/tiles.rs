//! D318: PULSE's tiles, and the facts it falls back to.

use jiff::civil::date;
use model::Sources;
use serde_json::json;

use super::{
    all_panels, body_lines, caps, chart_body, chart_store, dash, draw_at, rows_of, strings,
};
use crate::render;
use crate::tui::dashboard::model::{self, Dashboard, PanelId};
use crate::tui::dashboard::{panels, App};

/// PULSE at the narrowest a metric column gets keeps every figure and the
/// trend whole, and no line runs past the panel.
#[test]
fn pulse_keeps_its_figures_and_trend_at_every_width() {
    let mut d = dash();
    d.pulse = model::Pulse {
        done: [3, 6, 13],
        cycle_days: Some(10.0),
        cycle_days_recent: Some(15.5),
        oldest: Some((58, 38)),
        untouched: 8,
        churn: -1,
        done_before: Some(5),
        done_days: vec![Some(0), Some(3)],
        open_days: vec![Some(4), Some(3)],
        cycle_by_pair: vec![None, Some(15.5)],
        cycle_earlier: true,
    };
    for w in 20..=60u16 {
        let lines = body_lines(
            PanelId::Pulse,
            &d,
            w,
            7,
            panels::Cursor {
                row: 0,
                shown: false,
            },
        );
        let text = lines.join("\n");
        // The trend is a word where there is room and an arrow where not.
        assert!(
            text.contains("slower") || text.contains("16d ↑"),
            "at {w}:\n{text}"
        );
        for l in &lines {
            assert!(
                render::width(l) <= w as usize,
                "at {w} a line runs past the panel: {l:?}"
            );
        }
        for want in ["DONE", "OPEN", "CYCLE", "6", "13", "16d", "#58", "38d"] {
            assert!(text.contains(want), "at {w} PULSE lost {want:?}:\n{text}");
        }
    }
}

/// A tile's bars are the days its number counts: they add up to it, on a
/// completion from the edge of the week too.
#[test]
fn a_tiles_bars_add_up_to_its_number() {
    // Seven days ago at this hour is inside 168 hours and outside the seven
    // days on the calendar.
    for ages in [vec![7], vec![0, 6, 7, 13, 14], vec![0, 0, 3]] {
        for days in [7, 14, 30] {
            let d = chart_store(&ages, 3, 60, days);
            let bars: u32 = d.pulse.done_days.iter().rev().take(7).flatten().sum();
            assert_eq!(d.pulse.done[0], bars as usize, "{ages:?} over {days}");
            let json = d.status.done_week;
            let rolling = ages.iter().filter(|a| **a <= 7).count();
            assert_eq!(json, rolling, "the JSON's own week is untouched");
            // The header stands over the tile and says the same number.
            let a = App::new(d.clone(), all_panels(), days, true);
            let buf = draw_at(&a, 120, 36, &caps());
            let header = &rows_of(&buf)[0];
            let want = format!(" {bars} done/week");
            assert!(header.contains(&want), "{ages:?}: {header}");
        }
    }
}

/// The history the cycle time is compared with is every finished task, not
/// the year the heatmap keeps, and a fortnight with nothing finished has no
/// median.
#[test]
fn the_cycle_tile_compares_with_every_finished_task() {
    let pulse = |ages: &[i64]| {
        let d = chart_store(ages, 1, 500, 7);
        strings(&chart_body(
            PanelId::Pulse,
            &d,
            (110, 7),
            "slate",
            &caps(),
            true,
        ))
        .join("\n")
    };
    let old = pulse(&[0, 400]);
    assert!(
        old.contains("was 1.0d") && !old.contains("first weeks"),
        "{old}"
    );
    let none = pulse(&[20, 30]);
    assert!(none.contains("- none in 14d"), "{none}");
    let first = pulse(&[0, 3]);
    assert!(first.contains("1.0d first weeks"), "{first}");
}

/// The cycle tile's bars are the fourteen days its figure is over, in pairs:
/// today and yesterday last, the thirteenth day back in the first, and the
/// fourteenth in neither.
#[test]
fn the_cycle_tiles_pairs_are_the_days_of_its_median() {
    let now: jiff::Timestamp = "2026-08-05T12:00:00Z".parse().unwrap();
    let ago = |d: i64| (now - jiff::SignedDuration::from_hours(24 * d)).to_string();
    let tasks: Vec<_> = [(0, 1), (1, 3), (13, 9), (14, 30)]
        .iter()
        .enumerate()
        .map(|(n, (age, took))| {
            json!({ "id": format!("019fd213-0000-7000-8000-{n:012}"), "short_id": n + 1,
                    "title": "t", "status": "done", "project": "harbor",
                    "created": ago(age + took), "completed": ago(*age),
                    "modified": ago(*age), "tags": [], "tracked": "PT0S", "urgency": 0.0 })
        })
        .collect();
    let d = model::build(
        Sources {
            tasks: &json!({ "count": 4, "tasks": tasks }),
            summary: &json!({ "groups": [] }),
            projects: &json!({ "count": 0, "projects": [] }),
            events: &json!({ "count": 0, "events": [] }),
            event_limit: 100,
            days: 7,
        },
        now,
        date(2026, 8, 5),
    );
    assert_eq!(d.pulse.cycle_days_recent, Some(3.0));
    assert_eq!(
        d.pulse.cycle_by_pair,
        [Some(9.0), None, None, None, None, None, Some(2.0)]
    );
}

/// Something becoming overdue adds a word at the end of its row and moves
/// nothing, and no separator stands without the fact it separates.
#[test]
fn an_overdue_task_moves_no_bar_and_no_count() {
    let mut d = chart_store(&[], 60, 40, 7);
    d.projects.rows[0].open = 26;
    let rows = |d: &Dashboard, w| {
        strings(&chart_body(
            PanelId::Projects,
            d,
            (w, 9),
            "slate",
            &caps(),
            true,
        ))
    };
    for w in 24..=130u16 {
        let before = rows(&d, w);
        let mut late = d.clone();
        late.projects.rows[0].overdue = 1;
        let after = rows(&late, w);
        for (a, b) in before.iter().zip(&after) {
            let upto = |r: &str| {
                let at = r.find(" open").unwrap();
                r[..at].to_string()
            };
            assert_eq!(upto(a), upto(b), "{w}");
            assert!(!a.contains('·') && !b.contains('·'), "{w}: {a}\n{b}");
        }
        assert!(w < 40 || after[0].contains("1 overdue"), "{w}: {after:#?}");
    }
}

/// Growth reads against zero: a backlog that went from 40 to 44 is a full
/// block, not a climb from nothing.
#[test]
fn the_open_tiles_days_stand_on_zero() {
    let mut d = chart_store(&[], 44, 60, 7);
    d.pulse.open_days = [40, 41, 42, 43, 44, 44, 44].map(Some).to_vec();
    let rows = strings(&chart_body(
        PanelId::Pulse,
        &d,
        (60, 7),
        "slate",
        &caps(),
        true,
    ));
    let open = rows[2].split('│').nth(1).unwrap().trim().to_string();
    assert!(
        open.chars().all(|c| matches!(c, '▇' | '█')),
        "{open:?} of {rows:#?}"
    );
}
