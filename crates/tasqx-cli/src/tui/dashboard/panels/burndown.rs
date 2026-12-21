//! BURNDOWN: scope and open over the window.

use ratatui::style::Style as RtStyle;
use ratatui::text::{Line, Span};

use super::fit::{empty, first_fit, mid};
use super::PanelCtx;
use crate::render;
use crate::tui::dashboard::charts;
use crate::tui::dashboard::model::Dashboard;
use crate::tui::task_row as row;

/// The BURNDOWN panel: open work as a thick line, its scope as a thin one above
/// it, over a y axis of round values and a time axis (D318, style A). The
/// space between the two is what got done.
///
/// The figures under the plot are the key as well: each is written beside the
/// mark its line is drawn with. Without braille the open work is a solid area
/// (style G).
pub(super) fn burndown_body(dash: &Dashboard, ctx: &PanelCtx) -> Vec<Line<'static>> {
    let (s, w, height, unicode) = (&ctx.s, ctx.w, ctx.height as usize, ctx.unicode());
    let b = &dash.burndown;
    let n = b.series.len();
    let Some(from) = b.known_from.filter(|k| *k < n) else {
        return empty("no tasks yet — the line starts with the first", ctx);
    };
    let sp = |t: String, st: RtStyle| Span::styled(t, st);
    let known = |v: Vec<u32>| -> Vec<Option<u32>> {
        v.into_iter()
            .enumerate()
            .map(|(i, v)| (i >= from).then_some(v))
            .collect()
    };
    let open = known(b.series.iter().map(|p| p.remaining).collect());
    let scope = known(b.scope.clone());
    let (now, whole) = (open[n - 1].unwrap_or(0), scope[n - 1].unwrap_or(0));
    let grown = i64::from(whole) - i64::from(scope[from].unwrap_or(0));
    let done = whole.saturating_sub(now);
    let dots = charts::Dots::of(unicode, ctx.braille);
    let (thick, thin) = dots.keys();
    let m = mid(unicode);
    let num = |n: u32| charts::count(u64::from(n));

    // A partial history drawn without saying so would read as the whole one.
    let clipped = if b.truncated {
        format!("clipped{m}")
    } else {
        String::new()
    };
    let figures = |parts: usize| {
        let mut v = vec![
            sp(clipped.clone(), s.warn),
            sp(thick.into(), s.chart_open),
            sp(" open ".into(), s.muted),
            sp(num(now), s.strong),
        ];
        if parts > 0 {
            v.extend([
                sp("  ".into(), s.muted),
                sp(thin.into(), s.chart_scope),
                sp(" scope ".into(), s.muted),
                sp(num(whole), s.plain),
            ]);
        }
        if parts > 2 && grown != 0 {
            v.push(sp(format!(" {grown:+}"), s.muted));
        }
        if parts > 1 {
            v.push(sp(format!("{m}done {}", num(done)), s.muted));
        }
        v
    };
    let mut foot = first_fit((0..4).rev().map(figures).collect(), w, unicode);
    if height < 2 {
        return vec![foot];
    }

    // The time axis joins the plot's corner, so it costs one row; a panel of
    // three rows spends that row on the plot.
    let dated = height >= 4;
    let rows = height - 1 - usize::from(dated);
    let max = scope.iter().chain(&open).flatten().max().copied();
    let (top, ticks) = charts::axis(max.unwrap_or(0), rows);
    let labels: Vec<(usize, String)> = ticks
        .iter()
        .map(|t| (charts::row_of(*t, top, rows), charts::count(*t)))
        .collect();
    let gutter = labels.iter().map(|l| l.1.len()).max().unwrap_or(1);
    let cols = w.saturating_sub(gutter + 1);
    let mut grid = charts::plot(&open, &scope, top, rows, cols, dots);

    if from > 0 {
        let since = render::calendar_date(b.series[from].date, dash.today);
        let blank = cols * from / (n - 1);
        // On the first day the point is the whole chart, so it says its number.
        let point = (from == n - 1).then_some((now, whole));
        annotate(&mut grid, blank, &since, point);
    }

    let (tick, spine, corner, rule) = if unicode {
        ('┤', '│', '└', "─")
    } else {
        ('+', '|', '+', "-")
    };
    let mut out: Vec<Line<'static>> = Vec::new();
    for (y, row) in grid.iter().enumerate() {
        // The top label wins a row two of them want, on a plot of one row.
        let label = labels.iter().rev().find(|l| l.0 == y);
        let mut spans = vec![
            sp(
                format!("{:>gutter$}", label.map_or("", |l| l.1.as_str())),
                s.muted,
            ),
            sp(
                if label.is_some() { tick } else { spine }.to_string(),
                s.frame,
            ),
        ];
        for run in row.chunk_by(|a, b| a.1 == b.1) {
            let style = match run[0].1 {
                charts::Ink::Open => s.chart_open,
                charts::Ink::Scope => s.chart_scope,
                charts::Ink::Blank | charts::Ink::Note => s.muted,
            };
            spans.push(sp(run.iter().map(|c| c.0).collect(), style));
        }
        out.push(Line::from(spans));
    }
    if dated {
        let start = render::calendar_date(b.series[0].date, dash.today);
        let fixed = gutter + 1;
        let ends = row::cells(&start) + "today".len() + 2;
        let line = w.saturating_sub(fixed + ends);
        out.push(Line::from(if line >= 1 {
            vec![
                sp(format!("{}{corner}", " ".repeat(gutter)), s.frame),
                sp(format!("{start} "), s.muted),
                sp(rule.repeat(line), s.frame),
                sp(" today".into(), s.muted),
            ]
        } else {
            vec![sp(
                format!("{}{corner}{}", " ".repeat(gutter), rule.repeat(cols)),
                s.frame,
            )]
        }));
    }
    // The figures start under the plot when they fit there.
    if foot.width() + gutter < w {
        foot.spans.insert(0, sp(" ".repeat(gutter + 1), s.muted));
    }
    out.push(foot);
    out
}

