//! The rail and the gauge.

use super::*;
use jiff::Timestamp;
use serde_json::{json, Value};

use crate::render::table::cols::TaskCols;
use crate::render::table::list::task_table;
use crate::render::table::test_support::{gauge_of, header_of, rows_of};
use crate::render::test_support::*;
use crate::theme;
use crate::theme::{Caps, Ctx};

#[test]
fn task_table_neutralizes_escape_in_title() {
    let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN);
    let result = json!({
        "tasks": [{
            "short_id": 1, "urgency": 5.0, "priority": "M",
            "title": "hi\x1b[31mRED\x1b[0m", "project": "p",
            "due": "", "tags": ["\x1b[5mblink"], "status": "pending"
        }],
        "count": 1
    });
    let out = task_table(&ctx, &result, crate::clock::now());
    assert!(
        !out.contains('\x1b'),
        "raw escape reached the terminal: {out:?}"
    );
}

/// #228.16: the table used to print a tag bare (`cardtag`), the one
/// spelling `list`'s own filter grammar reads as a title word (`cardtag`
/// matches titles, D210) — copying what the tool just printed into the tool's own
/// query language was an error. `+tag` is what `tag.add`/`modify` already
/// echo and the only spelling the filter parses.
#[test]
fn the_table_renders_tags_in_the_spelling_the_filter_accepts() {
    let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN);
    let tasks = vec![json!({ "short_id": 1, "urgency": 5.0, "priority": "M",
                                  "title": "t", "project": "", "due": "",
                                  "tags": ["cardtag"], "status": "pending" })];
    let out = task_table(
        &ctx,
        &json!({ "tasks": tasks, "count": 1 }),
        crate::clock::now(),
    );
    assert!(
        out.contains("+cardtag"),
        "the TAGS column must render `+cardtag`, not bare `cardtag`: {out:?}"
    );
}

/// The running task and the blocked one are marked in the left rail, and
/// the rail survives the terminal that drops every other optional column.
///
/// Audit finding #147: nothing in `tasqx list` marked the one running
/// timer — the single piece of state a work block depends on. `STATUS` did
/// carry it, to the RIGHT of a title that can run 72 cells, and
/// `TaskCols::fit` drops that column outright on a narrow terminal. So the
/// assertion is made at 40 cells: a rail that only shows up when there is
/// room for it is the bug moving the glyph was meant to fix.
#[test]
fn the_rail_marks_the_running_and_the_blocked_row_at_any_width() {
    let mut ctx = Ctx::new(theme::default_theme(), Caps::PLAIN);
    ctx.cols = 40;
    let result = json!({ "tasks": [
            { "short_id": 1, "urgency": 9.0, "priority": "H", "title": "running one",
              "project": "work", "due": "", "tags": [], "status": "active" },
            { "short_id": 2, "urgency": 8.0, "priority": "H", "title": "stuck one",
              "project": "work", "due": "", "tags": [], "status": "pending", "blocked": true },
            { "short_id": 3, "urgency": 7.0, "priority": "M", "title": "ordinary one",
              "project": "work", "due": "", "tags": [], "status": "pending" },
        ], "count": 3 });
    let out = task_table(&ctx, &result, crate::clock::now());
    let rows: Vec<&str> = rows_of(&out).take(3).collect();
    assert!(rows[0].starts_with('*'), "no timer glyph: {:?}", rows[0]);
    assert!(rows[1].starts_with('B'), "no blocked glyph: {:?}", rows[1]);
    assert!(
        rows[2].starts_with("  "),
        "an ordinary row grew a rail: {:?}",
        rows[2]
    );
}

