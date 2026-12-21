//! D318: the burndown and the heatmap, which draw days.

use super::{
    all_panels, ascii_caps, body_lines, caps, chart_body, chart_store, chart_stores, dash, strings,
};
use crate::theme::Caps;
use crate::tui::dashboard::model::{Dashboard, PanelId};
use crate::tui::dashboard::{model, panels, App};

/// Scope is what is open plus what got done in the window, on every day of
/// it, and the figures under the plot are the last day's.
#[test]
fn the_burndown_shows_scope_above_open_by_what_got_done() {
    // Three done: today, two days ago, and before the window opened.
    let d = chart_store(&[0, 2, 9], 4, 20, 7);
    let open: Vec<u32> = d.burndown.series.iter().map(|p| p.remaining).collect();
    assert_eq!(open, [4, 4, 4, 5, 4, 5, 4]);
    assert_eq!(d.burndown.scope, [4, 4, 4, 5, 5, 6, 6]);
    let lines = strings(&chart_body(
        PanelId::Burndown,
        &d,
        (60, 9),
        "slate",
        &caps(),
        true,
    ));
    let foot = lines.last().unwrap();
    assert!(foot.contains("⠶⠶ open 4  ⠒⠒ scope 6 +2 · done 2"), "{foot}");
    assert!(
        lines[7].contains("└30 Jul ─") && lines[7].ends_with("─ today"),
        "{lines:#?}"
    );
}

/// A store's first day: the days before it are blank and say so, and nothing
/// is compared with a week that was never recorded.
#[test]
fn days_nobody_recorded_are_missing_and_never_zero() {
    let d = chart_store(&[], 2, 0, 7);
    assert_eq!(d.burndown.known_from, Some(6));
    assert_eq!(
        d.pulse.done_days,
        [None, None, None, None, None, None, Some(0)]
    );
    assert_eq!(d.pulse.done_before, None);
    let text = |id, w| strings(&chart_body(id, &d, (w, 9), "slate", &caps(), true)).join("\n");
    let burn = text(PanelId::Burndown, 60);
    assert!(burn.contains("no tasks before 5 Aug"), "{burn}");
    // The one recorded day's mark, and no line along the zero before it.
    let drawn = burn.lines().take(7).collect::<String>();
    let marks = drawn
        .chars()
        .filter(|c| ('\u{2800}'..='\u{28ff}').contains(c));
    assert_eq!(marks.count(), 1, "{burn}");
    let pulse = text(PanelId::Pulse, 60);
    assert!(
        pulse.contains("first weeks") && !pulse.contains('%'),
        "{pulse}"
    );
    let act = text(PanelId::Activity, 60);
    assert!(act.starts_with("nothing done since 5 Aug"), "{act}");
    // One day done, one before it with nothing: two marks, the rest blank.
    let d = chart_store(&[0], 1, 1, 7);
    let act = strings(&chart_body(
        PanelId::Activity,
        &d,
        (60, 9),
        "slate",
        &caps(),
        true,
    ));
    let grid = act[1..8].join("");
    assert_eq!(
        (grid.matches('·').count(), grid.matches('■').count()),
        (1, 1),
        "{act:#?}"
    );
    assert!(act[8].contains("1 done since 4 Aug"), "{act:#?}");

    // An empty store draws no chart at all.
    let none = chart_store(&[], 0, 0, 7);
    for id in [PanelId::Burndown, PanelId::Activity, PanelId::Effort] {
        let t = strings(&chart_body(id, &none, (60, 9), "slate", &caps(), true)).join("\n");
        assert_eq!(t.lines().count(), 1, "{id:?}: {t}");
    }
}

