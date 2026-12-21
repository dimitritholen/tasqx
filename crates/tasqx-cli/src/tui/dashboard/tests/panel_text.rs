//! What the list and the project table say in the room they are given.

use jiff::civil::date;
use model::Sources;
use ratatui::crossterm::event::KeyCode;
use serde_json::json;

use super::{
    all_panels, all_text, app, body_lines, caps, cell_text, draw_at, harbor, key, task_rows,
};
use crate::tui::dashboard::model::PanelId;
use crate::tui::dashboard::{model, panels, App};

/// Relative dates are measured against the model's own `today`, not against a
/// default `Date`.
///
/// This caught a real bug rather than confirming a design: the DUE body built
/// its own `jiff::civil::Date::default()` — 1970 — so every deadline rendered
/// as roughly `+20670d`. Nothing else noticed, because no other assertion looked
/// at the when-cell's TEXT. A date the renderer invents is also a date that can
/// disagree with the buckets it is drawing when a redraw straddles midnight.
#[test]
fn the_due_panel_measures_against_the_models_today() {
    let mut a = app();
    a.observe(&all_panels(), false);
    // The overdue task is the third row; selected, its context line names
    // the date its edge sums up as `! overdue` (D312).
    a.on_key(key(KeyCode::Char('j')));
    a.on_key(key(KeyCode::Char('j')));
    let text = all_text(&draw_at(&a, 96, 28, &caps()));
    // The fixture's overdue task is due 2026-07-01 against a `today` of
    // 2026-08-05: 35 days ago.
    // `35d ago`, the house style's spelling (D117 rule 3), not `-35d`.
    assert!(
        text.contains("due 35d ago"),
        "the overdue task must read as 35 days late:\n{text}"
    );
    assert!(
        !text.contains("-20000d") && !text.contains("+20000d"),
        "a default (1970) date leaked into the when-cell:\n{text}"
    );
}

/// An empty panel prints a sentence. A blank body reads as a hung screen.
#[test]
fn an_empty_panel_says_so_rather_than_drawing_nothing() {
    let empty = model::build(
        Sources {
            tasks: &json!({ "count": 0, "tasks": [] }),
            summary: &json!({ "groups": [] }),
            projects: &json!({ "count": 0, "projects": [] }),
            events: &json!({ "count": 0, "events": [] }),
            event_limit: 100,
            days: 7,
        },
        "2026-08-05T12:00:00Z".parse().unwrap(),
        date(2026, 8, 5),
    );
    let a = App::new(empty, all_panels(), 7, true);
    let text = all_text(&draw_at(&a, 96, 28, &caps()));
    // One list, one sentence. The five panels this replaced each had their own
    // ("no timer running", "nothing actionable", "nothing is blocked"), which
    // on an empty store filled the screen with three ways of saying the same
    // thing.
    assert!(
        text.contains("nothing open"),
        "TASKS must say it is empty:\n{text}"
    );
    assert!(
        text.contains("no projects yet"),
        "PROJECTS must say it is empty:\n{text}"
    );
}

