//! The card `enter` opens over the dashboard.

use ratatui::crossterm::event::KeyCode;
use serde_json::json;

use super::{all_panels, all_text, app, blocked_card, caps, draw_at, key};
use crate::tui::dashboard::keys::DETAIL_KEYS;
use crate::tui::dashboard::{model, App};

/// `task.get` brings strings the dashboard has never held before, and every one
/// of them is sanitised where it is constructed (D19).
///
/// Annotation bodies and tag names come back from this call and from no other,
/// so `Task::from_json`'s existing care buys them nothing. A ratatui cell is
/// written to the terminal verbatim: an unsanitised body is a title-rewrite and
/// a cleared screen, the exact defect D19 was raised for on `report --html`.
#[test]
fn the_detail_card_sanitises_every_string_task_get_adds() {
    let hostile = "\u{1b}]0;pwned\u{7}gone\u{1b}[2J";
    let card = model::TaskDetail::from_json(&json!({
        "short_id": 42, "id": "019fd213-0000-7000-8000-000000000042",
        "title": format!("title{hostile}"), "project": format!("proj{hostile}"),
        "status": "pending", "priority": "H", "urgency": 3.5, "blocked": true,
        "created": "2026-08-01T09:00:00Z", "modified": "2026-08-01T09:00:00Z",
        "due": null, "scheduled": null, "wait": null, "remind": null,
        "estimate": "PT2H", "tracked": "PT1H", "recurrence": null,
        "completed": null, "active_since": null, "_rev": 1,
        "depends_on": [7, 9],
        "tags": [format!("tag{hostile}")],
        "annotations": [{
            "created": "2026-08-02T09:00:00Z",
            "body": format!("note{hostile}")
        }],
    }))
    .expect("a full task.get payload must parse");

    let every: String = std::iter::once(card.title().to_string())
        .chain(card.project().map(str::to_string))
        .chain(card.tags().iter().cloned())
        .chain(card.annotations().iter().map(|a| a.body.clone()))
        .collect();
    assert!(
        !every.contains('\u{1b}') && !every.contains('\u{7}'),
        "a control byte survived into a card the terminal draws verbatim: {every:?}"
    );
    assert!(
        every.contains("gone"),
        "sanitising must strip the control bytes, not the text: {every:?}"
    );
    assert_eq!(
        card.depends_on(),
        [7, 9],
        "depends_on is what BLOCKED needs"
    );
}

/// BLOCKED can finally answer "why".
///
/// `depends_on` lives on `task.get` alone, so until this overlay the panel
/// could name forty blocked tasks and no cause for any of them. That is what
/// makes it worth a panel.
#[test]
fn the_detail_overlay_answers_why_a_task_is_blocked() {
    let mut a = app();
    a.observe(&all_panels(), false);
    a.on_key(key(KeyCode::Char('1')));
    a.show_detail(blocked_card());

    let text = all_text(&draw_at(&a, 120, 32, &caps()));
    let cause = text
        .lines()
        .find(|l| l.contains("blocked by"))
        .unwrap_or_else(|| panic!("the overlay never says what blocks it:\n{text}"));
    assert!(
        cause.contains("#1") && cause.contains("#3"),
        "both blockers must be named on that line, got {cause:?}"
    );
    for probe in ["#2", "the blocked one", "work", "api", "the API freeze"] {
        assert!(
            text.contains(probe),
            "{probe:?} is missing from the card:\n{text}"
        );
    }
    // #228.11 / D302: how the card closes is on the strip, from the card's
    // own key table, not a line inside the card.
    let bottom = text.lines().last().unwrap_or_default();
    assert!(
        bottom.contains("esc back"),
        "the strip must say how the card actually closes, got {bottom:?}:\n{text}"
    );
}

/// #89 / D145: `blocked` is exactly `unmet_blockers` non-empty, and the
/// overlay must agree — `depends_on` alone keeps every edge a task ever had,
/// done blockers included, so it can never be the source for a red "blocked
/// by" line.
#[test]
fn a_done_task_with_a_satisfied_edge_shows_no_blocked_by() {
    let card = model::TaskDetail::from_json(&json!({
        "short_id": 2, "id": "019fd213-0000-7000-8000-000000000002",
        "title": "the done one", "project": "work",
        "status": "done", "priority": "M", "urgency": 2.0, "blocked": false,
        "created": "2026-08-01T09:00:00Z", "modified": "2026-08-01T09:00:00Z",
        "due": null, "scheduled": null, "wait": null,
        "estimate": "PT2H", "tracked": "PT0S", "recurrence": null,
        "completed": "2026-08-03T09:00:00Z", "active_since": null,
        "depends_on": [1],
        "unmet_blockers": [],
        "tags": [],
        "annotations": [],
    }))
    .expect("the fixture payload must parse");

    let mut a = app();
    a.observe(&all_panels(), false);
    a.show_detail(card);
    let text = all_text(&draw_at(&a, 120, 32, &caps()));
    assert!(
        !text.contains("blocked by"),
        "a done task must not be shown as blocked, even with a recorded edge:\n{text}"
    );
}

