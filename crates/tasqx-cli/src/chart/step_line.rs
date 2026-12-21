//! The step-line plotter, shared with the dashboard's panel.

/// The glyphs a step line is drawn from, in whichever alphabet the terminal
/// can hold.
///
/// A corner carries which two edges of its cell the line leaves by, and that
/// is information ASCII has no way to encode — `+` is every corner at once.
/// Which is fine: the shape survives, and a reader who can only see `+` still
/// sees where the line turned.
pub(crate) struct LineGlyphs {
    pub(super) horizontal: char,
    pub(super) vertical: char,
    /// right + down, and left + down
    down_right: char,
    down_left: char,
    /// right + up, and left + up
    up_right: char,
    up_left: char,
    /// The ideal line, which is a reference rather than data. `pub(crate)`
    /// because the ratatui path has to tell the two apart to paint them apart,
    /// and comparing against this field beats a second literal that can drift.
    pub(crate) ideal: char,
}

impl LineGlyphs {
    pub(crate) fn new(unicode: bool) -> Self {
        if unicode {
            Self {
                horizontal: '─',
                vertical: '│',
                down_right: '╭',
                down_left: '╮',
                up_right: '╰',
                up_left: '╯',
                ideal: '·',
            }
        } else {
            Self {
                horizontal: '-',
                vertical: '|',
                down_right: '+',
                down_left: '+',
                up_right: '+',
                up_left: '+',
                ideal: '.',
            }
        }
    }
}

/// Plot `values` as a step line on a `rows` x `cols` grid of characters, top
/// row first. A cell no line passes through is a space.
///
/// A step rather than a slope, because the data is a step: `remaining` is a
/// count that holds until something changes it, and drawing a diagonal between
/// two days invents a series of intermediate values nobody recorded. The riser
/// sits in the column of the NEW value, so a drop is drawn at the moment it
/// happened rather than a column early.
///
/// `top` is the value the first row represents; 0 is the last. Passing it in
/// rather than taking the maximum means a caller can hold the scale steady
/// across a redraw — a chart whose axis moves under a changing series is one
/// that shows change where there is none.
///
/// This replaces a one-row sparkline. Eight glyph levels over one row gave a
/// thirteen-task swing about three of them to move through, and the row spent
/// its colour channel re-encoding the same number the height already carried —
/// two channels for one variable, and the louder of them, colour, ran hot for
/// "nearly finished" and cold for "barely started", which is backwards.
pub(crate) fn plot_step_line(
    values: &[u32],
    rows: usize,
    cols: usize,
    top: u32,
    g: &LineGlyphs,
) -> Vec<Vec<char>> {
    let mut grid = vec![vec![' '; cols]; rows];
    if rows == 0 || cols == 0 || values.is_empty() {
        return grid;
    }
    let top = top.max(1);
    let last_row = rows.saturating_sub(1);

    // Value -> row, with 0 on the bottom row and `top` on the first.
    let row_of = |v: u32| -> usize {
        let t = f64::from(v.min(top)) / f64::from(top);
        let r = ((1.0 - t) * last_row as f64).round() as usize;
        r.min(last_row)
    };

    let ys: Vec<usize> = (0..cols)
        .map(|x| {
            // Columns are sampled from the series rather than the series
            // stretched over the columns: a 30-day window in 90 cells should
            // hold each day three times, not smear thirty values across ninety
            // interpolated ones.
            let n = values.len();
            let i = if cols == 1 || n == 1 {
                n - 1
            } else if n <= cols {
                // Fewer values than columns: each holds for its share, which is
                // what makes a step a step.
                (x * (n - 1)) / (cols - 1)
            } else {
                // More values than columns: each column takes its bucket's LAST
                // value, `downsample`'s rule and for its reason — a burndown
                // reads "as of this column", so the newest state in a bucket is
                // the one that should draw, not an average that blurs a sharp
                // drop into the plateau before it.
                (((x + 1) * n) / cols).clamp(x + 1, n) - 1
            };
            row_of(values[i])
        })
        .collect();

    for (x, &y) in ys.iter().enumerate() {
        grid[y][x] = g.horizontal;
    }

    for x in 0..cols.saturating_sub(1) {
        let (a, b) = (ys[x], ys[x + 1]);
        if a == b {
            continue;
        }
        // The riser lives in column x+1, between the level it left and the one
        // it arrived at. Corners name the two edges the line uses, so the one
        // at the old level opens LEFT (where it came from) and the one at the
        // new level opens RIGHT (where it goes on).
        let (lo, hi) = if a < b { (a, b) } else { (b, a) };
        for row in grid.iter_mut().take(hi).skip(lo + 1) {
            row[x + 1] = g.vertical;
        }
        if b < a {
            // Rising on screen: up and to the right.
            grid[a][x + 1] = g.up_left;
            grid[b][x + 1] = g.down_right;
        } else {
            grid[a][x + 1] = g.down_left;
            grid[b][x + 1] = g.up_right;
        }
    }
    grid
}

/// Lay the ideal burn — a straight run from the opening value to zero at the
/// close — into the cells the real line does not already occupy.
///
/// Only into the free cells: where the two coincide, the one that says what
/// HAPPENED wins. A reference line that overwrites the data it is a reference
/// for has the priority backwards.
pub(crate) fn lay_ideal(
    grid: &mut [Vec<char>],
    start: u32,
    rows: usize,
    cols: usize,
    top: u32,
    g: &LineGlyphs,
) {
    if rows == 0 || cols < 2 || start == 0 {
        return;
    }
    let top = top.max(1);
    let last_row = rows.saturating_sub(1);
    let rows_for: Vec<usize> = (0..cols)
        .map(|x| {
            let frac = x as f64 / (cols - 1) as f64;
            let v = f64::from(start) * (1.0 - frac);
            let t = (v / f64::from(top)).clamp(0.0, 1.0);
            (((1.0 - t) * last_row as f64).round() as usize).min(last_row)
        })
        .collect();
    for (x, &y) in rows_for.iter().enumerate() {
        if grid[y][x] == ' ' {
            grid[y][x] = g.ideal;
        }
    }
}

/// Split a plotted row into runs of ideal-line cells and runs of everything
/// else, so the two can be painted in different roles without measuring
/// anything twice. The printed chart and the dashboard panel both call it.
pub(crate) fn split_runs(
    chars: impl IntoIterator<Item = char>,
    ideal: char,
) -> Vec<(bool, String)> {
    let mut runs: Vec<(bool, String)> = Vec::new();
    for c in chars {
        let is_ideal = c == ideal;
        match runs.last_mut() {
            Some((flag, text)) if *flag == is_ideal => text.push(c),
            _ => runs.push((is_ideal, c.to_string())),
        }
    }
    runs
}

#[cfg(test)]
mod tests;
