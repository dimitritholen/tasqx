//! The dashboard's chart marks (D318): numbers in, characters out.
//!
//! Nothing here knows a colour or a panel. A mark is asked for a size and
//! fills it, whatever it is, so a layout can change without touching a chart.
//! A value that was never recorded is `None` and draws as nothing at all; a
//! zero that was recorded draws as a zero.

/// Which series a plotted cell belongs to, so the panel can paint it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ink {
    Blank,
    Open,
    Scope,
    /// Words written on the plot, not a mark of it.
    Note,
}

/// What a plot is drawn from: braille dots, half blocks where the terminal
/// has no braille, or ASCII.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Dots {
    Braille,
    Half,
    Ascii,
}

impl Dots {
    pub fn of(unicode: bool, braille: bool) -> Self {
        match (unicode, braille) {
            (false, _) => Dots::Ascii,
            (true, false) => Dots::Half,
            (true, true) => Dots::Braille,
        }
    }

    /// The two series as the key shows them: the marks the plot is made of,
    /// so they are told apart where there is no colour.
    pub fn keys(self) -> (&'static str, &'static str) {
        match self {
            Dots::Braille => ("⠶⠶", "⠒⠒"),
            Dots::Half => ("█", "▀"),
            Dots::Ascii => ("#", "-"),
        }
    }
}

/// A y axis from zero: the round value its top stands for, and the round
/// values to label, bottom first.
///
/// The step is 1, 2, 2.5 or 5 times a power of ten, so the axis keeps its
/// scale while the data moves inside a step and the plot does not jump on
/// every refresh.
pub fn axis(max: u32, rows: usize) -> (u64, Vec<u64>) {
    let max = u64::from(max.max(1));
    let most = match rows {
        // Two steps on four rows would stand unevenly.
        0..=4 => 1,
        5..=8 => 2,
        _ => 4,
    };
    let mut decade = 1u64;
    let step = loop {
        let halves = decade.is_multiple_of(10).then_some(decade * 5 / 2);
        let found = [Some(decade), Some(decade * 2), halves, Some(decade * 5)]
            .into_iter()
            .flatten()
            .find(|s| max.div_ceil(*s) <= most);
        match found {
            Some(s) => break s,
            None => decade *= 10,
        }
    };
    let steps = max.div_ceil(step);
    (step * steps, (0..=steps).map(|i| i * step).collect())
}

/// A count for an axis or a tile: whole up to four digits, then `12k`,
/// `1.5M`, cut and never rounded up past what was counted.
pub fn count(n: u64) -> String {
    let short = |unit: u64, mark: char| {
        let tenths = (n % unit) / (unit / 10);
        match (n / unit, tenths) {
            (whole, t) if whole < 100 && t > 0 => format!("{whole}.{t}{mark}"),
            (whole, _) => format!("{whole}{mark}"),
        }
    };
    match n {
        0..=9_999 => n.to_string(),
        10_000..=999_999 => short(1_000, 'k'),
        1_000_000..=999_999_999 => short(1_000_000, 'M'),
        _ => short(1_000_000_000, 'G'),
    }
}

/// How far up `[0, 1]` a value sits under an axis topped at `top`.
fn height(v: f64, top: u64) -> f64 {
    (v / top.max(1) as f64).clamp(0.0, 1.0)
}

/// The plot row (0 on top) an axis label for `v` belongs beside.
pub fn row_of(v: u64, top: u64, rows: usize) -> usize {
    let dots = (rows * 4).saturating_sub(1) as f64;
    (((1.0 - height(v as f64, top)) * dots).round() as usize) / 4
}

/// The series at column `x` of `width`, straight between two recorded days
/// and `None` before the first.
fn sample(values: &[Option<u32>], x: usize, width: usize) -> Option<f64> {
    let last = values.len().checked_sub(1)?;
    let at = if width <= 1 {
        last as f64
    } else {
        x as f64 / (width - 1) as f64 * last as f64
    };
    let i = (at.floor() as usize).min(last);
    let here = f64::from(values[i]?);
    let next = values.get(i + 1).copied().flatten().map_or(here, f64::from);
    Some(here + (next - here) * (at - i as f64))
}

