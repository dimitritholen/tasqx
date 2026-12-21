//! The drawn chart and its sentence.

use super::*;
use jiff::ToSpan;

use crate::chart::burndown::RemainingPoint;
use crate::chart::step_line::{plot_step_line, LineGlyphs};
use crate::chart::test_support::anchor;
use crate::theme::Ctx;

/// #54: the axis ends were the one date on the chart screens still spelled
/// in ISO, beside `list` and `agenda` saying `15 Aug` (D133).
#[test]
fn burndown_axis_ends_use_calendar_words() {
    let day = |y: i16, m: i8, d: i8| jiff::civil::date(y, m, d);
    let same = axis_labels(day(2026, 8, 15), day(2026, 9, 13), 60, true);
    assert!(
        same.starts_with("15 Aug") && same.ends_with("13 Sep"),
        "{same:?}"
    );
    let across = axis_labels(day(2025, 12, 20), day(2026, 1, 10), 60, true);
    assert!(
        across.starts_with("20 Dec 25") && across.ends_with("10 Jan"),
        "a first day outside the last day's year carries its year: {across:?}"
    );
}

/// More days than columns: each column takes its bucket's LAST value.
///
/// A burndown reads "as of this column". Averaging a bucket blurs the drop
/// that ended it into the plateau before it, which is the one event in the
/// window a reader is looking for.
#[test]
fn a_window_longer_than_the_terminal_shows_each_bucket_as_it_ended() {
    let g = LineGlyphs::new(true);
    // Eight days over four columns: each bucket is one 0 followed by one
    // 9, so taking the LAST value draws a line along the ceiling and
    // taking the first draws one along the floor. The two answers could
    // not look more different, which is what a guard about this needs —
    // an earlier version of this test used a series where both rules
    // happened to produce the same picture, and it passed against both.
    let values = [0, 9, 0, 9, 0, 9, 0, 9];
    let grid = plot_step_line(&values, 2, 4, 9, &g);
    let on_ceiling: Vec<bool> = (0..4).map(|x| grid[0][x] != ' ').collect();
    assert_eq!(
        on_ceiling,
        vec![true, true, true, true],
        "columns did not take their bucket's last value: {grid:?}"
    );
}

/// #167, restated for the shape that replaced the ramp: a rising burndown
/// must not flatten on a terminal without Unicode.
///
/// The original defect was an ASCII ramp of three glyphs, which collapsed
/// an 84% rise into two visually distinct bars. A step line cannot have
/// that defect by construction — its resolution is its ROW COUNT, and rows
/// are the same in both alphabets — so the guard now asserts the property
/// the ramp was supposed to have rather than the glyph count it was fixed
/// to. If the two alphabets ever disagree about a shape, that is the bug.
#[test]
fn a_rising_burndown_has_the_same_shape_without_unicode() {
    let values: Vec<u32> = (0..=10).map(|i| i * 3).collect();
    let rows_of = |unicode: bool| -> Vec<usize> {
        let g = LineGlyphs::new(unicode);
        let grid = plot_step_line(&values, 8, 22, 30, &g);
        // The row each column's line sits on, read back off the picture.
        (0..22)
            .map(|x| {
                (0..8)
                    .find(|&y| grid[y][x] != ' ')
                    .expect("every column carries the line")
            })
            .collect()
    };
    let uni = rows_of(true);
    assert_eq!(
        uni,
        rows_of(false),
        "the alphabets disagree about the shape"
    );

    // Where the line GOES is glyph-independent, so the assertion above
    // cannot fail on an alphabet alone — the thing an alphabet can lose is
    // the distinction a cell draws. A corner may collapse to `+` (ASCII has
    // no way to say which two edges it uses, and the shape survives), but a
    // run along the line and a run across it must stay tellable apart, or
    // the picture stops being readable while every row index still agrees.
    for unicode in [true, false] {
        let g = LineGlyphs::new(unicode);
        assert_ne!(
            g.horizontal, g.vertical,
            "horizontal and vertical collapsed to one glyph (unicode={unicode})"
        );
        assert_ne!(
            g.horizontal, g.ideal,
            "the data and the reference collapsed to one glyph (unicode={unicode})"
        );
    }
    let levels: std::collections::BTreeSet<usize> = uni.iter().copied().collect();
    assert!(
        levels.len() >= 6,
        "a rising series flattened into {} levels: {uni:?}",
        levels.len()
    );
    assert!(
        uni.windows(2).all(|w| w[0] >= w[1]),
        "a monotonically rising series must never dip on screen: {uni:?}"
    );
}

/// #234 item 9 mirror: burndown's "flat over 1 days" / "up N over 1 days".
#[test]
fn burndown_trend_line_singularises_one_day() {
    let ctx = Ctx::new(crate::theme::default_theme(), crate::theme::Caps::PLAIN);
    let series = [RemainingPoint {
        date: anchor(),
        remaining: 3,
    }];
    let out = render_burndown(&ctx, &series, "test", true);
    assert!(
        !out.contains("over 1 days"),
        "\"over 1 days\" is ungrammatical: {out:?}"
    );
    assert!(out.contains("over 1 day"), "expected singular: {out:?}");
}

