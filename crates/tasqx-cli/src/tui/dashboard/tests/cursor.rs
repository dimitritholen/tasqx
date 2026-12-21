//! The cursor: the row it marks, how it is drawn, and what a refresh does to it.

use jiff::civil::date;
use model::Sources;
use ratatui::crossterm::event::KeyCode;
use serde_json::json;

use super::{
    all_panels, app, ascii_caps, caps, cell_text, dash, deadline_heavy, draw_at, key, task_rows,
};
use crate::tui::dashboard::chrome::interior;
use crate::tui::dashboard::model::{self, PanelId};
use crate::tui::dashboard::{panels, App};
use crate::{render, theme};

/// `k` at the top must not underflow. A panic here happens inside a raw-mode
/// alternate screen, where the message is wiped before it can be read.
#[test]
fn the_cursor_clamps_at_both_ends_without_underflowing() {
    let mut a = app();
    a.observe(&all_panels(), false);
    a.on_key(key(KeyCode::Char('1')));
    assert_eq!(a.cursor_of(PanelId::Tasks), 0);
    a.on_key(key(KeyCode::Char('k')));
    assert_eq!(a.cursor_of(PanelId::Tasks), 0, "k at the top is a no-op");

    for _ in 0..50 {
        a.on_key(key(KeyCode::Char('j')));
    }
    let rows = task_rows(a.dash()).len();
    assert_eq!(
        a.cursor_of(PanelId::Tasks),
        rows.saturating_sub(1),
        "j clamps to the last row"
    );
    a.on_key(key(KeyCode::Char('g')));
    assert_eq!(a.cursor_of(PanelId::Tasks), 0);
    a.on_key(key(KeyCode::Char('G')));
    assert_eq!(a.cursor_of(PanelId::Tasks), rows.saturating_sub(1));
}

/// D312: the rows carry no gauge — `list` keeps it, a screen with a cursor
/// spends the cells on the title — and the selected row's context line says
/// its urgency in `list`'s own one-decimal figure.
#[test]
fn the_rows_skip_the_gauge_and_the_selection_says_its_urgency() {
    let a = app();
    let (w, h) = (160, 44);
    let buf = draw_at(&a, w, h, &caps());
    let screen = a.screen(w, h).unwrap();
    let r = interior(screen.placement(PanelId::Tasks).expect("TASKS placed"));
    let body = cell_text(&buf, r.x, r.y, r.width, r.height);
    assert!(
        !body.chars().any(|c| matches!(c, '▁' | '▂' | '▃' | '▄')),
        "a gauge on a task row:\n{body}"
    );
    let at = body
        .lines()
        .position(|l| l.contains("another"))
        .unwrap_or_else(|| panic!("no row for the 5.0 task:\n{body}"));
    let context = body.lines().nth(at + 1).unwrap();
    assert!(context.trim_start().starts_with("5.0"), "{context}");
}

/// Something on the screen must say WHICH row the reader is on.
///
/// Panel focus is drawn in the rule; row focus was drawn nowhere at all. `j`
/// moved an offset and the content slid past a viewport with nothing marked,
/// so "where am I" had no answer. D58 already describes a focused row — this
/// is the mechanism that paragraph assumed. The marker, not colour: `pick`
/// reserves a two-cell column on every row for exactly this reason, and a
/// cursor drawn in colour alone would vanish under `NO_COLOR`.
#[test]
fn the_cursor_marks_the_row_the_reader_is_on() {
    let mut a = app();
    a.observe(&all_panels(), false);
    a.on_key(key(KeyCode::Char('1')));
    a.on_key(key(KeyCode::Char('j')));
    a.on_key(key(KeyCode::Char('j')));

    let (w, h) = (160, 44);
    let buf = draw_at(&a, w, h, &caps());
    let screen = a.screen(w, h).unwrap();
    let p = screen
        .placement(PanelId::Tasks)
        .expect("NEXT UP has its own rectangle at 160x44");
    let r = interior(p);
    let body = cell_text(&buf, r.x, r.y, r.width, r.height);

    let marked: Vec<&str> = body
        .lines()
        .filter(|l| l.trim_start().starts_with('▸'))
        .collect();
    assert_eq!(
        marked.len(),
        1,
        "exactly one row must carry the cursor:\n{body}"
    );
    // The row it sits on has to be the row the state machine says, or the
    // marker is decoration: the row→line mapping is the thing under test.
    let id = format!("#{}", task_rows(a.dash())[2].short_id);
    assert!(
        marked[0].contains(&id),
        "two `j` from the top is row 3, {id}, but the cursor is on:\n{}",
        marked[0]
    );
}

