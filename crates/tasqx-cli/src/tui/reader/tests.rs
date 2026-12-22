//! The place and the text. The keys are tested on the screens that use them.

use jiff::Timestamp;
use serde_json::{json, Value};
use tasqx_core::markdown::TimeFormat;

use super::{place, Card, Paper, Sheet};
use crate::render;
use crate::theme::{self, Caps, Ctx};
use crate::tui::task_row::cells;

fn now() -> Timestamp {
    "2026-09-16T12:00:00Z".parse().unwrap()
}

/// The text of `task` in `width` cells.
fn text(task: &Value, width: usize, title: bool) -> Vec<String> {
    let (theme, caps) = (theme::load("slate", None), Caps::PLAIN);
    let paper = Paper {
        theme: &theme,
        caps: &caps,
        time_format: TimeFormat::Both,
        now: now(),
    };
    Card::new("x", Ok(task.clone()))
        .lines(&paper, Sheet { width, title })
        .iter()
        .map(ToString::to_string)
        .collect()
}

/// The approved capture's ferry task, with everything a task can carry.
fn ferry() -> Value {
    json!({
        "short_id": 42, "id": "019fd213-0000-7000-8000-000000000042", "_rev": 7,
        "title": "Keep the last ferry timetable available offline",
        "project": "harbor", "status": "pending", "priority": "H", "urgency": 13.5,
        "due": "2026-09-16T17:00:00Z", "estimate": "PT2H", "tracked": "PT1H",
        "scheduled": "2026-09-16", "remind": "2026-09-16T16:00:00Z",
        "created": "2026-09-01T09:00:00Z", "modified": "2026-09-16T10:00:00Z",
        "blocked": true, "depends_on": [40], "blocks": [44],
        "unmet_blockers": [{ "short_id": 40, "title": "Pick a storage format" }],
        "tags": ["mobile", "offline"],
        "checks": [
            { "body": "Opens without a signal", "state": "passed", "evidence": "tried on the pier" },
            { "body": "Says how old it is", "state": "pending" },
        ],
        "annotations": [
            { "created": "2026-09-14T08:00:00Z", "body": "Cache per pier." },
            { "created": "2026-09-16T10:00:00Z",
              "body": "Test in airplane mode after the 16:40 sailing. Keep the last update time visible." },
        ],
    })
}

/// The approved lines (`docs/maintainers/terminal-style.md`): what decides, on
/// one line, then the latest annotation with its clock.
#[test]
fn the_text_opens_as_the_approved_capture_does() {
    let mut task = ferry();
    task["blocked"] = json!(false);
    task["estimate"] = json!(null);
    let lines = text(&task, 69, false);
    assert_eq!(
        lines[..5],
        [
            "Pending  /  harbor  /  due 17:00 UTC",
            "",
            "Latest annotation    10:00 UTC",
            "Test in airplane mode after the 16:40 sailing. Keep the last update",
            "time visible.",
        ]
    );
}

/// What decides comes first and the bookkeeping last (task #68).
#[test]
fn the_dates_come_after_everything_that_decides() {
    let lines = text(&ferry(), 60, false);
    let at = |words: &str| {
        let found = lines.iter().position(|l| l.contains(words));
        found.unwrap_or_else(|| panic!("{words:?} is missing: {lines:#?}"))
    };
    let order = [
        at("Pending"),
        at("Blocked by #40"),
        at("Latest annotation"),
        at("Checks    1 of 2 passed"),
        at("tracked"),
        at("Annotation 1"),
        at("created"),
        at("modified"),
    ];
    assert!(order.is_sorted(), "{order:?} {lines:#?}");
    assert!(
        lines[at("1 [x] Opens")..at("2 [ ] Says")].len() == 2,
        "{lines:#?}"
    );
}

/// Every fact `tasqx show` names is in the text: one walk feeds both, and this
/// holds the reader to it.
#[test]
fn no_fact_of_the_detail_is_left_out() {
    let ctx = Ctx::new(theme::load("slate", None), Caps::PLAIN);
    let whole = text(&ferry(), 60, false).join(" ").to_lowercase();
    for row in render::detail_rows(&ctx, &ferry(), now()) {
        for word in row.value.to_lowercase().split_whitespace() {
            // `(in 5 hours)` is said by the row's own right edge, and the
            // reader spells the separator as its terminal can.
            let skipped = ["(in", "5", "hours)", "today", "·"].contains(&word);
            assert!(skipped || whole.contains(word), "{}: {word:?}", row.label);
        }
    }
}

/// No line is wider than the sheet and no word is lost to the wrap, a URL and
/// two-cell characters included.
#[test]
fn every_line_fits_its_sheet() {
    let mut task = ferry();
    let url = format!("https://example.org/{}", "a".repeat(120));
    let body = format!("{url} \u{65e5}\u{672c}\u{8a9e}\u{306e}\u{6642}\u{523b}\u{8868} end");
    task["annotations"][1]["body"] = json!(body);
    task["project"] = json!("a-project-with-a-name-longer-than-the-window");
    for width in 24..=88 {
        let lines = text(&task, width, true);
        for line in &lines {
            assert!(cells(line) <= width, "{width}: {line:?}");
        }
        assert!(lines.concat().contains(&url), "{width}: {lines:#?}");
    }
}

