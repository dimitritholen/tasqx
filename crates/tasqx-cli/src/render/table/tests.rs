//! What the screens promise together: the house style, and one spelling per fact.

use jiff::Timestamp;
use serde_json::{json, Value};

use crate::render::table::list::task_table;
use crate::render::table::row::{rail_marker, urgency_meter};
use crate::render::table::summary::plural_tasks;
use crate::render::test_support::*;
use crate::render::{added, next_task, san, undone, why, width, CurrentRail, Titles};
use crate::theme;
use crate::theme::{Caps, Ctx};

/// #234 item 10 (= bundle #228's tab-alignment item, same root cause,
/// D19): a raw TAB in a title survives `san` and expands to the next
/// 8-column stop in any real terminal, shifting every column to the
/// RIGHT of it on that one row — the exact misalignment D51 exists to
/// end. `html::esc` keeps tab deliberately (D19: "legitimate document
/// whitespace" — a `<table>` cell has no fixed-width grid to break), so
/// this is a `render::san`-only fix, not a second D19 sanitizer standard.
///
/// Dropping the tab outright (a prior fix's behaviour) is its own bug:
/// `"a\tb"` became `"ab"`, silently welding two words together — audit
/// #229 item 11 caught this as a regression on the rebased tree. The
/// Direction was explicit: map TAB (and newline, see the sibling test
/// below) to a single visible separator space, not delete it.
#[test]
fn san_replaces_tab_with_a_space_instead_of_deleting_it() {
    assert_eq!(
            san("tab\there"),
            "tab here",
            "a dropped tab welds two words together (#229 item 11), a table's column boundary must stay visible"
        );
    assert_eq!(
        san("bell\x07 and \x1b]0;PWNED\x07title"),
        "bell and ]0;PWNEDtitle",
        "other control bytes are still dropped outright, not spaced"
    );
}

/// D122: the add card is `show`'s rail in two lines, and it fits: every line
/// starts on the rail, no line runs past the terminal, and what the reader
/// typed comes back in `list`'s spelling rather than the store's. Since
/// D126 the second line's rail cell carries the task's `⊘`/`▶` (this
/// fixture is blocked).
#[test]
fn the_add_card_is_two_rail_lines_in_lists_spelling() {
    let ctx = Ctx::new(theme::default_theme(), card_caps()).with_cols(80);
    let now: Timestamp = "2026-09-01T12:00:00Z".parse().unwrap();
    let out = added(&ctx, &full_task(), now);
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines.len(), 2, "title line and facts line:\n{out}");
    for line in &lines {
        assert!(
            line.starts_with('▌') || line.starts_with('⊘'),
            "off the rail: {line:?}"
        );
        assert!(width(line) <= 80, "{} cells at 80: {line:?}", width(line));
    }
    assert!(
        lines[1].contains("due Fri 17:00") || lines[1].contains("due Fri"),
        "{out}"
    );
    assert!(lines[1].contains("est 4h"), "{out}");
    for iso in ["PT4H", "2026-09-04T17:00:00Z", "╭", "▲"] {
        assert!(!out.contains(iso), "{iso:?} in the add card:\n{out}");
    }

    let mut long = full_task();
    long["title"] = json!("x".repeat(300));
    let out = added(&ctx, &long, now);
    assert!(
        out.lines().all(|l| width(l) <= 80),
        "a long title ran past the terminal:\n{out}"
    );
}

