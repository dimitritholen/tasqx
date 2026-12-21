//! The grid and its legend.

use super::*;
use jiff::ToSpan;

use crate::chart::heatmap::{heatmap, DayCount};
use crate::chart::test_support::{anchor, ev, member_status, result};
use crate::theme::Ctx;

/// Finishing things is not a danger state.
///
/// Every non-zero heatmap cell went through the urgency ramp, which runs
/// cold to HOT — so five completions in a day were painted the red this UI
/// reserves for overdue and for danger, and the best thing that can appear
/// on the chart wore the colour of the worst thing on every other one.
///
/// The assertion is that the count does not reach the colour AT ALL. `░▒▓█`
/// already differ by ink density, which is what a magnitude wants; a second
/// channel carrying the same number is what let the first one point the
/// wrong way without anybody noticing.
#[test]
fn the_completion_grid_does_not_colour_by_count() {
    use crate::theme::{self, Caps, ColorDepth};
    let ctx = Ctx::new(
        theme::default_theme(),
        Caps {
            depth: ColorDepth::Truecolor,
            ansi: true,
            unicode: true,
        },
    );
    let sgr = |s: &str| -> String {
        s.chars()
            .take_while(|c| !"░▒▓█".contains(*c))
            .collect::<String>()
    };
    let one = sgr(&cell(1, &ctx));
    for n in [2u32, 3, 4, 5, 9, 40] {
        assert_eq!(
            sgr(&cell(n, &ctx)),
            one,
            "a day with {n} completions is painted differently from one with 1"
        );
    }
    // …and that colour is not the one danger and overdue are written in.
    let danger = ctx.paint("danger", "x");
    assert!(
        !one.is_empty() && !danger.starts_with(&one),
        "completions are painted in the danger colour: {one:?}"
    );
}

/// A day is as wide as it is tall.
///
/// One glyph per day made the grid twelve tall thin stripes rather than a
/// calendar: a terminal cell is about twice as tall as it is wide, so a
/// square day needs two of them.
#[test]
fn a_heatmap_day_is_two_cells_wide() {
    use crate::theme::{self, Caps};
    let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN);
    for n in [0u32, 1, 3, 7] {
        assert_eq!(
            crate::render::width(&cell(n, &ctx)),
            2,
            "a day with {n} completions is not square"
        );
    }
}

/// #234 item 9: "current streak 1 days" does not singularise.
#[test]
fn heatmap_streak_line_singularises_one_day() {
    let evs = vec![ev("done", "2026-07-13T09:00:00Z", "a")];
    let members = [member_status("a", (2026, 7, 1), "done")];
    let days = heatmap(&result(evs), &members, 1, anchor());
    let ctx = Ctx::new(crate::theme::default_theme(), crate::theme::Caps::PLAIN);
    let out = render_heatmap(&ctx, &days, anchor(), false);
    assert!(
        out.contains("streak 1 day ")
            || out.contains("streak 1 day\n")
            || out.contains("streak 1 day·"),
        "expected a singular \"1 day\", got: {out:?}"
    );
    assert!(
        !out.contains("streak 1 days"),
        "\"1 days\" is ungrammatical: {out:?}"
    );
}