/// Plot open work and its scope on `rows` by `cols` characters, top row first.
///
/// In braille each cell holds 2 by 4 dots. Both series are unbroken lines:
/// open two dots thick, scope one, so weight tells them apart where there is
/// no colour. Scope is never less than open, so its line is drawn on top of
/// open's and never inside it: where the two are equal, or closer than a dot,
/// they touch and make a line three dots thick. A cell has one colour, so
/// cells they share take turns: painted in one series' colour, the other's
/// line changed colour halfway. Without braille the open work is a solid area and the scope
/// the edge above it, and a cell they share has a mark of its own.
pub fn plot(
    open: &[Option<u32>],
    scope: &[Option<u32>],
    top: u64,
    rows: usize,
    cols: usize,
    dots: Dots,
) -> Vec<Vec<(char, Ink)>> {
    let mut grid = vec![vec![(' ', Ink::Blank); cols]; rows];
    if rows == 0 || cols == 0 {
        return grid;
    }
    if dots == Dots::Braille {
        let (w, h) = (cols * 2, rows * 4);
        let dot = |v: f64| ((1.0 - height(v, top)) * (h - 1) as f64).round() as usize;
        // Room above open for scope's dot and below it for its second.
        let ys: Vec<Option<usize>> = (0..w)
            .map(|x| Some(dot(sample(open, x, w)?).clamp(1, h - 2)))
            .collect();
        let above: Vec<Option<usize>> = (0..w)
            .map(|x| {
                let y = dot(sample(scope, x, w)?);
                Some(ys[x].map_or(y, |o| y.min(o - 1)))
            })
            .collect();
        let thin = braille(&above, rows, cols, 1);
        let thick = braille(&ys, rows, cols, 2);
        for (y, row) in grid.iter_mut().enumerate() {
            for (x, cell) in row.iter_mut().enumerate() {
                let bits = thin[y][x] | thick[y][x];
                let ink = match (thin[y][x] > 0, thick[y][x] > 0) {
                    (true, true) if x % 2 == 0 => Ink::Scope,
                    (_, true) => Ink::Open,
                    _ => Ink::Scope,
                };
                if let Some(c) = char::from_u32(0x2800 + u32::from(bits)).filter(|_| bits > 0) {
                    *cell = (c, ink);
                }
            }
        }
        return grid;
    }
    let (full, half, over, under, both) = match dots {
        Dots::Ascii => ('#', ':', '-', '_', '='),
        _ => ('█', '▄', '▀', '▄', '▓'),
    };
    // Heights in half cells. One finished task on a tall axis still shows.
    let halves = |series: &[Option<u32>], x: usize| -> Option<usize> {
        let v = sample(series, x, cols)?;
        let h = (height(v, top) * (rows * 2) as f64).round() as usize;
        Some(h.max(usize::from(v > 0.0)))
    };
    for x in 0..cols {
        let mut put = |from_bottom: usize, c: char, ink: Ink| {
            if let Some(cell) = grid.iter_mut().nth_back(from_bottom) {
                cell[x] = (c, ink);
            }
        };
        let h = halves(open, x).unwrap_or(0);
        for r in 0..h / 2 {
            put(r, full, Ink::Open);
        }
        if h % 2 == 1 {
            put(h / 2, half, Ink::Open);
        }
        if let Some(s) = halves(scope, x).filter(|s| *s > 0) {
            let row = (s - 1) / 2;
            let c = match s % 2 {
                _ if row < h.div_ceil(2) => both,
                0 => over,
                _ => under,
            };
            put(row, c, Ink::Scope);
        }
    }
    grid
}

/// A line through the dot rows `ys`, one per column of dots, as braille masks,
/// a byte per cell. `thick` dots deep, downwards, and bridged from each column
/// to the next, so a steep day is a vertical stroke and never a gap.
fn braille(ys: &[Option<usize>], rows: usize, cols: usize, thick: usize) -> Vec<Vec<u8>> {
    const BIT: [[u8; 2]; 4] = [[0x01, 0x08], [0x02, 0x10], [0x04, 0x20], [0x40, 0x80]];
    let (w, h) = (cols * 2, rows * 4);
    let mut cells = vec![vec![0u8; cols]; rows];
    let mut set = |x: usize, y: usize| {
        for y in (y..y + thick).filter(|y| *y < h) {
            cells[y / 4][x / 2] |= BIT[y % 4][x % 2];
        }
    };
    let mut prev: Option<usize> = None;
    for (x, y) in ys.iter().enumerate() {
        if let Some(y) = *y {
            let from = prev.unwrap_or(y);
            for d in from.min(y)..=from.max(y) {
                set(x, d);
            }
        }
        prev = *y;
    }
    // A store on its first day has one point. Give it a cell's width, or it
    // is a speck at the edge that reads as dirt.
    if let (Some(y), true) = (ys[w - 1], w >= 2 && ys[w - 2].is_none()) {
        set(w - 2, y);
        set(w - 1, y);
    }
    cells
}