/// The cursor counts TASKS, and DUE is where that distinction bites.
///
/// `due_body` puts its bucket names (`OVERDUE`, `TODAY`, …) and its `…N more`
/// marker in the same `Vec<Line>` as its tasks. A cursor that indexed lines
/// would stop on a heading, and `G` would end on one — a row `Enter` has
/// nothing to open (D58). Every step of `j` must land on a task, and on the
/// task in reading order, whether or not it was on screen before the press.
#[test]
fn the_due_cursor_steps_through_tasks_and_never_onto_a_bucket_name() {
    let mut a = App::new(deadline_heavy(), all_panels(), 7, true);
    a.observe(&all_panels(), false);
    a.on_key(key(KeyCode::Char('1')));

    // The order is the LIST's, not the fixture's: `j` walks the rows as drawn.
    let want: Vec<i64> = task_rows(a.dash()).iter().map(|t| t.short_id).collect();

    let (w, h) = (160, 44);
    for expected in want {
        let buf = draw_at(&a, w, h, &caps());
        let screen = a.screen(w, h).unwrap();
        let p = screen
            .placement(PanelId::Tasks)
            .expect("TASKS has its own rectangle at 160x44");
        let r = interior(p);
        let body = cell_text(&buf, r.x, r.y, r.width, r.height);
        let marked: Vec<&str> = body
            .lines()
            .filter(|l| l.trim_start().starts_with('▸'))
            .collect();
        assert_eq!(
            marked.len(),
            1,
            "task {expected}: exactly one row carries the cursor:\n{body}"
        );
        assert!(
            marked[0].contains(&format!("#{expected}")),
            "the {expected}th `j` must land on #{expected}, not on:\n{}",
            marked[0]
        );
        // A group heading is drawn, not landed on. It opens with `▍` where a
        // row opens with an id, which is the difference the cursor must
        // respect — DUE's bucket names were the original hazard and the
        // per-project headings are the same one.
        for name in ["▍", "more"] {
            assert!(
                !marked[0].contains(name),
                "the cursor landed on {name:?}, which is not a task:\n{}",
                marked[0]
            );
        }
        a.on_key(key(KeyCode::Char('j')));
    }
    // And `j` at the last task stays there rather than walking into the lines
    // below it.
    assert_eq!(a.cursor_of(PanelId::Tasks), 7, "j clamps at the last TASK");

    // Twelve lines fit at 160x44, so the loop above never made the panel
    // scroll. The map from rows to lines is only load-bearing when it does:
    // placed by row index into a list of lines, the viewport is short by one
    // line for every bucket name above the cursor.
    for row in [0usize, 3, 7] {
        let body = panels::body(
            PanelId::Tasks,
            a.dash(),
            ratatui::layout::Size::new(60, 5),
            panels::Cursor { row, shown: true },
            &theme::load("nord", None),
            &caps(),
            true,
        );
        let text = body
            .iter()
            .map(|l| l.to_string())
            .collect::<Vec<_>>()
            .join("\n");
        let marked: Vec<&str> = text
            .lines()
            .filter(|l| l.trim_start().starts_with('▸'))
            .collect();
        assert_eq!(
            marked.len(),
            1,
            "row {row} is not on a scrolling panel at all:\n{text}"
        );
        let want = task_rows(a.dash())[row].short_id;
        assert!(
            marked[0].contains(&format!("#{want}")),
            "row {row} is task #{want}, but the cursor is on:\n{}",
            marked[0]
        );
    }
}

/// Every panel the cursor can enter draws it — not just the one that was built
/// first.
///
/// `model::row_count` decides which panels have a cursor at all, and a panel
/// counted there but drawing no marker is the drift this repo organises itself
/// against: the keys work, the state moves, and the screen says nothing. The
/// digits are the ones `KEYS` documents, so the test also fails if a panel
/// stops being reachable.
#[test]
fn every_panel_with_a_cursor_draws_it() {
    let (w, h) = (160, 44);
    for (digit, id) in [('1', PanelId::Tasks), ('2', PanelId::Projects)] {
        let mut a = app();
        a.observe(&all_panels(), false);
        a.on_key(key(KeyCode::Char(digit)));
        assert!(
            model::row_count(a.dash(), id) > 0,
            "{id:?}: the fixture must give this panel a row to sit on"
        );

        let buf = draw_at(&a, w, h, &caps());
        let screen = a.screen(w, h).unwrap();
        let p = screen
            .placement(id)
            .or_else(|| screen.placement(PanelId::Slot))
            .unwrap_or_else(|| panic!("{id:?} is drawn nowhere at {w}x{h}"));
        let r = interior(p);
        let body = cell_text(&buf, r.x, r.y, r.width, r.height);
        let marked = body
            .lines()
            .filter(|l| l.trim_start().starts_with('▸'))
            .count();
        assert_eq!(marked, 1, "{id:?} draws no cursor:\n{body}");
    }
}