/// The house style's Contract table is BUILT from the renderer, then
/// looked for in the doc.
///
/// `docs/maintainers/terminal-style.md` is what anyone touching a screen reads first,
/// and a guide describing a screen the binary no longer prints is worse
/// than no guide — it is a wrong answer carrying the repo's authority. So
/// the rows are generated here and asserted present there, which catches
/// the drift in BOTH directions: a glyph the code stopped drawing, and a
/// glyph the doc stopped naming. Checking only "every glyph the code emits
/// appears somewhere in the doc" was tried first and let the Contract
/// table go stale while the prose above it still happened to quote the
/// right character.
///
/// `include_str!` reaches outside `src/` on purpose, the same way
/// `doc_gate_tests` in `tasqx-core` embeds `.github/workflows/ci.yml`:
/// moving or renaming the file is then a compile error rather than a
/// silent orphaning.
#[test]
fn the_house_style_doc_still_describes_the_screens() {
    const DOC: &str = include_str!("../../../../../docs/maintainers/terminal-style.md");

    let task = |status: &str, blocked: bool| {
        json!({ "short_id": 1, "urgency": 1.0, "priority": "M", "title": "t",
                    "project": "p", "due": "", "tags": [], "status": status,
                    "blocked": blocked })
    };
    let rail = |status: &str, blocked: bool, unicode: bool| {
        rail_marker(&task(status, blocked), unicode)
            .expect("a rail glyph")
            .1
            .to_string()
    };

    // Every glyph the gauge can emit, swept across its range, split into
    // the three roles the doc names them by.
    let full = urgency_meter(1.0).0.chars().next().expect("a full cell");
    let track = urgency_meter(0.0).1.chars().next().expect("a track cell");
    let mut remainder: Vec<char> = Vec::new();
    for step in 0..=100 {
        let (bar, tail) = urgency_meter(f64::from(step) / 100.0);
        assert_eq!(
            bar.chars().count() + tail.chars().count(),
            4,
            "the gauge is not 4 cells wide at {step}%"
        );
        for c in bar.chars().chain(tail.chars()) {
            if c != full && c != track && !remainder.contains(&c) {
                remainder.push(c);
            }
        }
    }
    remainder.sort_unstable();
    let remainder: String = remainder
        .iter()
        .map(|c| format!("`{c}`"))
        .collect::<Vec<_>>()
        .join(" ");

    // Where each of the built-in ramp's bands begins, on the urgency scale.
    let anchors = theme::builtin("nord").unwrap().ramp().len();
    let bands = (0..anchors)
        .map(|i| {
            let from = i as f64 / (anchors - 1) as f64 * tasqx_core::urgency::DUE_WEIGHT;
            format!("from {from:.0}")
        })
        .collect::<Vec<_>>()
        .join(" · ");

    for row in [
        format!(
            "| rail, running | `{}` (`{}` without Unicode) |",
            rail("active", false, true),
            rail("active", false, false)
        ),
        format!(
            "| rail, blocked | `{}` (`{}` without Unicode) |",
            rail("pending", true, true),
            rail("pending", true, false)
        ),
        format!(
            "| rail, the one in effect | `{}` (`projects`, `theme list`) |",
            CurrentRail::MARK
        ),
        format!("| gauge, full cell | `{full}` |"),
        format!("| gauge, track | `{track}` |"),
        format!("| gauge, remainder | {remainder} |"),
        "| gauge width | 4 cells |".to_string(),
        format!(
            "| gauge full at | urgency {:.0} (`urgency::DUE_WEIGHT`) |",
            tasqx_core::urgency::DUE_WEIGHT
        ),
        format!("| ramp bands, built-ins | {bands} |"),
        "| column-header role | `table.label` |".to_string(),
    ] {
        assert!(
            DOC.contains(&row),
            "docs/maintainers/terminal-style.md's Contract table is missing the row the \
                 renderer produces:\n{row}"
        );
    }

    assert!(
        theme::default_theme()
            .role_names()
            .iter()
            .any(|r| r == "table.label"),
        "the doc names a theme role no built-in defines"
    );
    assert!(
        DOC.contains(&plural_tasks(1)) && DOC.contains("N tasks"),
        "the doc lost the count spelling"
    );
}

