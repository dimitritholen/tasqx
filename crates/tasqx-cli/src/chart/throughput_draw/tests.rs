//! The rows, and what they say when there is nothing.

use super::*;

use crate::chart::heatmap_draw::cell;
use crate::chart::throughput::WeekBucket;
use crate::test_common::strip_sgr;
use crate::theme::Ctx;

#[test]
fn glyphs_kept_under_no_color_but_ascii_when_plain() {
    use crate::theme::{self, Caps, ColorDepth};
    // NO_COLOR: still a Unicode TTY, color off — block glyphs survive, but no
    // color escape is emitted (documented contract; NO_COLOR governs color).
    let no_color = Ctx::new(
        theme::default_theme(),
        Caps {
            depth: ColorDepth::None,
            ansi: true,
            unicode: true,
        },
    );
    assert_eq!(bar(3, 6, 6, &no_color), "▄▄▄", "glyphs kept under NO_COLOR");
    let c = cell(6, &no_color);
    assert!(c.contains('█'), "heatmap glyph kept: {c:?}");
    assert!(
        !c.contains("38;2") && !c.contains("38;5"),
        "color dropped: {c:?}"
    );

    // Piped/dumb/legacy (unicode off): ASCII bars, zero escapes.
    let plain = Ctx::new(theme::default_theme(), Caps::PLAIN);
    assert_eq!(
        bar(3, 6, 6, &plain),
        "###",
        "ASCII bars when Unicode unavailable"
    );
    assert_eq!(cell(6, &plain), "##", "a day is two glyphs wide");
    assert!(!bar(3, 6, 6, &plain).contains('\x1b'));
}

/// Every figure in a chart row must sit in the same column as the one above
/// it. The bars used to be drawn BEFORE their numbers and were only as long
/// as their own magnitude, so each row's `done`, its counts and its `net`
/// landed wherever that row's bar happened to end — a chart whose four
/// columns disagreed about where they were, on the same screen as the table
/// this alignment work started from.
#[test]
fn throughput_rows_line_their_columns_up_whatever_the_bars_do() {
    use crate::theme::{self, Caps, ColorDepth};
    let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN);
    // Magnitudes chosen to give every row a different bar length, including
    // the empty bar and the full one.
    let buckets: Vec<WeekBucket> = [(0u32, 0u32), (6, 0), (23, 7), (16, 0), (3, 7)]
        .iter()
        .enumerate()
        .map(|(i, (added, done))| WeekBucket {
            iso_year: 2026,
            iso_week: 28 + i as i8,
            added: *added,
            done: *done,
        })
        .collect();
    let out = render_throughput(&ctx, &buckets, 0.0, false);
    // The rows are the lines that open with a week label. Found rather than
    // counted from the top: this test is about columns, and it should not
    // fail the day a heading is added above them.
    let rows: Vec<&str> = out
        .lines()
        .filter(|l| {
            let t = l.trim_start();
            // `W28`, not the `WEEK` header, which also opens with a W.
            t.starts_with('W') && t.as_bytes().get(1).is_some_and(u8::is_ascii_digit)
        })
        .collect();
    assert_eq!(rows.len(), buckets.len(), "one row per week: {out}");

    // Equal display width, every row. The labels this used to search for
    // (`added`, `done`, `net`) were printed on every line and are now a
    // header printed once, so the assertion is on the GRID instead — which
    // is what it was always about, and which also catches the failure mode
    // the words could not: a painted cell padded INSIDE its escape counts
    // the SGR bytes as width and silently shortens itself.
    let width = |r: &str| unicode_width::UnicodeWidthStr::width(r);
    // The last row carries the `partial` note, so it is measured up to it.
    fn bare(r: &str) -> &str {
        r.split("  partial").next().unwrap_or(r)
    }
    for row in &rows {
        assert_eq!(
            width(bare(row)),
            width(bare(rows[0])),
            "a row is a different width than the first:\n{out}"
        );
    }

    // …and the numbers inside it sit in the same place, whatever the bars
    // beside them did.
    let first_digit = |r: &str| r.find(|c: char| c.is_ascii_digit());
    for row in &rows {
        assert_eq!(
            first_digit(row),
            first_digit(rows[0]),
            "the count column moved:\n{out}"
        );
    }

    // Again WITH colour, measuring visible cells.
    //
    // `Caps::PLAIN` emits no escapes at all, so a cell padded inside its
    // SGR — `format!("{:<4}", painted)`, which counts the escape bytes as
    // width and pads to nothing — comes out identical under it. That bug
    // was written into this renderer and this test could not see it. A grid
    // assertion that never runs against a painted grid is not one.
    let colour = Ctx::new(
        theme::default_theme(),
        Caps {
            depth: ColorDepth::Truecolor,
            ansi: true,
            unicode: true,
        },
    );
    let painted = render_throughput(&colour, &buckets, 0.0, false);
    let visible: Vec<usize> = painted
        .lines()
        .filter(|l| {
            let t = strip_sgr(l);
            let t = t.trim_start();
            t.starts_with('W') && t.as_bytes().get(1).is_some_and(u8::is_ascii_digit)
        })
        .map(|l| unicode_width::UnicodeWidthStr::width(bare(&strip_sgr(l))))
        .collect();
    assert_eq!(visible.len(), buckets.len(), "one painted row per week");

    // Colour must not change the geometry. That is the assertion that
    // catches the class, and comparing painted rows to EACH OTHER does not:
    // `label()` is always three characters, so a cell padded inside its own
    // escape loses exactly one column on every row alike, and a row-against-
    // row check sees a grid that is merely one narrower than it should be.
    // Against the unpainted render it has nowhere to hide.
    let plain_widths: Vec<usize> = rows
        .iter()
        .map(|r| unicode_width::UnicodeWidthStr::width(bare(r)))
        .collect();
    assert_eq!(
        visible, plain_widths,
        "painting the grid changed its width:\n{painted}"
    );
}