/// #89 / D145: an open task whose sole blocker already finished is not
/// blocked either — `blocked` says so, and `unmet_blockers` is empty even
/// though `depends_on` still names the edge.
#[test]
fn an_open_task_whose_blocker_is_done_shows_no_blocked_by() {
    let card = model::TaskDetail::from_json(&json!({
        "short_id": 2, "id": "019fd213-0000-7000-8000-000000000002",
        "title": "waiting on nothing now", "project": "work",
        "status": "pending", "priority": "M", "urgency": 2.0, "blocked": false,
        "created": "2026-08-01T09:00:00Z", "modified": "2026-08-01T09:00:00Z",
        "due": null, "scheduled": null, "wait": null,
        "estimate": "PT2H", "tracked": "PT0S", "recurrence": null,
        "completed": null, "active_since": null,
        "depends_on": [1],
        "unmet_blockers": [],
        "tags": [],
        "annotations": [],
    }))
    .expect("the fixture payload must parse");

    let mut a = app();
    a.observe(&all_panels(), false);
    a.show_detail(card);
    let text = all_text(&draw_at(&a, 120, 32, &caps()));
    assert!(
        !text.contains("blocked by"),
        "a satisfied edge must not read as blocked:\n{text}"
    );
}

/// #89 / D145: the counter-case — an open blocker still must print the red
/// line, so the fix above cannot have been to just stop drawing it.
#[test]
fn an_open_task_with_an_open_blocker_still_shows_blocked_by() {
    let card = model::TaskDetail::from_json(&json!({
        "short_id": 2, "id": "019fd213-0000-7000-8000-000000000002",
        "title": "still waiting", "project": "work",
        "status": "pending", "priority": "M", "urgency": 2.0, "blocked": true,
        "created": "2026-08-01T09:00:00Z", "modified": "2026-08-01T09:00:00Z",
        "due": null, "scheduled": null, "wait": null,
        "estimate": "PT2H", "tracked": "PT0S", "recurrence": null,
        "completed": null, "active_since": null,
        "depends_on": [1],
        "unmet_blockers": [{ "short_id": 1, "title": "the open blocker" }],
        "tags": [],
        "annotations": [],
    }))
    .expect("the fixture payload must parse");

    let mut a = app();
    a.observe(&all_panels(), false);
    a.show_detail(card);
    let text = all_text(&draw_at(&a, 120, 32, &caps()));
    let cause = text
        .lines()
        .find(|l| l.contains("blocked by"))
        .unwrap_or_else(|| panic!("an open blocker must still be named:\n{text}"));
    assert!(
        cause.contains("#1"),
        "the blocker id must be named, got {cause:?}"
    );
}

/// #228.11: an annotation longer than the frame used to be cut with `…`,
/// which is exactly where the answer to "why is this blocked" tended to live
/// (the audit's own repro: a 7-annotation task where every one was cut at 78
/// columns). It must wrap onto more lines instead, in full.
#[test]
fn a_long_annotation_wraps_instead_of_being_cut() {
    let long_body = "one two three four five six seven eight nine ten eleven \
                      twelve thirteen fourteen fifteen sixteen seventeen eighteen";
    let card = model::TaskDetail::from_json(&json!({
        "short_id": 9, "id": "019fd213-0000-7000-8000-000000000009",
        "title": "long note", "project": "work",
        "status": "pending", "priority": "M", "urgency": 2.0, "blocked": false,
        "created": "2026-08-01T09:00:00Z", "modified": "2026-08-01T09:00:00Z",
        "due": null, "scheduled": null, "wait": null,
        "estimate": null, "tracked": "PT0S", "recurrence": null,
        "completed": null, "active_since": null,
        "depends_on": [],
        "tags": [],
        "annotations": [{ "created": "2026-08-02T09:00:00Z", "body": long_body }],
    }))
    .expect("fixture parses");

    let mut a = app();
    a.observe(&all_panels(), false);
    a.show_detail(card);
    let text = all_text(&draw_at(&a, 120, 32, &caps()));
    assert!(
        text.contains("eighteen"),
        "the tail of a long annotation must survive, not be cut with …:\n{text}"
    );
    // Inside the card only: the panels behind it cut their own lines.
    let card_rows: Vec<&str> = text
        .lines()
        .filter(|r| r.contains("2026-08-02") || r.contains("thirteen"))
        .collect();
    assert!(
        card_rows.iter().all(|r| !r.contains('…')),
        "wrapping, not truncation, is the fix — no ellipsis should appear:\n{text}"
    );
}