/// A bar of `value` against `max` in `cells` cells, to an eighth of a cell:
/// its whole cells, its end, and the cells left over. Anything above zero
/// shows at least an eighth: the number beside it carries the size, the bar
/// must not say "none".
///
/// The whole cells are lower eighths to be drawn REVERSED: a cell of the bar's
/// colour with a line of the ground along its foot. That line is what keeps a
/// bar apart from the one under it. No block character has it, and a colour
/// per row would not survive `NO_COLOR`. The end is a plain left block.
pub fn bar(value: f64, max: f64, cells: usize, unicode: bool) -> (String, &'static str, usize) {
    if value <= 0.0 || max <= 0.0 || cells == 0 {
        return (String::new(), "", cells);
    }
    let part = (value / max).min(1.0) * cells as f64;
    if !unicode {
        let n = (part.round() as usize).clamp(1, cells);
        return ("#".repeat(n), "", cells - n);
    }
    const EIGHTHS: [&str; 8] = ["", "▏", "▎", "▍", "▌", "▋", "▊", "▉"];
    let eighths = ((part * 8.0).round() as usize).max(1);
    let (whole, rest) = (eighths / 8, eighths % 8);
    let used = whole + usize::from(rest > 0);
    ("▁".repeat(whole), EIGHTHS[rest], cells - used)
}

/// A one-row sparkline over exactly `cells` cells, newest value on the right.
///
/// The marks stand on zero, always: a backlog that went from 40 to 44 is a
/// row of nearly full blocks, not a climb from nothing. Zero keeps the lowest
/// mark to itself, so a day with one task never looks like a day with none.
/// A missing day is a blank. Days are drawn two or three cells wide when there
/// is room, and the oldest are left off when there is not.
pub fn spark(values: &[Option<f64>], cells: usize, unicode: bool) -> String {
    const BLOCKS: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
    const ASCII: [char; 8] = ['_', '.', ':', '-', '=', '+', '*', '#'];
    let marks = if unicode { BLOCKS } else { ASCII };
    if values.is_empty() || cells == 0 {
        return " ".repeat(cells);
    }
    let shown = &values[values.len().saturating_sub(cells)..];
    let wide = (cells / shown.len()).clamp(1, 3);
    let top = shown.iter().flatten().copied().fold(f64::MIN, f64::max);
    let mut out = String::new();
    for v in shown {
        let mark = match v {
            None => ' ',
            Some(v) if *v <= 0.0 => marks[0],
            Some(v) => marks[1 + (v / top * 6.0).round() as usize],
        };
        out.extend(std::iter::repeat_n(mark, wide));
    }
    let used = shown.len() * wide;
    out.push_str(&" ".repeat(cells - used));
    out
}

/// The count the heatmap's fullest step stands for, over the days it shows:
/// the 90th percentile of the days with any work, and never under four, so
/// one day of a hundred imported tasks does not flatten every other day to
/// the first step, and a store of single tasks is not all "busiest".
pub fn heat_top(counts: impl Iterator<Item = u32>) -> u32 {
    let mut busy: Vec<u32> = counts.filter(|n| *n > 0).collect();
    busy.sort_unstable();
    let at = (busy.len() * 9).div_ceil(10).saturating_sub(1);
    busy.get(at).copied().unwrap_or(0).max(4)
}