/// The day a square stands for: the newest week on the right, Monday on top,
/// today in its own weekday's row and nothing after it.
#[test]
fn the_heatmap_puts_a_day_in_its_week_and_weekday() {
    // Today is a Wednesday. Done: yesterday, and Monday of last week.
    let d = chart_store(&[1, 9], 1, 200, 7);
    let rows = strings(&chart_body(
        PanelId::Activity,
        &d,
        (60, 9),
        "slate",
        &caps(),
        true,
    ));
    let at = |r: usize| -> Vec<char> { rows[r].chars().skip(4).step_by(2).collect() };
    let weeks = at(1).len();
    assert_eq!(
        at(1)[weeks - 2],
        '■',
        "Monday of last week:\n{}",
        rows.join("\n")
    );
    assert_eq!(
        at(2)[weeks - 1],
        '■',
        "yesterday, a Tuesday:\n{}",
        rows.join("\n")
    );
    assert_eq!(at(3)[weeks - 1], '·', "today, nothing done yet");
    assert_eq!(at(4).get(weeks - 1), Some(&' '), "tomorrow is blank");
    assert_eq!(
        rows.join("").matches('■').count(),
        2 + 4,
        "two days and the key"
    );
    assert!(
        rows[0].contains("Jun") && rows[0].contains("Jul"),
        "{}",
        rows[0]
    );
}

/// Without braille the open work is a solid area, and the figures' key shows
/// the marks the plot is made of.
#[test]
fn a_terminal_without_braille_gets_the_solid_area() {
    let d = chart_stores().remove(3).1;
    let text = |caps: &Caps, braille| {
        strings(&chart_body(
            PanelId::Burndown,
            &d,
            (60, 9),
            "slate",
            caps,
            braille,
        ))
        .join("\n")
    };
    let braille = |t: &str| t.chars().any(|c| ('\u{2800}'..='\u{28ff}').contains(&c));
    assert!(braille(&text(&caps(), true)));
    let half = text(&caps(), false);
    assert!(
        !braille(&half) && half.contains("█ open") && half.contains("▀ scope"),
        "{half}"
    );
    let ascii = text(&ascii_caps(), true);
    assert!(
        ascii.contains("# open") && ascii.contains("- scope"),
        "{ascii}"
    );
}

/// A store's first day: whatever the width, the words beside the point agree
/// with it, and where there is room they say its number.
#[test]
fn the_first_days_note_never_contradicts_the_point() {
    let d = chart_store(&[], 4, 0, 7);
    let mut labelled = 0;
    for w in 20..=130u16 {
        for braille in [true, false] {
            let t = strings(&chart_body(
                PanelId::Burndown,
                &d,
                (w, 7),
                "slate",
                &caps(),
                braille,
            ));
            let plot = t[..5].join("\n");
            assert!(!plot.contains("no tasks yet"), "{w}:\n{plot}");
            labelled += usize::from(plot.contains("4 open"));
        }
    }
    assert!(labelled > 150, "labelled at {labelled} of 222");
}

/// A chart with nothing or next to nothing to draw leaves its rows to the
/// list.
#[test]
fn an_empty_or_short_history_asks_for_the_rows_it_uses() {
    let ask = |d: &Dashboard| {
        [PanelId::Burndown, PanelId::Activity].map(|id| model::demand(d, id, false))
    };
    let list = |d: Dashboard| {
        let a = App::new(d, all_panels(), 7, true);
        let s = a.screen(120, 36).unwrap();
        s.placement(PanelId::Tasks).unwrap().h - 1
    };
    assert_eq!(ask(&chart_store(&[], 0, 0, 7)), [2, 2], "no tasks");
    assert_eq!(ask(&chart_store(&[], 2, 0, 7)), [5, 2], "the first day");
    assert_eq!(ask(&chart_store(&[0, 1], 2, 1, 7)), [5, 3], "the second");
    let busy = || chart_store(&(0..90).collect::<Vec<_>>(), 60, 40, 7);
    assert_eq!(ask(&busy()), [12, 9]);
    let empty = list(chart_store(&[], 0, 0, 7));
    assert!(empty >= 24, "an empty store's list has {empty}");
    let full = list(busy());
    assert!(full >= 16, "a full store's list has {full}");
}

/// A metric band three rows tall still says the history was clipped.
#[test]
fn a_three_row_burndown_still_says_its_history_is_clipped() {
    let mut d = dash();
    assert!(!d.burndown.series.is_empty(), "the fixture has a burndown");
    d.burndown.truncated = true;
    for h in 3..=8u16 {
        let lines = body_lines(
            PanelId::Burndown,
            &d,
            30,
            h,
            panels::Cursor {
                row: 0,
                shown: false,
            },
        );
        let text = lines.join("\n");
        assert!(text.contains("clipped"), "at {h} rows:\n{text}");
        assert!(lines.len() <= h as usize, "at {h} rows:\n{text}");
    }
}