/// The gauge separates the scores a reader is actually ranking.
///
/// The first mock drew whole cells only, and 17.9 and 15.8 against a top of
/// 17.9 both came out `▄▄▄▄`, the two rows a reader compared hardest drawn
/// identically. Three steps inside each cell is what fixed it. Under D119's
/// absolute scale both of those now saturate, on purpose, so the pairs that
/// matter are the landmarks below the top: no priority, L, M and H alone,
/// an H task ten days from its deadline, and overdue. Each must draw its
/// own mark. A step is one urgency point, so the age term's hundredths are
/// not asked to show.
#[test]
fn the_urgency_gauge_separates_the_scores_the_reader_is_ranking() {
    let marks: Vec<(String, String)> = [0.0, 1.8, 3.9, 6.0, 9.0, 12.0]
        .iter()
        .map(|&u| urgency_meter(urgency_scale(u)))
        .collect();
    for (i, a) in marks.iter().enumerate() {
        for b in &marks[i + 1..] {
            assert_ne!(a, b, "two landmarks draw the same gauge: {marks:?}");
        }
    }
}

/// More urgency is never less ink.
///
/// The first fix for the resolution problem drew the remainder as a TALLER
/// glyph than the bar's own `▄`, which made a nearly-empty gauge (`▇▁▁▁` at
/// 22% of the range) the heaviest mark in a column whose hottest row was a
/// flat `▄▄▄▄`. That is the ranking inverted, and it is invisible to any
/// assertion about the value — so this one weighs the glyphs.
#[test]
fn the_gauge_never_draws_more_ink_for_less_urgency() {
    let mass = |ramp: f64| -> usize {
        let (bar, track) = urgency_meter(ramp);
        format!("{bar}{track}")
            .chars()
            .map(|c| match c {
                '▁' => 1,
                '▂' => 2,
                '▃' => 3,
                '▄' => 4,
                other => panic!("unexpected gauge glyph {other:?}"),
            })
            .sum()
    };
    let mut last = 0;
    for step in 0..=100 {
        let here = mass(f64::from(step) / 100.0);
        assert!(
            here >= last,
            "the gauge got lighter going up the scale at {step}%: {here} after {last}"
        );
        last = here;
    }
    assert_eq!(mass(0.0), 4, "an empty gauge is a bare track");
    assert_eq!(mass(1.0), 16, "a full gauge is four full cells");
}

/// D119: a task's gauge and colour are a property of the TASK, not of the
/// other rows on screen.
///
/// The denominator used to be the hottest visible row, so one overdue task
/// at 18.5 flattened every other gauge on a real store, and a filtered view
/// gave its top row a full bar in the danger colour whatever that row held.
/// On a project with nothing pressing that meant done tasks were painted
/// in `danger`. Compared painted, colour included, so a scale that moved
/// only the colour would fail here too.
#[test]
fn the_same_task_draws_the_same_urgency_cell_whatever_else_is_on_screen() {
    let ctx = Ctx::new(
        theme::default_theme(),
        Caps {
            depth: theme::ColorDepth::Truecolor,
            ansi: true,
            unicode: true,
        },
    );
    let row = |id: i64, title: &str, urgency: f64| {
        let mut t = task_json(id, title, "work", "", &[]);
        t["urgency"] = json!(urgency);
        t
    };
    let subject = "the task under test";
    let alone = json!({ "tasks": [row(1, subject, 6.0)], "count": 1 });
    let beside = json!({ "tasks": [
            row(2, "an outlier elsewhere", 9.9), row(1, subject, 6.0),
        ], "count": 2 });
    let cell = |r: &Value| {
        let out = task_table(&ctx, r, crate::clock::now());
        let line = out.lines().find(|l| l.contains(subject)).unwrap();
        line.split(subject).next().unwrap().to_string()
    };
    assert_eq!(
        cell(&alone),
        cell(&beside),
        "a hotter row elsewhere on screen changed this task's urgency cell"
    );
}