/// #234 item 8: a heatmap window padded out to whole weeks always carries
/// a few always-zero days after today (the rest of the current ISO week).
/// Those must not render with the SAME glyph as a day that already
/// happened and simply had no completions — that reads as an idle day,
/// when it has not occurred yet at all.
///
/// `anchor()` is a Monday, so within its own (single) week only Monday
/// itself is "today or earlier" and Tue–Sun are all still ahead of it —
/// exactly the padded tail the real bug hits at any anchor.
#[test]
fn heatmap_does_not_draw_future_days_as_idle_ones() {
    let days: Vec<DayCount> = (0..7)
        .map(|i| DayCount {
            date: anchor().saturating_add((i as i64).days()),
            count: 0,
        })
        .collect();
    let ctx = Ctx::new(crate::theme::default_theme(), crate::theme::Caps::PLAIN);
    // Not an empty store — a store with real history whose display
    // window happens to be mostly future padding. `store_empty` is the
    // caller's fact to assert, not something this all-zero `days` window
    // could stand in for (see `render_heatmap`'s doc comment).
    let out = render_heatmap(&ctx, &days, anchor(), false);
    let mon = out.lines().find(|l| l.contains("Mon")).unwrap();
    assert!(
        mon.contains('.'),
        "Monday (the anchor itself) already happened and had zero \
         completions — it must draw the ordinary idle glyph: {mon:?}"
    );
    // Only every other weekday label is printed, so the remaining rows are
    // found RELATIVE to Monday's rather than counted from the top of the
    // output — every row after it in this single-week fixture is a future
    // day and must not carry the idle glyph. Counting from the top made
    // this fail the day the grid gained a month strip above it, which is a
    // change it has no opinion about.
    let mon_at = out
        .lines()
        .position(|l| l.contains("Mon"))
        .expect("a Monday row");
    let future_rows: Vec<&str> = out.lines().skip(mon_at + 1).take(6).collect();
    assert_eq!(
        future_rows.len(),
        6,
        "expected the 6 remaining weekday rows: {out:?}"
    );
    for row in future_rows {
        assert!(
            !row.contains('.'),
            "a day that has not happened yet must not draw as idle: {row:?}\n{out}"
        );
    }
}

/// #233.2: same short-circuit for the heatmap, on the same `store_empty`
/// signal — see `render_throughput_short_circuits_an_entirely_empty_series`.
#[test]
fn render_heatmap_short_circuits_an_entirely_empty_series() {
    use crate::theme::{self, Caps};
    let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN);
    let days: Vec<DayCount> = (0..84)
        .map(|i| DayCount {
            date: anchor().saturating_add((i as i64).days()),
            count: 0,
        })
        .collect();
    let out = render_heatmap(&ctx, &days, anchor(), true);
    assert!(!out.contains("Mon"), "still drawing the empty grid: {out}");
    assert_eq!(out.lines().count(), 1, "one line, like `report`'s: {out:?}");

    // A non-empty store still draws the grid, even over an all-zero window.
    assert!(render_heatmap(&ctx, &days, anchor(), false).contains("Mon"));
}

/// #13: the legend must be a KEY to the grid — each swatch painted with
/// exactly the style (glyph + role) `cell` uses for a day at that level —
/// not one flat span in one muted colour with only the glyph changing.
///
/// Checked under truecolor, under the `mono` theme (where a grid cell's
/// non-zero levels are bold and the zero level is dim — no colour is
/// involved at all, so a legend that merely recolours itself uniformly
/// cannot pass here even by accident) and under plain/NO_COLOR (where the
/// glyph alone still has to carry the distinction).
#[test]
fn heatmap_legend_swatches_match_grid_cells() {
    use crate::theme::{self, Caps, ColorDepth};
    let truecolor = Caps {
        depth: ColorDepth::Truecolor,
        ansi: true,
        unicode: true,
    };
    let cases = [
        (
            "nord/truecolor",
            Ctx::new(theme::default_theme(), truecolor),
        ),
        (
            "mono/truecolor",
            Ctx::new(theme::builtin("mono").expect("mono is built in"), truecolor),
        ),
        (
            "plain/no-color",
            Ctx::new(theme::default_theme(), Caps::PLAIN),
        ),
    ];
    // 84 empty days (12 weeks) — the legend sits in the header line
    // regardless of what the grid underneath draws.
    let days: Vec<DayCount> = (0..84)
        .map(|i| DayCount {
            date: anchor().saturating_sub(((83 - i) as i64).days()),
            count: 0,
        })
        .collect();
    for (name, ctx) in &cases {
        let out = render_heatmap(ctx, &days, anchor(), false);
        let legend_line = out.lines().next().expect("a header line");
        for level in [0u32, 1, 3, 5] {
            let swatch = cell(level, ctx);
            assert!(
                legend_line.contains(&swatch),
                "[{name}] legend is missing the level-{level} grid swatch \
                 {swatch:?} (painted the same way a grid cell would be): \
                 legend line = {legend_line:?}"
            );
        }
    }
}
