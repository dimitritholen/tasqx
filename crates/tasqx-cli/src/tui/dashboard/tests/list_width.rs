//! D313: the list keeps the full width, and the metrics move below it or onto its
//! closing rule.

use ratatui::buffer::Buffer;
use ratatui::crossterm::event::KeyCode;

use super::{
    all_panels, all_text, ascii_caps, caps, draw_at, harbor, harbor_app, harbor_in, key, rows_of,
    rule_row, settle, LONG_TITLE,
};
use crate::tui::dashboard::model::PanelId;
use crate::tui::dashboard::App;

/// How much of [`LONG_TITLE`] a frame shows: the longest prefix on any row.
fn title_shown(buf: &Buffer) -> usize {
    let words: Vec<&str> = LONG_TITLE.split(' ').collect();
    (1..=words.len())
        .rev()
        .find(|n| {
            let prefix = words[..*n].join(" ");
            rows_of(buf).iter().any(|r| r.contains(&prefix))
        })
        .map(|n| words[..n].join(" ").len())
        .unwrap_or(0)
}

#[test]
fn at_120_by_36_the_list_has_the_full_width_and_the_metrics_sit_under_it() {
    let a = harbor_app();
    let buf = draw_at(&a, 120, 36, &caps());
    let text = all_text(&buf);
    let tasks = rule_row(&buf, "TASKS").unwrap_or_else(|| panic!("TASKS has a rule:\n{text}"));
    let projects =
        rule_row(&buf, "PROJECTS").unwrap_or_else(|| panic!("PROJECTS has a rule:\n{text}"));
    assert!(tasks < projects, "PROJECTS sits under the list:\n{text}");
    for m in ["BURNDOWN", "PULSE", "EFFORT", "TOKENS"] {
        let row = rule_row(&buf, m).unwrap_or_else(|| panic!("{m} is on screen:\n{text}"));
        assert!(row > projects, "{m} sits under PROJECTS:\n{text}");
        assert_eq!(
            Some(row),
            rule_row(&buf, "BURNDOWN"),
            "the four metrics share one band:\n{text}"
        );
    }
    assert!(
        text.contains(LONG_TITLE),
        "at 120 columns the whole title is on screen:\n{text}"
    );
}

#[test]
fn widening_from_80_columns_never_shortens_a_task_title() {
    for h in [24u16, 36] {
        let mut last = 0;
        for w in 80..=200u16 {
            let a = harbor_app();
            let shown = title_shown(&draw_at(&a, w, h, &caps()));
            assert!(
                shown >= last,
                "at {w}x{h} the title shows {shown} cells, {last} one column narrower"
            );
            last = shown;
        }
    }
}

#[test]
fn at_80_by_24_the_closing_rule_names_the_busiest_project_and_the_metrics() {
    let a = harbor_app();
    let buf = draw_at(&a, 80, 24, &caps());
    let rule = &rows_of(&buf)[22];
    assert!(rule.contains("[2] harbor"), "the project summary: {rule}");
    assert!(rule.contains("14 open"), "with its totals: {rule}");
    assert!(
        rule.contains("[3–7] metrics"),
        "and the way to the metrics: {rule}"
    );
}

#[test]
fn at_56_by_16_the_closing_rule_shows_the_visible_range() {
    let mut a = harbor_app();
    let buf = draw_at(&a, 56, 16, &caps());
    let rule = rows_of(&buf)[14].clone();
    assert!(rule.contains(" of 15"), "the visible range: {rule}");
    assert!(
        rule.starts_with("├─ 1–") || rule.contains("─ 1–"),
        "from the top: {rule}"
    );
    assert!(
        rule.contains("[2] projects"),
        "and where projects are: {rule}"
    );
    settle(&mut a, 56, 16);
    for _ in 0..14 {
        a.on_key(key(KeyCode::Char('j')));
    }
    let rule = rows_of(&draw_at(&a, 56, 16, &caps()))[14].clone();
    assert!(
        rule.contains("–15 of 15"),
        "the range follows the cursor: {rule}"
    );
}

