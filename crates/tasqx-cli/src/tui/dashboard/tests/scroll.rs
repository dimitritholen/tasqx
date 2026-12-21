//! Which rows a panel shows when it holds more than fit.

use jiff::civil::date;
use model::Sources;
use ratatui::crossterm::event::KeyCode;
use serde_json::json;

use super::{
    all_panels, app, caps, cell_text, deadline_heavy, draw_at, key, rows_of, settle, task_rows,
};
use crate::theme;
use crate::tui::dashboard::model::{Dashboard, PanelId};
use crate::tui::dashboard::{model, panels, App};

/// The viewport follows the cursor. That is the whole trade: `App` gives up
/// storing an offset, and gets it derived from a row index and a height.
///
/// A cursor below the fold with the window left where it was is worse than the
/// offset it replaced — the state moves and the screen does not.
#[test]
fn the_viewport_follows_the_cursor_to_a_row_below_the_fold() {
    let a = app();
    let d = a.dash();
    let rows = task_rows(d).len();
    assert!(rows >= 4, "the fixture must overflow a 3-row viewport");
    let last = rows - 1;

    let body = panels::body(
        PanelId::Tasks,
        d,
        ratatui::layout::Size::new(60, 3),
        panels::Cursor {
            row: last,
            shown: true,
        },
        &theme::load("nord", None),
        &caps(),
        true,
    );
    let text = body
        .iter()
        .map(|l| l.to_string())
        .collect::<Vec<_>>()
        .join("\n");
    let id = format!("#{}", task_rows(d)[last].short_id);
    assert!(
        text.contains(&id),
        "the last row, {id}, was not scrolled into view:\n{text}"
    );
    assert_eq!(
        text.lines()
            .filter(|l| l.trim_start().starts_with('▸'))
            .count(),
        1,
        "and it must carry the cursor, not merely be on screen:\n{text}"
    );
}

/// Scrolling stops when the last row is on screen, not at `len - 1`.
///
/// Found by driving the binary, not by a test: with two tasks in a panel with
/// room for four, one `j` pushed the top row off and left a blank line, and `G`
/// parked the final row alone at the top of an empty rect. The bound belongs to
/// the VIEWPORT, so it is clamped where the rows are drawn — `App` is never
/// told the terminal's height.
#[test]
fn a_panel_whose_rows_all_fit_does_not_scroll() {
    let a = app();
    let d = a.dash();
    let rows = task_rows(d).len();
    assert!(rows >= 2, "the fixture must have rows to scroll");

    // A viewport with room to spare: every row is drawn from index 0 wherever
    // the cursor is.
    let tall = panels::body(
        PanelId::Tasks,
        d,
        ratatui::layout::Size::new(60, rows as u16 + 3),
        panels::Cursor {
            row: 99,
            shown: false,
        },
        &theme::load("nord", None),
        &caps(),
        true,
    );
    let text = tall
        .iter()
        .map(|l| l.to_string())
        .collect::<Vec<_>>()
        .join("\n");
    for t in task_rows(d) {
        assert!(
            text.contains(&format!("#{}", t.short_id)),
            "#{} scrolled out of a panel it fits in:\n{text}",
            t.short_id
        );
    }
}

/// A panel that IS scrolling still shows a full screenful at the bottom.
#[test]
fn scrolling_to_the_end_leaves_no_blank_rows() {
    let a = app();
    let d = a.dash();
    let rows = task_rows(d).len();
    assert!(rows >= 4, "the fixture must overflow a small viewport");

    let visible = 3u16;
    let body = panels::body(
        PanelId::Tasks,
        d,
        ratatui::layout::Size::new(60, visible),
        panels::Cursor {
            row: 999,
            shown: false,
        },
        &theme::load("nord", None),
        &caps(),
        true,
    );
    let drawn = body
        .iter()
        .filter(|l| !l.to_string().trim().is_empty())
        .count();
    assert_eq!(
        drawn, visible as usize,
        "scrolled to the end, the panel must still fill its {visible} rows, drew {drawn}"
    );
}

/// A one-row panel shows a task, never just the count of the tasks it is not
/// showing.
///
/// Found by driving the binary: at 80x24 BLOCKED and RECENT each got one body
/// row, spent it on `…3 more` / `…31 more`, and showed no task at ANY scroll
/// position — a panel that had become a counter for its own emptiness.
#[test]
fn a_single_row_panel_spends_its_row_on_data() {
    let a = app();
    let d = a.dash();
    assert!(task_rows(d).len() > 1, "the fixture must overflow one row");

    for scroll in [0, 1, 99] {
        let body = panels::body(
            PanelId::Tasks,
            d,
            ratatui::layout::Size::new(60, 1),
            panels::Cursor {
                row: scroll,
                shown: false,
            },
            &theme::load("nord", None),
            &caps(),
            true,
        );
        let text = body
            .iter()
            .map(|l| l.to_string())
            .collect::<Vec<_>>()
            .join("");
        assert!(
            text.contains('#'),
            "scroll {scroll}: one row must carry a task, got {text:?}"
        );
        assert!(
            !text.trim_start().starts_with('…'),
            "scroll {scroll}: the only row must not be the overflow marker: {text:?}"
        );
    }
}