/// The title is said again only when the row above had to cut it: the task is
/// never on screen twice.
#[test]
fn the_title_is_in_the_text_only_when_the_row_cut_it() {
    let title = "Keep the last ferry timetable available offline";
    assert!(!text(&ferry(), 60, false).concat().contains(title));
    assert_eq!(text(&ferry(), 60, true)[0], title);
}

/// D19: a ratatui cell is written to the terminal verbatim, so every string
/// `task.get` brings is sanitised before it is drawn.
#[test]
fn no_control_byte_of_the_store_reaches_the_screen() {
    let bad = |s: &str| json!(format!("{s}\u{1b}]0;pwned\u{7}gone\u{1b}[2J"));
    let mut task = ferry();
    task["title"] = bad("title");
    task["project"] = bad("harbor");
    task["tags"] = json!([bad("tag")]);
    task["unmet_blockers"][0]["title"] = bad("blocker");
    task["checks"][0]["body"] = bad("check");
    task["annotations"][1]["body"] = bad("note");
    let all = text(&task, 60, true).concat();
    assert!(!all.contains('\u{1b}') && !all.contains('\u{7}'), "{all:?}");
    assert!(all.contains("gone"), "{all:?}");
}

/// The overdue deadline is the one that carries the overdue colour, and a task
/// whose blockers are done is not called blocked (D145).
#[test]
fn a_satisfied_edge_is_not_a_blocker() {
    let mut task = ferry();
    task["blocked"] = json!(false);
    task["unmet_blockers"] = json!([]);
    let lines = text(&task, 60, false);
    assert!(!lines.concat().contains("Blocked"), "{lines:#?}");
    assert!(lines
        .iter()
        .any(|l| l.contains("depends on") && l.contains("#40")));
}

/// Over every list height, row and text length: the task stays whole on screen,
/// the reader never runs past the list, the list moves only when the lines
/// under the task are too few, and then by no more than that.
#[test]
fn the_list_moves_only_as_far_as_the_text_needs() {
    for height in 4..=40usize {
        for own in 1..=(height / 2 + 1) {
            for above in 0..=(height - own) {
                check_places(height, above, own);
            }
        }
    }
}

fn check_places(height: usize, above: usize, own: usize) {
    for body in [1usize, 3, 9, 20, 80] {
        check_place(height, above, own, body);
    }
}

fn check_place(height: usize, above: usize, own: usize, body: usize) {
    let p = place(height, above, own, body);
    let at = format!("{height} {above} {own} {body}: {p:?}");
    let below = height - above - own;
    assert!(p.shift <= above, "the task left the screen: {at}");
    assert!(above - p.shift + own + p.rows <= height, "{at}");
    assert!(p.view >= 1 && p.gap + p.view <= p.rows, "{at}");
    if below >= body + 2 || below * 2 >= height {
        assert_eq!(p.shift, 0, "the row moved with room under it: {at}");
    }
    // It ends on the list's last line: a line less would show less.
    assert!(
        p.shift == 0 || above - p.shift + own + p.rows == height,
        "{at}"
    );
}

/// Near the bottom a text that fits in two thirds of the list is shown whole.
#[test]
fn a_short_text_on_the_last_row_is_shown_whole() {
    let p = place(17, 15, 2, 10);
    assert_eq!((p.view, p.shift), (10, 12), "{p:?}");
    let p = place(17, 7, 2, 10);
    assert_eq!((p.view, p.shift), (10, 4), "{p:?}");
}

/// Task #262: without Unicode the marks tasqx puts between its words are
/// ASCII, and the same marks in a name, a title or a status stay as typed.
#[test]
fn ascii_replaces_the_marks_of_tasqx_and_no_typed_one() {
    let mut task = ferry();
    task["claimed_by"] = json!("mcp:a · until b — c");
    task["claim_expires"] = json!("2026-09-16T13:00:00Z");
    task["unmet_blockers"][0]["title"] = json!("Pier · east — west");
    task["git_refs"] = json!([{ "kind": "pr", "ref": "x/y#1", "state": "open" }]);
    let all = text(&task, 88, false).join("\n");
    for said in [
        "claimed by mcp:a · until b — c - until 13:00",
        "Blocked by #40 - Pier · east — west",
        "pr x/y#1 - open",
    ] {
        assert!(all.contains(said), "{said:?} is missing:\n{all}");
    }
    task["status"] = json!("half — done");
    task["status_unrecognized"] = json!(true);
    let all = text(&task, 88, false).join("\n");
    let said = "half — done  (unrecognized - not one of ";
    assert!(all.contains(said), "{said:?} is missing:\n{all}");
}