#[test]
fn at_56_columns_a_digit_brings_its_panel_into_the_lists_space() {
    let mut a = harbor_app();
    settle(&mut a, 56, 16);
    a.on_key(key(KeyCode::Char('j')));
    a.on_key(key(KeyCode::Char('j')));
    let cursor = a.cursor_of(PanelId::Tasks);

    a.on_key(key(KeyCode::Char('2')));
    assert_eq!(a.focus(), PanelId::Projects, "{}", a.status_line());
    let buf = draw_at(&a, 56, 16, &caps());
    let text = all_text(&buf);
    assert!(
        rule_row(&buf, "PROJECTS").is_some(),
        "PROJECTS takes over:\n{text}"
    );
    assert!(
        rule_row(&buf, "TASKS").is_none(),
        "in the list's place:\n{text}"
    );
    assert!(
        text.contains("harbor") && text.contains("work"),
        "totals:\n{text}"
    );
    assert!(text.contains("most urgent"), "and what is waiting:\n{text}");
    assert!(text.contains("#42"), "the most urgent task first:\n{text}");

    a.on_key(key(KeyCode::Char('3')));
    let text = all_text(&draw_at(&a, 56, 16, &caps()));
    assert!(
        text.contains("BURNDOWN"),
        "3 brings in the burndown:\n{text}"
    );

    a.on_key(key(KeyCode::Char('1')));
    assert_eq!(
        a.cursor_of(PanelId::Tasks),
        cursor,
        "1 comes back to the same row"
    );
}

#[test]
fn the_sort_and_refresh_cues_sit_on_the_lists_rule() {
    let mut a = harbor_app();
    let buf = draw_at(&a, 120, 36, &caps());
    let row = &rows_of(&buf)[rule_row(&buf, "TASKS").unwrap()];
    assert!(row.contains("by urgency · auto-refresh on"), "{row}");
    a.on_key(key(KeyCode::Char('s')));
    a.on_key(key(KeyCode::Char('R')));
    let buf = draw_at(&a, 56, 16, &caps());
    let row = &rows_of(&buf)[rule_row(&buf, "TASKS").unwrap()];
    assert!(row.contains("due"), "the new order at 56 columns: {row}");
    assert!(
        row.contains("auto-refresh off"),
        "and the refresh state: {row}"
    );
}

/// An overlong project summary gives way to `[2] projects` rather than
/// pushing the metric shortcut off the rule with it.
#[test]
fn a_long_project_name_falls_back_to_the_short_cue_and_keeps_the_metrics() {
    let name = "a-project-name-long-enough-to-crowd-the-closing-rule";
    let a = App::new(harbor_in(name), all_panels(), 7, true);
    let buf = draw_at(&a, 80, 24, &caps());
    let rule = &rows_of(&buf)[22];
    assert!(rule.contains("[2] projects"), "the short cue: {rule}");
    assert!(rule.contains("[3–7] metrics"), "the metrics stay: {rule}");
}

/// Metrics that are not a run of digits are listed, never spanned: a range
/// would offer the digits of panels the configuration left out.
#[test]
fn sparse_metrics_are_listed_by_their_own_digits() {
    let a = App::new(
        harbor(),
        vec![PanelId::Tasks, PanelId::Burndown, PanelId::Tokens],
        7,
        true,
    );
    let buf = draw_at(&a, 80, 24, &caps());
    let rule = &rows_of(&buf)[22];
    assert!(rule.contains("[3,6] metrics"), "the two digits: {rule}");
    assert!(!rule.contains("3–6"), "no range over 4 and 5: {rule}");
}

#[test]
fn the_closing_rule_is_ascii_on_an_ascii_terminal() {
    let a = harbor_app();
    let buf = draw_at(&a, 80, 24, &ascii_caps());
    let rule = &rows_of(&buf)[22];
    assert!(rule.is_ascii(), "{rule}");
    assert!(rule.contains("[3-7] metrics"), "{rule}");
    assert!(rule.contains(" of 15"), "{rule}");
}
