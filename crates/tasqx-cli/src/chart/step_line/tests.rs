//! The line, the ideal and the runs.

use super::*;

/// Both heatmaps break a row with `split_runs`: empty, one run, a run per
/// flip, and wide chars as single cells.
#[test]
fn split_runs_groups_ideal_and_other_cells() {
    let runs = |s: &str| split_runs(s.chars(), '·');
    let t = |s: &str| s.to_string();
    assert_eq!(runs(""), vec![]);
    assert_eq!(runs("···"), vec![(true, t("···"))]);
    assert_eq!(runs("abc"), vec![(false, t("abc"))]);
    assert_eq!(
        runs("··ab·c"),
        vec![
            (true, t("··")),
            (false, t("ab")),
            (true, t("·")),
            (false, t("c"))
        ]
    );
    assert_eq!(
        runs("·あ·"),
        vec![(true, t("·")), (false, t("あ")), (true, t("·"))]
    );
}

/// The step line's geometry, pinned as a picture.
///
/// Corners carry which two edges the line leaves a cell by, and getting one
/// backwards draws a shape that is still a shape — it just describes a
/// different series. That is invisible to any assertion about values, so
/// this one asserts the drawing.
#[test]
fn the_step_line_turns_the_way_the_series_does() {
    let g = LineGlyphs::new(true);
    let grid = plot_step_line(&[0, 0, 2, 2, 1, 1], 3, 6, 2, &g);
    let picture: Vec<String> = grid.iter().map(|r| r.iter().collect()).collect();
    assert_eq!(
        picture,
        vec![
            // Low for two columns, up to the peak at column 2, back down
            // to the middle at column 4. The riser sits in the column of
            // the NEW value, so a change is drawn where it happened.
            "  ╭─╮ ".to_string(),
            "  │ ╰─".to_string(),
            "──╯   ".to_string(),
        ],
        "{picture:#?}"
    );
}

/// Zero sits on the bottom row and the peak on the top one, so a reader can
/// take the two labels on the axis at their word.
#[test]
fn the_step_line_puts_zero_on_the_floor_and_the_peak_on_the_ceiling() {
    let g = LineGlyphs::new(true);
    let grid = plot_step_line(&[0, 5], 4, 2, 5, &g);
    assert_eq!(grid[3][0], '─', "0 is not on the bottom row: {grid:?}");
    assert_eq!(grid[0][1], '╭', "the peak is not on the top row: {grid:?}");
}

/// The ideal is a reference; the line is what happened. Where they want the
/// same cell, the data keeps it — a reference that overwrites the thing it
/// is a reference for has the priority backwards, and the reader cannot
/// tell which of the two they are looking at.
#[test]
fn the_ideal_never_paints_over_the_line() {
    let g = LineGlyphs::new(true);
    let values = [10, 8, 6, 4, 2, 0];
    let mut grid = plot_step_line(&values, 6, 12, 10, &g);
    let before = grid.clone();
    lay_ideal(&mut grid, 10, 6, 12, 10, &g);
    for (y, row) in before.iter().enumerate() {
        for (x, &c) in row.iter().enumerate() {
            if c != ' ' {
                assert_eq!(grid[y][x], c, "the ideal overwrote the line at {y},{x}");
            }
        }
    }
    assert!(
        grid.iter().flatten().any(|&c| c == g.ideal),
        "the ideal was not drawn at all"
    );
}