/// #234 item 6: on a store that has never held a task at all, the
/// burndown must not invent a y-axis maximum of "1" (nothing was ever
/// plotted at that height) and must not congratulate the user with
/// "cleared" (there was never a backlog to clear).
#[test]
fn burndown_on_a_store_with_no_tasks_says_so_instead_of_inventing_an_axis() {
    let ctx = Ctx::new(crate::theme::default_theme(), crate::theme::Caps::PLAIN);
    let series: Vec<RemainingPoint> = (0..30)
        .map(|i| RemainingPoint {
            date: anchor().saturating_sub((i as i64).days()),
            remaining: 0,
        })
        .collect();
    let out = render_burndown(&ctx, &series, "all tasks", false);
    assert!(
        !out.contains("cleared"),
        "a store that never had a task was not \"cleared\": {out:?}"
    );
    assert!(
        out.contains("no open tasks yet") || out.contains("no tasks"),
        "expected a plain no-data message, got: {out:?}"
    );
}

/// #14: the trend clause and the clearing estimate must come from ONE
/// rate over the stated window, not two different windows that can
/// disagree.
///
/// This series falls 10 over its full 30-day span but is flat over its
/// last 7 days (the window the old, buggy projection used on its own) —
/// so the old code's "recent burn rate" was zero right when the headline
/// trend was falling, and it printed "not burning down" beside a falling
/// trend. Deriving both from the one 30-day rate keeps them agreeing.
#[test]
fn burndown_facts_falling_window_uses_the_trend_clauses_own_rate() {
    let ctx = Ctx::new(crate::theme::default_theme(), crate::theme::Caps::PLAIN);
    let vals: [u32; 31] = [
        30, 29, 28, 27, 26, 25, 24, 23, 22, 21, 20, // 10/10 days, 1/day
        20, 20, 20, 20, 20, 20, 20, 20, 20, 20, 20, 20, 20, 20, 20, 20, 20, 20, 20,
        20, // flat
    ];
    let series: Vec<RemainingPoint> = vals
        .iter()
        .enumerate()
        .map(|(i, &remaining)| RemainingPoint {
            date: anchor().saturating_sub(((vals.len() - 1 - i) as i64).days()),
            remaining,
        })
        .collect();
    let out = render_burndown(&ctx, &series, "all tasks", true);
    assert!(
        out.contains("down 10 over 31 days"),
        "trend clause missing or wrong: {out:?}"
    );
    assert!(
        !out.contains("not burning down"),
        "a falling trend must not also claim it is not burning down: {out:?}"
    );
    assert!(
        out.contains("~60d to clear at current rate"),
        "the clearing estimate must use the SAME 30-day rate as the trend \
         clause (10 over 30 days => 1/3 per day => 60d for the 20 left), \
         not a separate last-7-days rate: {out:?}"
    );
}

/// #14: the exact shape of the reported bug — "remaining open · all
/// tasks   15 left · flat over 30 days · ~Nd to clear at current rate".
/// The series is flat end-to-end (15 -> 15 over 30 days) but dips down
/// and back up in its last week, which is what let the old
/// last-7-days-only projection compute a positive rate and print a
/// clearing estimate beside a trend clause that says nothing is moving.
#[test]
fn burndown_facts_flat_window_omits_the_clearing_estimate() {
    let ctx = Ctx::new(crate::theme::default_theme(), crate::theme::Caps::PLAIN);
    let mut vals = vec![15u32; 23]; // days 0..=22, unchanged
    vals.extend([20, 19, 18, 17, 16, 15, 15]); // days 23..=29: down then flat
    assert_eq!(vals.len(), 30);
    let series: Vec<RemainingPoint> = vals
        .iter()
        .enumerate()
        .map(|(i, &remaining)| RemainingPoint {
            date: anchor().saturating_sub(((vals.len() - 1 - i) as i64).days()),
            remaining,
        })
        .collect();
    let out = render_burndown(&ctx, &series, "all tasks", true);
    assert!(
        out.contains("15 left"),
        "expected the last value in the facts line: {out:?}"
    );
    assert!(
        out.contains("flat over 30 days"),
        "trend clause missing or wrong: {out:?}"
    );
    assert!(
        !out.contains("to clear"),
        "a flat window's net rate is zero, so a clearing estimate has no \
         meaning and must be omitted, not computed from a shorter \
         recent-days window: {out:?}"
    );
    assert!(
        !out.contains("not burning down"),
        "omitted means absent, not replaced with another clause: {out:?}"
    );
}

/// #14: a rising window likewise has no rate a clearing date can come
/// from, so the estimate must be OMITTED — not printed as "not burning
/// down", which still reads as a clause about clearing.
#[test]
fn burndown_facts_rising_window_omits_the_clearing_estimate() {
    let ctx = Ctx::new(crate::theme::default_theme(), crate::theme::Caps::PLAIN);
    let series: Vec<RemainingPoint> = (0..21)
        .map(|i| RemainingPoint {
            date: anchor().saturating_sub(((20 - i) as i64).days()),
            remaining: 10 + i as u32, // 10 -> 30, straight rise
        })
        .collect();
    let out = render_burndown(&ctx, &series, "all tasks", true);
    assert!(
        out.contains("up 20 over 21 days"),
        "trend clause missing or wrong: {out:?}"
    );
    assert!(
        !out.contains("to clear") && !out.contains("not burning down"),
        "a rising window must carry no clearing clause at all: {out:?}"
    );
}