/// A week with work in it never draws as a week without.
///
/// One task against a peak of forty-four rounds to zero cells, and a bar of
/// nothing is indistinguishable from the bar for nothing. The number beside
/// it carries the magnitude; what the bar has to carry is that the week was
/// not empty.
#[test]
fn a_non_zero_week_always_draws_something() {
    use crate::theme::{self, Caps};
    let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN);
    assert_eq!(bar(0, 44, 10, &ctx), "", "an empty week draws nothing");
    for n in [1u32, 2, 3] {
        assert!(
            !bar(n, 44, 10, &ctx).is_empty(),
            "{n} of 44 drew an empty bar, which reads as zero"
        );
    }
}

/// #233.2: a genuinely empty store must print the same one-line
/// empty-state treatment `report` already gives, not twelve rows of
/// `added 0 done 0 net 0`, which reads as a broken tool rather than an
/// empty one. Driven by `store_empty` rather than an all-zero `buckets`:
/// a real user whose current window simply has no activity yet produces
/// the identical all-zero series a fresh store does, so only the fact
/// the caller already has (member list is empty) can tell them apart.
#[test]
fn render_throughput_short_circuits_an_entirely_empty_series() {
    use crate::theme::{self, Caps};
    let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN);
    let buckets: Vec<WeekBucket> = (0..12)
        .map(|i| WeekBucket {
            iso_year: 2026,
            iso_week: 26 + i,
            added: 0,
            done: 0,
        })
        .collect();
    let out = render_throughput(&ctx, &buckets, 0.0, true);
    assert!(
        !out.contains("added   0") && !out.contains("W26"),
        "still drawing the zero grid: {out}"
    );
    assert!(
        out.to_lowercase().contains("no") && (out.contains("event") || out.contains("task")),
        "must name the empty state, not just omit the grid: {out:?}"
    );
    assert_eq!(out.lines().count(), 1, "one line, like `report`'s: {out:?}");

    // A non-empty store still draws the grid, even over an all-zero window.
    assert!(render_throughput(&ctx, &buckets, 0.0, false).contains("W26"));
}