/// Tab must not move the text sideways.
///
/// The cursor's column is reserved on every row of every list panel, focused or
/// not. Drawn only where the glyph lands, it would reflow the panel on each `j`
/// — the `id_width` defect one column over — and drawn only on focus, every Tab
/// would shift the whole panel by two cells.
#[test]
fn an_unfocused_panel_reserves_the_cursor_column_without_drawing_it() {
    let mut a = app();
    a.observe(&all_panels(), false);
    a.on_key(key(KeyCode::Char('1')));

    let d = a.dash();
    let th = theme::load("nord", None);
    let render_one = |shown: bool| {
        panels::body(
            PanelId::Tasks,
            d,
            ratatui::layout::Size::new(60, 6),
            panels::Cursor { row: 0, shown },
            &th,
            &caps(),
            true,
        )
        .iter()
        .map(|l| l.to_string())
        .collect::<Vec<_>>()
        .join("\n")
    };
    let (away, here) = (render_one(false), render_one(true));
    assert!(
        !away.contains('▸'),
        "an unfocused panel must draw no cursor:\n{away}"
    );
    assert!(here.contains('▸'), "a focused one must:\n{here}");
    assert_eq!(
        away.lines().count(),
        here.lines().count(),
        "focus must not change how many rows a panel draws:\n{away}\n---\n{here}"
    );
    for (l, r) in away.lines().zip(here.lines()) {
        assert_eq!(
            render::width(l),
            render::width(r),
            "focus changed a row's width — the column is not reserved:\n{l}\n{r}"
        );
        // Cells, not bytes: `▸` is three bytes wide and one cell, which is the
        // whole reason the column is measured rather than counted.
        let tail = |s: &str| s.chars().skip(2).collect::<String>();
        assert_eq!(
            tail(l),
            tail(r),
            "everything after the cursor column must sit in the same place"
        );
    }
}

/// The cursor survives a terminal that cannot draw `▸`, and one that cannot
/// draw colour.
///
/// `rt_style` returns an unstyled `Style` under `NO_COLOR`, so a cursor
/// signalled by colour alone is a cursor that does not exist there — the
/// reasoning `rule_label` already records for panel focus, and the reason this
/// is a glyph.
#[test]
fn the_cursor_is_a_glyph_so_it_survives_ascii_and_no_color() {
    let a = app();
    let d = a.dash();
    let body = panels::body(
        PanelId::Tasks,
        d,
        ratatui::layout::Size::new(60, 6),
        panels::Cursor {
            row: 1,
            shown: true,
        },
        &theme::load("nord", None),
        &ascii_caps(),
        true,
    );
    let text = body
        .iter()
        .map(|l| l.to_string())
        .collect::<Vec<_>>()
        .join("\n");
    let marked: Vec<&str> = text
        .lines()
        .filter(|l| l.trim_start().starts_with('>'))
        .collect();
    assert_eq!(marked.len(), 1, "no ASCII cursor on any row:\n{text}");
    assert!(
        !text.contains('▸'),
        "and no Unicode glyph on a terminal that cannot draw one:\n{text}"
    );
    assert!(
        marked[0].contains(&format!("#{}", task_rows(d)[1].short_id)),
        "the ASCII cursor is on the wrong row:\n{}",
        marked[0]
    );
}

/// A cursor is a claim about a list, and the list changes under it.
///
/// `replace` swaps the whole `Dashboard` on every auto-refresh tick. A task
/// completed in another terminal shortens a panel, and a stored index past the
/// new end would point at a row nobody has.
#[test]
fn the_cursor_is_clamped_to_data_that_shrank_under_it() {
    let mut a = App::new(deadline_heavy(), all_panels(), 7, true);
    a.observe(&all_panels(), false);
    a.on_key(key(KeyCode::Char('1')));
    a.on_key(key(KeyCode::Char('G')));
    assert_eq!(a.cursor_of(PanelId::Tasks), 7, "G ends on the last task");

    a.replace(dash());
    let rows = model::row_count(a.dash(), PanelId::Tasks);
    assert!(rows > 0 && rows < 8, "the second fixture must be shorter");
    assert_eq!(
        a.cursor_of(PanelId::Tasks),
        rows - 1,
        "the cursor must come back inside the list it now points into"
    );
}