/// D119: a full gauge means "as urgent as an overdue task". The scale is
/// the due term's saturation, read from core, so it cannot drift from the
/// formula it describes.
///
/// Scored through `urgency::score_at` rather than written as literals, so
/// a change to the formula moves both sides of this test together. What H
/// priority alone earns is half of that, and draws half a gauge. That half
/// is also where the built-in ramp's middle band begins, so if the formula
/// stops making H exactly half the due weight, this fails, and D119's
/// "warn starts at H alone" needs revisiting rather than this assertion.
#[test]
fn a_full_gauge_means_as_urgent_as_an_overdue_task() {
    use tasqx_core::types::Priority;
    use tasqx_core::urgency::score_at;

    let mut ctx = Ctx::new(theme::default_theme(), Caps::PLAIN);
    ctx.caps.unicode = true;
    let now: Timestamp = "2026-09-11T12:00:00Z".parse().unwrap();
    let created = "2026-09-11T12:00:00Z";
    let gauge = |urgency: f64| {
        let mut t = task_json(1, "subject", "work", "", &[]);
        t["urgency"] = json!(urgency);
        gauge_of(
            &task_table(&ctx, &json!({ "tasks": [t], "count": 1 }), now),
            "subject",
        )
    };

    let overdue = score_at(None, Some("2026-09-01T00:00:00Z"), created, now);
    let h_alone = score_at(Some(Priority::H), None, created, now);
    assert_eq!(gauge(overdue), "▄▄▄▄", "overdue at {overdue}");
    assert_eq!(gauge(h_alone), "▄▄▁▁", "H priority alone at {h_alone}");
    assert_ne!(
        gauge(overdue - 0.5),
        "▄▄▄▄",
        "the gauge fills before the task is as urgent as an overdue one"
    );
}

/// No glyph set degrades honestly here, so a terminal without Unicode gets
/// the figure and no gauge — and the column narrows by exactly what the
/// gauge would have cost, rather than leaving five cells of nothing.
#[test]
fn a_terminal_without_unicode_gets_no_gauge_and_the_cells_back() {
    let result = json!({ "tasks": [
            task_json(1, "a long enough title to notice", "work", "", &["t"]),
        ], "count": 1 });
    let plain = task_table(
        &Ctx::new(theme::default_theme(), Caps::PLAIN),
        &result,
        crate::clock::now(),
    );
    assert!(
        !plain.contains('▄') && !plain.contains('▁'),
        "block glyphs on a terminal that cannot draw them: {plain:?}"
    );

    let mut uni = Ctx::new(theme::default_theme(), Caps::PLAIN);
    uni.caps.unicode = true;
    let drawn = task_table(&uni, &result, crate::clock::now());
    assert!(drawn.contains('▄'), "no gauge with Unicode: {drawn:?}");
    assert_eq!(
        cells(header_of(&drawn)) - cells(header_of(&plain)),
        TaskCols::METER,
        "the gauge's cells were not handed back:\n{plain}\n{drawn}"
    );
}

/// A store with nothing running and nothing blocked pays nothing for the
/// rail — D51's rule for `DUE`, applied to the column left of the ids.
#[test]
fn a_store_with_no_state_to_show_is_not_indented_by_the_rail() {
    let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN);
    let out = task_table(
        &ctx,
        &json!({ "tasks": [task_json(1, "ordinary", "work", "", &[])], "count": 1 }),
        crate::clock::now(),
    );
    assert!(
        header_of(&out).starts_with("  ID"),
        "an unused rail still indented the table: {:?}",
        header_of(&out)
    );
}

/// #145: `tasqx list project:x` (a literal filter, no `@working`) returns
/// whatever the project holds — done and cancelled included, D24's rule
/// being about `report`, not `list`. Leaving that literal is defensible;
/// what is not is a cancelled row printing identically to open work at
/// the top of the table, ranked by urgency, with nothing to tell them
/// apart short of a `show`.
#[test]
fn task_table_marks_a_row_whose_status_is_not_open() {
    let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN);
    let row = |status: &str| {
        json!({ "short_id": 1, "urgency": 5.0, "priority": "M", "title": "same work",
                    "project": "p", "due": "", "tags": [], "status": status })
    };
    let open = task_table(
        &ctx,
        &json!({ "tasks": [row("pending")], "count": 1 }),
        crate::clock::now(),
    );
    let closed = task_table(
        &ctx,
        &json!({ "tasks": [row("cancelled")], "count": 1 }),
        crate::clock::now(),
    );
    assert_ne!(
        open, closed,
        "a cancelled row must not render identically to a pending one: {closed:?}"
    );
    assert!(
        closed.contains("cancelled"),
        "the task's own status must be visible in the table, not only via \
             `tasqx show`: {closed:?}"
    );
}