/// One phrasing per op in the core's closed set, selected by the reverted op
/// rather than by sniffing which keys `restored` happens to carry — and a
/// fallback that still prints the payload, because an op this build has no
/// phrasing for must not reach the terminal as a blank line reading "it
/// restored nothing".
#[test]
fn every_undoable_op_gets_a_line_that_says_what_it_restored() {
    let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN);
    let line = |op: &str, restored: Value| -> String {
        let result = json!({
            "reverted": { "event": "e1", "op": op, "ts": "t" },
            "short_id": 7,
            "title": "t",
            "restored": restored,
        });
        // The task as read back after the revert: running again for a stop.
        let mut task = result.clone();
        if op == "stop" {
            task["status"] = json!("active");
        }
        undone(&ctx, &result, &task, &Titles::new(), crate::clock::now())
    };

    assert!(line("dependency.remove", json!({ "depends_on": 3 })).contains("#3"));
    // D126: `*` in the rail says it runs again, and the line says how long
    // it has been running — elapsed, not an instant, because `due_cell`'s
    // clock is UTC and read as the wall clock (D126 l); `restored.tracked`
    // is the interval put back, not a total.
    let stopped = line(
        "stop",
        json!({ "tracked": "PT30M", "status": "active",
                    "interval_started": "2026-09-09T10:00:00Z" }),
    );
    assert!(
        stopped.contains("* undid stop") && stopped.contains(" for "),
        "{stopped:?}"
    );
    let noted = line(
        "annotation.add",
        json!({ "annotation": "called the plumber" }),
    );
    assert!(noted.contains("called the plumber"), "{noted:?}");

    // The core's closed set can grow; this renderer must degrade to showing
    // the data rather than to showing nothing.
    let unknown = line("some.future.op", json!({ "whatever": 1 }));
    assert!(
        unknown.contains("whatever"),
        "an op with no phrasing must still print what it restored: {unknown:?}"
    );
}

/// #146: `blocked` sits on the JSON of every row `list`/`agenda` print and
/// is rendered on neither. A blocked task can rank #1 by urgency and look
/// exactly like ordinary open work, and `why` explains the score without
/// ever mentioning the task cannot be started.
#[test]
fn task_table_and_why_surface_a_blocked_task() {
    let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN);
    let row = |blocked: bool| {
        json!({ "short_id": 1, "urgency": 18.0, "priority": "H",
                    "title": "BLOCKER-HIGH must not be next", "project": "p",
                    "due": "", "tags": [], "status": "pending", "blocked": blocked })
    };
    let open = task_table(
        &ctx,
        &json!({ "tasks": [row(false)], "count": 1 }),
        crate::clock::now(),
    );
    let blocked = task_table(
        &ctx,
        &json!({ "tasks": [row(true)], "count": 1 }),
        crate::clock::now(),
    );
    assert_ne!(
        open, blocked,
        "a blocked row must not render identically to an unblocked one: {blocked:?}"
    );

    let get_result = json!({
        "short_id": 1, "title": "BLOCKER-HIGH must not be next", "status": "pending",
        "urgency": 18.0, "blocked": true, "depends_on": [2],
        "unmet_blockers": [{ "short_id": 2, "title": "the blocker" }]
    });
    let why_out = why(&ctx, &get_result, crate::clock::now());
    assert!(
        why_out.contains("blocked") && why_out.contains("#2"),
        "`why` must say the task is blocked and name what it is blocked by, \
             since the breakdown alone explains a score `next` will never offer: \
             {why_out:?}"
    );
}

/// #147: the one piece of state a work block depends on — which task is
/// already running — has no mark on `list`'s row for it, and `next`
/// returning that same task says nothing to distinguish it from a fresh
/// recommendation.
#[test]
fn task_table_and_next_surface_the_running_task() {
    let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN);
    let row = |status: &str| {
        json!({ "short_id": 2, "urgency": 5.0, "priority": "M", "title": "in progress",
                    "project": "p", "due": "", "tags": [], "status": status })
    };
    let pending = task_table(
        &ctx,
        &json!({ "tasks": [row("pending")], "count": 1 }),
        crate::clock::now(),
    );
    let active = task_table(
        &ctx,
        &json!({ "tasks": [row("active")], "count": 1 }),
        crate::clock::now(),
    );
    assert_ne!(
        pending, active,
        "an active row must not render identically to a pending one: {active:?}"
    );

    let mut running = row("active");
    running["active_since"] = json!("2026-08-31T12:00:00Z");
    let next_out = next_task(&ctx, &json!({ "tasks": [running] }), crate::clock::now());
    assert!(
        next_out.to_lowercase().contains("already running"),
        "`next` handing back the task that is already running must say so: \
             {next_out:?}"
    );
}