/// Cursor and focus survive a refresh; a screen that jumped to the top on every
/// interval would be unreadable with auto-refresh on.
#[test]
fn a_refresh_keeps_focus_and_cursor() {
    let mut a = app();
    a.observe(&all_panels(), false);
    a.on_key(key(KeyCode::Char('1')));
    a.on_key(key(KeyCode::Char('j')));
    let (f, s) = (a.focus(), a.cursor_of(PanelId::Tasks));
    a.replace(dash());
    assert_eq!(a.focus(), f);
    assert_eq!(a.cursor_of(PanelId::Tasks), s);
}

/// #228.9: a refresh must keep the cursor ON THE SAME TASK, not merely at the
/// same row INDEX. The observed defect: focus panel 2 (NEXT UP), move the
/// cursor down to the third row, then have a task ABOVE it (in urgency order)
/// complete elsewhere — the whole list shifts up one and the cursor, keyed
/// only on its index, silently lands on the row that used to be one below it.
#[test]
fn a_refresh_keeps_the_cursor_on_the_same_task_not_the_same_row_index() {
    let build_with = |ids: &[i64]| {
        let tasks: Vec<serde_json::Value> = ids
            .iter()
            .map(|&id| {
                json!({
                    "_rev": 1, "active_since": null, "blocked": false, "completed": null,
                    "created": "2026-08-01T09:00:00Z", "due": null, "estimate": null,
                    "id": format!("019fd213-0000-7000-8000-{id:012}"),
                    "modified": "2026-08-01T09:00:00Z", "priority": "M", "project": "work",
                    "recurrence": null, "remind": null, "scheduled": null, "short_id": id,
                    "status": "pending", "tags": [], "title": format!("task {id}"),
                    "tracked": "PT0S", "urgency": (100 - id) as f64, "wait": null
                })
            })
            .collect();
        model::build(
            Sources {
                tasks: &json!({ "count": tasks.len(), "tasks": tasks }),
                summary: &json!({ "groups": [] }),
                projects: &json!({ "count": 0, "projects": [] }),
                events: &json!({ "count": 0, "events": [] }),
                event_limit: 100,
                days: 7,
            },
            "2026-08-05T12:00:00Z".parse().unwrap(),
            date(2026, 8, 5),
        )
    };

    // Urgency = 100 - id, so ascending ids sort into NEXT UP in that order:
    // #1, #2, #3, #4, #5. The cursor lands on #3, at index 2.
    let mut a = App::new(build_with(&[1, 2, 3, 4, 5]), all_panels(), 7, true);
    a.observe(&all_panels(), false);
    a.on_key(key(KeyCode::Char('1'))); // focus TASKS
    a.on_key(key(KeyCode::Char('j')));
    a.on_key(key(KeyCode::Char('j')));
    assert_eq!(
        model::row_at(a.dash(), PanelId::Tasks, a.cursor_of(PanelId::Tasks)).map(|t| t.short_id),
        Some(3),
        "the cursor must start on #3"
    );

    // #1 completes elsewhere (drops out of NEXT UP entirely): the remaining
    // rows shift up one, so the OLD index 2 now names #4, not #3.
    a.replace(build_with(&[2, 3, 4, 5]));
    let after =
        model::row_at(a.dash(), PanelId::Tasks, a.cursor_of(PanelId::Tasks)).map(|t| t.short_id);
    assert_eq!(
        after,
        Some(3),
        "the cursor must follow #3 to its new index, not silently retarget \
         to whatever row now sits at the old index: got {after:?}"
    );
}

/// `row_at` walks the groups in the order `tasks_body` draws them, and refuses
/// where a row is not a task.
///
/// One map, resolved here and drawn there. A second walk that agreed today is
/// the shape that opens the wrong task the first time a group empties — which
/// is the same hazard DUE's buckets had, one fold later.
#[test]
fn row_at_resolves_a_row_to_the_task_the_reader_can_see() {
    let d = deadline_heavy();
    let want: Vec<i64> = task_rows(&d).iter().map(|t| t.short_id).collect();
    for (idx, expect) in want.iter().enumerate() {
        assert_eq!(
            model::row_at(&d, PanelId::Tasks, idx).map(|t| t.short_id),
            Some(*expect),
            "row {idx} is not #{expect}"
        );
    }
    assert!(
        model::row_at(&d, PanelId::Tasks, 8).is_none(),
        "past the last task there is nothing to open"
    );
    assert!(
        model::row_at(&d, PanelId::Projects, 0).is_none(),
        "a PROJECTS row is a project — opening one is a different decision"
    );
    assert!(
        model::row_at(&d, PanelId::Burndown, 0).is_none(),
        "BURNDOWN has no rows at all"
    );
}