/// The PROJECTS panel measures the summary beside a name in cells, not bytes.
///
/// The summary was built around `·` (U+00B7: two bytes, one cell), and the
/// room left for the name was counted in bytes, so every separator over-counted
/// by one and the name was cut shorter than the space it had. It never
/// overflowed, which is why nothing caught it: the panel quietly dropped the
/// last characters of a name that fitted. The separators are gone (D318); the
/// `…` a cut name ends in is three bytes and one cell, and holds the rule.
///
/// The assertion pins the RULE rather than asking whether a name fits — an
/// off-by-one in a truncation is invisible to "does it appear", and this one is
/// exactly one cell per separator.
#[test]
fn a_project_name_is_measured_against_its_summary_in_cells_not_bytes() {
    let mut d = model::build(
        Sources {
            tasks: &json!({ "count": 0, "tasks": [] }),
            summary: &json!({ "groups": [{
                "count": 9, "project": "NNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNN",
                "est_total": "PT4H", "tracked_total": "PT1H",
                "tokens_cache_read": 0, "tokens_cache_creation": 0,
                "tokens_in": 0, "tokens_out": 0
            }]}),
            projects: &json!({ "count": 1, "projects": [{
                "archived": false, "default": true, "description": null,
                "id": "019fd213-0001-7000-8000-000000000001",
                // Longer than any body this test draws into, so the cut LENGTH
                // is what the assertion reads rather than "did it fit".
                "name": "NNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNNN"
            }]}),
            events: &json!({ "count": 0, "events": [] }),
            event_limit: 100,
            days: 7,
        },
        "2026-08-05T12:00:00Z".parse().unwrap(),
        date(2026, 8, 5),
    );
    assert_eq!(
        d.projects.rows.len(),
        1,
        "two rows would put a second run of Ns on screen and the count below \
         would stop meaning the truncation"
    );
    // The last column is kept for this whether it is there or not.
    d.projects.rows[0].overdue = 1;

    let mut a = App::new(d, vec![PanelId::Projects], 7, true);
    a.on_key(key(KeyCode::Char('2')));
    let (w, h) = (100u16, 24u16);
    let laid_out = a.screen(w, h).unwrap();
    // Its own rectangle where there is room, the analytics slot where there is
    // not — either way it is the rectangle PROJECTS draws into.
    let p = laid_out
        .placement(PanelId::Projects)
        .or_else(|| laid_out.placement(PanelId::Slot))
        .expect("PROJECTS is drawn, in its own rectangle or in the slot");
    assert_eq!(
        a.focus(),
        PanelId::Projects,
        "and it is the slot's occupant"
    );
    let buf = draw_at(&a, w, h, &caps());
    let (bx, by, bw, bh) = p.body();
    let panel = cell_text(&buf, bx, by, bw, bh);

    // The tail as the panel builds it, rebuilt here from the model so the
    // expected room is derived rather than copied.
    let tail = format!(
        "{} open  {}/{}  1 overdue",
        a.dash().projects.rows[0].open,
        tasqx_core::markdown::dur_compact(a.dash().projects.rows[0].tracked_secs),
        tasqx_core::markdown::dur_compact(a.dash().projects.rows[0].est_secs)
    );
    assert!(
        panel.contains(&tail),
        "the fixture no longer produces the tail this test derives ({tail:?}):\n{panel}"
    );

    // The panel's own rectangle spans the chrome columns, so the text lives
    // between them. Reading the whole row is how the first version of this
    // assertion ended up measuring the borders as content.
    let first = panel.lines().next().expect("PROJECTS drew a row");
    let inner: String = first
        .chars()
        .skip(1)
        .take(first.chars().count().saturating_sub(2))
        .collect();

    // The tell is a line that does not reach the right edge. The name is longer
    // than any room this size offers, so the row must be packed solid: star,
    // name cut to the last cell that fits, a space, then the summary flush
    // against the border. Over-counting leaves exactly that many cells empty at
    // the end — a gap no reader would read as a bug, and the name shorter than
    // it had room for.
    // The summary is the last thing on the row either way; what moves is how
    // much empty space follows it.
    assert!(
        inner.trim_end().ends_with(&tail),
        "the row does not end with the summary, so this test is reading \
         something other than the layout it means to:\n[{inner}]"
    );
    let gap = inner.len() - inner.trim_end().len();
    assert_eq!(
        gap, 1,
        "PROJECTS leaves one cell before its rule (D318), not {gap}: the summary \
         ({tail:?}) or the name was not measured in cells:\n[{inner}]"
    );
}

/// Under `touched` the list carries closed and triage rows too. The project
/// preview is open, agreed work, whatever order the list is in.
#[test]
fn the_project_preview_lists_open_work_only_under_every_sort() {
    let mut d = harbor();
    let mut rows: Vec<model::Task> = task_rows(&d).into_iter().cloned().collect();
    let mut done = rows[0].clone();
    done.short_id = 7;
    done.status = model::Status::Done;
    done.urgency = 99.0;
    let mut gone = rows[0].clone();
    gone.short_id = 8;
    gone.status = model::Status::Cancelled;
    gone.urgency = 98.0;
    let mut proposal = rows[0].clone();
    proposal.short_id = 9;
    proposal.status = model::Status::Other(tasqx_core::types::Status::Triage.as_str().to_string());
    proposal.urgency = 97.0;
    rows.extend([done, gone, proposal]);
    d.tasks = model::group_tasks(
        rows,
        "2026-08-05T12:00:00Z".parse().unwrap(),
        model::Sort::Touched,
    );
    let ids: Vec<i64> = model::urgent_in(&d, Some("harbor"))
        .iter()
        .map(|t| t.short_id)
        .collect();
    assert_eq!(
        ids,
        vec![42, 50, 51, 52, 53],
        "open work, most urgent first"
    );
}

/// A long project table cannot squeeze the preview below the five D313
/// promises when the body has the rows for both.
#[test]
fn a_long_project_table_leaves_the_preview_all_five_tasks() {
    let mut d = harbor();
    let extra = d.projects.rows[1].clone();
    for _ in 0..12 {
        d.projects.rows.push(extra.clone());
    }
    let lines = body_lines(
        PanelId::Projects,
        &d,
        54,
        12,
        panels::Cursor {
            row: 0,
            shown: true,
        },
    );
    let text = lines.join("\n");
    for id in [42, 50, 51, 52, 53] {
        assert!(
            text.contains(&format!("#{id} ")),
            "#{id} is in the preview:\n{text}"
        );
    }
    assert!(text.contains("work"), "and the table keeps rows:\n{text}");
}