/// `G` reaches the actual bottom of a panel whose body has more lines than it
/// has tasks.
///
/// DUE spends a row on each non-empty bucket name, so four tasks are seven
/// lines. The scroll ceiling counted the TASKS, so `G` stopped three lines
/// short and left the panel reading `…3 more` — the help promises "jump to the
/// bottom" and this was a jump to somewhere near it. Every other list panel has
/// one line per row and hid the mismatch.
#[test]
fn jumping_to_the_bottom_reaches_it_on_a_panel_with_section_headers() {
    let (w, h) = (80u16, 24u16);
    // Its own fixture: the shared one has a single deadline, so DUE fits in
    // whatever it is given and the scroll ceiling never matters. Eight tasks
    // across all four buckets is twelve body lines against the two or three
    // rows this size affords.
    let mut a = App::new(deadline_heavy(), all_panels(), 7, true);
    let screen = a.screen(w, h).unwrap();
    let placed: Vec<PanelId> = screen.panels.iter().map(|p| p.id).collect();
    a.observe(&placed, screen.has_slot());

    // The fixture must actually have more body lines than tasks, or this
    // proves nothing about the mismatch. DUE's bucket names were the original
    // cause; the list's per-project group headings are the same hazard, which
    // is why this test survived the fold that removed DUE.
    let lines = model::demand(a.dash(), PanelId::Tasks, false);
    let tasks = a.dash().tasks.total;
    assert!(
        lines as usize > tasks,
        "TASKS must have group headings for this test to mean anything: \
         {lines} lines for {tasks} tasks"
    );

    a.on_key(key(KeyCode::Char('1')));
    assert_eq!(a.focus(), PanelId::Tasks);
    a.on_key(key(KeyCode::Char('G')));

    // Read the panel's OWN rectangle, not the screen: a whole-buffer search
    // can find a title drawn somewhere else entirely, which is how this
    // assertion first passed against a scroll that stopped four lines short.
    let laid_out = a.screen(w, h).unwrap();
    let tasks_panel = laid_out
        .placement(PanelId::Tasks)
        .or_else(|| laid_out.placement(PanelId::Slot))
        .expect("TASKS is placed at this size");
    let buf = draw_at(&a, w, h, &caps());
    let (bx, by, bw, bh) = tasks_panel.body();
    let panel = cell_text(&buf, bx, by, bw, bh);

    let binding = task_rows(a.dash());
    let last = binding.last().expect("the fixture has rows");
    assert!(
        panel.contains(last.title()),
        "G must reach the last row ({}) inside the panel itself:\n{panel}",
        last.title()
    );
    assert!(
        !panel.contains("more"),
        "and at the bottom nothing may still be hidden below:\n{panel}"
    );
}

/// Five projects of three tasks each: more groups than a small frame shows.
fn five_groups() -> Dashboard {
    let mut rows = Vec::new();
    let mut groups = Vec::new();
    let mut projects = Vec::new();
    for (p, name) in ["alpha", "bravo", "charlie", "delta", "echo"]
        .iter()
        .enumerate()
    {
        for i in 0..3 {
            let id = (p * 3 + i + 1) as i64;
            rows.push(json!({
                "_rev": 1, "active_since": null, "blocked": false, "completed": null,
                "created": "2026-08-01T09:00:00Z", "due": null, "estimate": null,
                "id": format!("019fd213-0000-7000-8000-{id:012}"),
                "modified": "2026-08-01T09:00:00Z", "priority": "M", "project": name,
                "recurrence": null, "remind": null, "scheduled": null, "short_id": id,
                "status": "pending", "tags": [], "title": format!("{name} task {i}"),
                "tracked": "PT0S", "urgency": 50.0 - id as f64, "wait": null
            }));
        }
        groups.push(json!({ "count": 3, "project": name, "est_total": "PT0S",
            "tracked_total": "PT0S", "tokens_cache_read": 0, "tokens_cache_creation": 0,
            "tokens_in": 0, "tokens_out": 0 }));
        projects.push(
            json!({ "archived": false, "default": p == 0, "description": null,
            "id": format!("019fd213-0001-7000-8000-{p:012}"), "name": name }),
        );
    }
    model::build(
        Sources {
            tasks: &json!({ "count": rows.len(), "tasks": rows }),
            summary: &json!({ "groups": groups }),
            projects: &json!({ "count": projects.len(), "projects": projects }),
            events: &json!({ "count": 0, "events": [] }),
            event_limit: 100,
            days: 7,
        },
        "2026-08-05T12:00:00Z".parse().unwrap(),
        date(2026, 8, 5),
    )
}

/// A list with more below the fold spends every row it has. It used to set a
/// heading row aside for every group, on screen or not, so at 56x16 three
/// rows under `…N more` stayed blank while the tasks they could hold did not
/// show.
#[test]
fn a_list_with_more_below_the_fold_leaves_no_blank_rows() {
    for (w, h) in [(56u16, 16u16), (60, 20), (80, 14)] {
        let mut a = App::new(five_groups(), all_panels(), 7, true);
        for presses in [0usize, 4, 9] {
            settle(&mut a, w, h);
            let buf = draw_at(&a, w, h, &caps());
            let rows = rows_of(&buf);
            let body = &rows[2..(h - 2) as usize];
            let blank = body
                .iter()
                .filter(|r| r.trim_matches(['│', ' ']).is_empty())
                .count();
            assert_eq!(blank, 0, "{w}x{h} after {presses} j:\n{}", rows.join("\n"));
            for _ in 0..5 {
                a.on_key(key(KeyCode::Char('j')));
            }
        }
    }
}