/// Write on the `blank` columns before the store's first day, where they have
/// the room: why they are blank, in words that hold whatever the point beside
/// them says, and on that first day the point's own numbers, `(open, scope)`,
/// each on the row its mark is on.
fn annotate(
    grid: &mut [Vec<(char, charts::Ink)>],
    blank: usize,
    since: &str,
    point: Option<(u32, u32)>,
) {
    use charts::Ink;
    fn write(grid: &mut [Vec<(char, Ink)>], y: usize, x: usize, text: &str) {
        for (cell, c) in grid[y][x..].iter_mut().zip(text.chars()) {
            *cell = (c, Ink::Note);
        }
    }
    let rows = grid.len();
    let mut taken = Vec::new();
    if let Some((open, scope)) = point {
        let row_of = |ink| {
            grid.iter()
                .position(|r| r.last().is_some_and(|c| c.1 == ink))
        };
        // Where the two share a cell only one of them inked it.
        let (at_open, at_scope) = (row_of(Ink::Open), row_of(Ink::Scope));
        let marks = [
            (at_scope.filter(|_| scope > open), scope, "scope"),
            (at_open.or(at_scope), open, "open"),
        ];
        for (y, n, word) in marks {
            let Some(y) = y else { continue };
            let text = format!("{} {word}", charts::count(u64::from(n)));
            // The mark is the last cell; a space either side of the words.
            if let Some(x) = grid[y].len().checked_sub(text.len() + 2) {
                write(grid, y, x, &text);
                taken.push(y);
            }
        }
    }
    let note = [
        format!("no tasks before {since}"),
        format!("starts {since}"),
    ]
    .into_iter()
    .find(|t| t.len() + 2 < blank);
    // The free row nearest the middle.
    let free = (0..rows)
        .filter(|y| !taken.contains(y))
        .min_by_key(|y| y.abs_diff(rows / 2));
    if let (Some(note), Some(y)) = (note, free) {
        write(grid, y, (blank - note.len()) / 2, &note);
    }
}