/// #228.11: `j` inside the detail overlay used to close it — the same
/// slot-sharing mistake as `config edit`'s status line. It must scroll
/// instead, and only esc/`q`/ctrl-c may close it.
#[test]
fn j_and_k_scroll_the_detail_overlay_instead_of_closing_it() {
    let mut a = app();
    a.observe(&all_panels(), false);
    a.show_detail(blocked_card());
    assert_eq!(a.detail_scroll(), 0);

    a.on_key(key(KeyCode::Char('j')));
    assert!(a.detail_open(), "j must not close the overlay");
    assert_eq!(a.detail_scroll(), 1, "j must scroll it down");

    a.on_key(key(KeyCode::Char('k')));
    assert_eq!(a.detail_scroll(), 0, "k must scroll it back up");

    // A floor, not a panic: k at 0 must not underflow.
    a.on_key(key(KeyCode::Char('k')));
    assert_eq!(a.detail_scroll(), 0);

    assert_eq!(a.on_key(key(KeyCode::Esc)), None);
    assert!(!a.detail_open(), "esc must still close it");
}

/// While a card is open the strip names the card's keys, not the
/// dashboard's: `p` or `s` would do nothing there.
#[test]
fn the_card_replaces_the_dashboard_keys_on_the_strip() {
    let mut a = app();
    a.observe(&all_panels(), false);
    let strip = |a: &App| {
        let text = all_text(&draw_at(a, 100, 30, &caps()));
        text.lines().last().unwrap().to_string()
    };
    let before = strip(&a);
    assert!(before.contains("p pick"), "{before}");
    a.show_detail(blocked_card());
    let open = strip(&a);
    assert!(
        open.contains("j/k scroll") && open.contains("esc back") && open.contains("? keys"),
        "{open}"
    );
    assert!(
        !open.contains("p pick") && !open.contains("auto-refresh"),
        "{open}"
    );
}

/// D302: the card's table, which the strip shows while a card is open,
/// agrees with what the card answers, both ways.
#[test]
fn the_card_s_key_table_and_its_handler_agree() {
    let make = || {
        let mut a = app();
        a.show_detail(blocked_card());
        a.on_key(key(KeyCode::Char('j')));
        a
    };
    let state = |a: &App| (a.detail_open(), a.detail_scroll, a.help_open());
    crate::tui::testing::assert_table_agrees(
        "card",
        DETAIL_KEYS,
        crate::tui::testing::Input::Keys,
        &|ev| {
            let mut a = make();
            let before = state(&a);
            let action = a.on_key(ev);
            action.is_some() || state(&a) != before
        },
    );
}

/// D302: the card leaves the bottom row to the key strip. A card whose
/// annotations ran past the window used to draw over it, hiding `? keys` and
/// `esc back`, and a short one carried its own `esc/q` line beside the strip's.
#[test]
fn a_tall_card_leaves_the_key_strip_on_the_bottom_row() {
    let notes: Vec<_> = (0..30)
        .map(|i| json!({ "created": "2026-08-02T09:00:00Z", "body": format!("note number {i}") }))
        .collect();
    let tall = model::TaskDetail::from_json(&json!({
        "short_id": 9, "id": "019fd213-0000-7000-8000-000000000009",
        "title": "many notes", "project": "work",
        "status": "pending", "priority": "M", "urgency": 2.0, "blocked": false,
        "created": "2026-08-01T09:00:00Z", "modified": "2026-08-01T09:00:00Z",
        "due": null, "scheduled": null, "wait": null,
        "estimate": null, "tracked": "PT0S", "recurrence": null,
        "completed": null, "active_since": null,
        "depends_on": [], "tags": [], "annotations": notes,
    }))
    .expect("fixture parses");
    // Scrolling stops at the last line the window can show: one `k` from
    // there moves the card at once, however many `j`s came first.
    {
        let mut a = app();
        a.observe(&all_panels(), false);
        a.show_detail(tall.clone());
        draw_at(&a, 60, 20, &caps());
        for _ in 0..40 {
            a.on_key(key(KeyCode::Char('j')));
        }
        let floor = all_text(&draw_at(&a, 60, 20, &caps()));
        a.on_key(key(KeyCode::Char('k')));
        let up = all_text(&draw_at(&a, 60, 20, &caps()));
        assert_ne!(floor, up, "one k from the bottom must move the card");
    }
    for card in [tall, blocked_card()] {
        let mut a = app();
        a.observe(&all_panels(), false);
        a.show_detail(card);
        for scrolls in [0, 40] {
            for _ in 0..scrolls {
                a.on_key(key(KeyCode::Char('j')));
            }
            let text = all_text(&draw_at(&a, 60, 20, &caps()));
            let bottom = text.lines().last().unwrap_or_default();
            assert!(
                bottom.contains("? keys") && bottom.contains("esc back"),
                "the bottom row must stay the strip, got {bottom:?}:\n{text}"
            );
            assert_eq!(
                text.matches("esc").count(),
                1,
                "the card must not name its close key a second time:\n{text}"
            );
        }
    }
}