/// The step of the ramp, 0 to 4, for a day's count. Only a day with nothing
/// done is step 0.
pub fn heat_step(count: u32, top: u32) -> usize {
    let top = u64::from(top.max(1));
    (u64::from(count) * 4).div_ceil(top).min(4) as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_axis_is_round_covers_the_data_and_starts_at_zero() {
        assert_eq!(axis(86, 5), (100, vec![0, 50, 100]));
        assert_eq!(axis(86, 10), (100, vec![0, 25, 50, 75, 100]));
        assert_eq!(axis(128, 5), (200, vec![0, 100, 200]));
        assert_eq!(axis(86, 4), (100, vec![0, 100]));
        assert_eq!(axis(128, 10), (150, vec![0, 50, 100, 150]));
        assert_eq!(axis(3, 5), (4, vec![0, 2, 4]));
        assert_eq!(axis(0, 5), (1, vec![0, 1]), "an empty axis still has one");
        for max in (0..5000).chain([99_999, 1_234_567, u32::MAX]) {
            for rows in [1, 2, 3, 5, 8, 9, 30] {
                let (top, ticks) = axis(max, rows);
                assert!(top >= u64::from(max), "{max} over {rows}");
                assert_eq!((ticks[0], *ticks.last().unwrap()), (0, top));
                // Every label has a row of its own.
                let mut at: Vec<usize> = ticks.iter().map(|t| row_of(*t, top, rows)).collect();
                at.dedup();
                assert!(
                    rows == 1 || at.len() == ticks.len(),
                    "{max} over {rows}: {at:?}"
                );
            }
        }
    }

    #[test]
    fn a_count_is_cut_never_rounded_up() {
        for (n, want) in [
            (0, "0"),
            (9_999, "9999"),
            (12_000, "12k"),
            (12_990, "12.9k"),
            (999_999, "999k"),
            (1_500_000, "1.5M"),
            (4_294_967_295, "4.2G"),
        ] {
            assert_eq!(count(n), want);
        }
    }

    fn text(g: &[Vec<(char, Ink)>]) -> Vec<String> {
        g.iter().map(|r| r.iter().map(|c| c.0).collect()).collect()
    }

    /// A day the store has no record of has no mark, in any of the three
    /// alphabets, and the first recorded day starts the line.
    #[test]
    fn days_before_the_first_record_have_no_mark() {
        let v = [None, None, None, Some(4), Some(4)];
        for dots in [Dots::Braille, Dots::Half, Dots::Ascii] {
            let g = plot(&v, &v, 4, 4, 20, dots);
            for row in &g {
                assert!(row[..14].iter().all(|c| c.1 == Ink::Blank), "{dots:?}");
            }
            assert_ne!(g[0][16].1, Ink::Blank, "{dots:?}: {:?}", text(&g));
        }
        let one = [None, None, Some(4)];
        let g = plot(&one, &one, 4, 4, 20, Dots::Braille);
        assert_eq!(g[0][19], ('⠿', Ink::Open), "one day is a mark, not a speck");
    }

    /// The thick line and the thin one differ without a colour, and a cell
    /// both pass through shows both.
    #[test]
    fn the_two_series_differ_without_colour_and_share_a_cell_openly() {
        let (open, scope) = ([Some(0), Some(0)], [Some(8), Some(8)]);
        let g = plot(&open, &scope, 8, 2, 4, Dots::Braille);
        assert_eq!(text(&g), ["⠉⠉⠉⠉", "⣤⣤⣤⣤"]);
        assert_eq!((g[0][0].1, g[1][0].1), (Ink::Scope, Ink::Open));
        let g = plot(&scope, &scope, 8, 2, 4, Dots::Braille);
        assert_eq!(text(&g), ["⠿⠿⠿⠿", "    "], "three dots thick: equal");
        let inks: Vec<Ink> = g[0].iter().map(|c| c.1).collect();
        assert_eq!(inks, [Ink::Scope, Ink::Open, Ink::Scope, Ink::Open]);

        let (open, scope) = ([Some(3), Some(3)], [Some(8), Some(8)]);
        let g = plot(&open, &scope, 8, 4, 3, Dots::Half);
        assert_eq!(text(&g), ["▀▀▀", "   ", "▄▄▄", "███"]);
        let g = plot(&open, &scope, 8, 4, 3, Dots::Ascii);
        assert_eq!(text(&g), ["---", "   ", ":::", "###"]);
        let g = plot(&scope, &scope, 8, 2, 3, Dots::Half);
        assert_eq!(text(&g), ["▓▓▓", "███"]);
        let g = plot(&scope, &scope, 8, 2, 3, Dots::Ascii);
        assert_eq!(text(&g), ["===", "###"]);
    }

    /// Both series are lines: every column of dots has a mark, and each mark
    /// touches the one before it, whatever the slope.
    #[test]
    fn both_lines_are_unbroken() {
        let wave: Vec<Option<u32>> = [0, 90, 10, 60, 60, 0, 100].map(Some).to_vec();
        let none = vec![None; 7];
        for (open, scope, ink) in [(&none, &wave, Ink::Scope), (&wave, &none, Ink::Open)] {
            for cols in [7, 20, 41] {
                let g = plot(open, scope, 100, 8, cols, Dots::Braille);
                // The rows of dots `ink` has in each column of dots.
                let at = |x: usize| -> Vec<usize> {
                    const BIT: [[u32; 2]; 4] = [[1, 8], [2, 16], [4, 32], [64, 128]];
                    (0..32)
                        .filter(|y| {
                            let (c, i) = g[y / 4][x / 2];
                            i == ink && (c as u32 - 0x2800) & BIT[y % 4][x % 2] > 0
                        })
                        .collect()
                };
                for x in 1..cols * 2 {
                    let (was, is) = (at(x - 1), at(x));
                    let touch = was.iter().any(|a| is.iter().any(|b| a.abs_diff(*b) <= 1));
                    assert!(touch, "{ink:?} breaks at {x}: {:#?}", text(&g));
                }
            }
        }
    }

    /// One task between the two lines is less than a dot on this axis, and
    /// still shows: in the shape, so with no colour too.
    #[test]
    fn scope_leaves_a_trace_where_it_runs_along_open() {
        for dots in [Dots::Braille, Dots::Half, Dots::Ascii] {
            let alone = plot(&[Some(65); 9], &[None; 9], 100, 5, 30, dots);
            for scope in [65, 66] {
                let both = plot(&[Some(65); 9], &[Some(scope); 9], 100, 5, 30, dots);
                for x in 0..30 {
                    assert!(
                        (0..5).any(|y| alone[y][x].0 != both[y][x].0),
                        "{dots:?} {scope} at {x}: {:#?}",
                        text(&both)
                    );
                }
            }
        }
    }

    #[test]
    fn a_plot_is_exactly_the_size_it_was_asked_for() {
        let v: Vec<Option<u32>> = (0..30).map(Some).collect();
        for (rows, cols) in [(1, 1), (1, 40), (12, 1), (7, 33), (40, 200)] {
            for dots in [Dots::Braille, Dots::Half, Dots::Ascii] {
                let g = plot(&v, &v, 50, rows, cols, dots);
                assert_eq!(g.len(), rows);
                assert!(g.iter().all(|r| r.len() == cols));
            }
        }
        assert!(plot(&v, &v, 50, 0, 9, Dots::Braille).is_empty());
    }

    #[test]
    fn a_bar_is_exact_to_an_eighth_and_never_hides_a_value() {
        assert_eq!(bar(8.0, 8.0, 4, true), ("▁▁▁▁".into(), "", 0));
        assert_eq!(bar(5.0, 8.0, 4, true), ("▁▁".into(), "▌", 1));
        assert_eq!(bar(1.0, 1e9, 4, true), (String::new(), "▏", 3));
        assert_eq!(bar(0.0, 8.0, 4, true), (String::new(), "", 4));
        assert_eq!(bar(1.0, 1e9, 4, false), ("#".into(), "", 3));
        for v in 0..=100 {
            let (whole, end, left) = bar(f64::from(v), 100.0, 7, true);
            let used = whole.chars().count() + end.chars().count();
            assert_eq!(used + left, 7, "{v}");
        }
    }

    #[test]
    fn a_spark_keeps_zero_missing_and_some_apart() {
        let v = [None, Some(0.0), Some(1.0), Some(100.0)];
        assert_eq!(spark(&v, 4, true), " ▁▂█");
        assert_eq!(spark(&v, 4, false), " _.#");
        assert_eq!(spark(&v, 9, true), "  ▁▁▂▂██ ", "two cells a day");
        assert_eq!(spark(&v, 2, true), "▂█", "the oldest days go first");
        let flat = [Some(5.0), Some(5.0)];
        assert_eq!(spark(&flat, 2, true), "██", "level, and not on zero");
        assert_eq!(spark(&[], 3, true), "   ");
    }

    #[test]
    fn one_huge_day_does_not_flatten_the_others() {
        let mut days = vec![0, 0, 2, 3, 5, 4, 1, 6, 3, 2, 4];
        days.push(500);
        let top = heat_top(days.iter().copied());
        assert_eq!(top, 6);
        assert_eq!(heat_step(0, top), 0);
        assert_eq!(heat_step(1, top), 1);
        assert_eq!(heat_step(5, top), 4);
        assert_eq!(heat_step(500, top), 4);
        assert_eq!(heat_step(u32::MAX, u32::MAX), 4);
        assert_eq!(
            heat_top([1, 1].into_iter()),
            4,
            "a single task is not busiest"
        );
        assert_eq!(heat_top(std::iter::empty()), 4);
    }
}
