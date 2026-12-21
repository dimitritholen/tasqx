//! The burndown as a step line, with the sentence under it.

use jiff::civil::Date;

use crate::chart::burndown::RemainingPoint;
use crate::chart::day_word;
use crate::chart::step_line::{lay_ideal, plot_step_line, split_runs, LineGlyphs};
use crate::theme::Ctx;

/// How many rows a standalone burndown plots over.
///
/// Eight is what it takes for a step to read as a step: a thirteen-task swing
/// on a twenty-five-task chart moves four rows, which is a shape, where on the
/// single row this replaced it moved three of eight glyph levels, which is a
/// texture. The dashboard's panel passes its own smaller number.
pub const BURNDOWN_ROWS: usize = 8;

/// Draw the remaining-open series as a step line with the ideal beside it.
///
/// The chart answers one question — is this burning down — and the shape of
/// the line is the answer. What it replaces could not give one: a one-row
/// sparkline, coloured by the same value its height already carried, with the
/// colour running hot at "almost done" and cold at "barely started". Every
/// reading of it had to be done from the sentence underneath.
pub fn render_burndown(
    ctx: &Ctx,
    series: &[RemainingPoint],
    scope_label: &str,
    had_any_task: bool,
) -> String {
    render_burndown_sized(ctx, series, scope_label, had_any_task, BURNDOWN_ROWS)
}

/// [`render_burndown`] over a caller's own row budget, for a panel that has
/// fewer than a screen.
///
/// The series is the historically-correct remaining-open count per day the
/// CALLER computed — see `render_throughput` for why that is a parameter.
///
/// `had_any_task` (#234 item 6) is whether the scope this burndown covers has
/// EVER held a task — a fact the series alone cannot carry, because "the whole
/// series is zero" means two different things: a real backlog that got cleared
/// (worth an axis and a "cleared" verdict) and a store that never had a task to
/// begin with (worth neither — there is no axis to draw and nothing was
/// cleared).
///
/// This used to document itself as "compact columns, not §8's dual
/// ideal-vs-actual line — that one belongs to the HTML report". That split is
/// retired: §8 sketched the line for the terminal all along, and D80 ruled it
/// outright ("connected rounded step-lines over a dotted ideal"). The cumulative
/// scope-added series D80 names beside it is NOT drawn here — `burndown` does
/// not compute it — and stays open under that ruling.
pub fn render_burndown_sized(
    ctx: &Ctx,
    series: &[RemainingPoint],
    scope_label: &str,
    had_any_task: bool,
    rows: usize,
) -> String {
    let mut out = String::new();

    if !had_any_task {
        out.push_str(&ctx.paint("header", "remaining open"));
        out.push('\n');
        out.push_str(&format!("  {}\n", ctx.paint("muted", "no open tasks yet")));
        return out;
    }

    let first = series.first().map(|p| p.remaining).unwrap_or(0);
    let last = series.last().map(|p| p.remaining).unwrap_or(0);
    let max = series.iter().map(|p| p.remaining).max().unwrap_or(0).max(1);
    let delta = i64::from(last) - i64::from(first);
    let day = day_word(series.len() as i64);

    // The facts go on the line the chart opens with, where `list` and `agenda`
    // put theirs (D117 rule 8): the shape says whether it is burning down, and
    // this line says by how much and from what.
    let trend = if delta < 0 {
        format!("down {} over {} {day}", -delta, series.len())
    } else if delta > 0 {
        format!("up {delta} over {} {day}", series.len())
    } else {
        format!("flat over {} {day}", series.len())
    };
    let facts = format!(
        "{last} left {m} {trend}{proj}",
        m = ctx.mid(),
        proj = project_finish(series.len(), i64::from(last), delta, ctx.mid())
    );
    out.push_str(&format!(
        "{}   {}\n\n",
        ctx.paint(
            "header",
            &format!("remaining open {} {scope_label}", ctx.mid())
        ),
        ctx.paint("muted", &facts)
    ));

    // The gutter holds the two labels the axis needs and nothing else. A row
    // per value would be a table with a picture in it.
    let gutter = format!("{max}").len().max(1);
    let plot_cols = ctx
        .cols
        .saturating_sub(gutter + 4)
        .clamp(10, series.len().max(10) * 3);

    let g = LineGlyphs::new(ctx.caps.unicode);
    let values: Vec<u32> = series.iter().map(|p| p.remaining).collect();
    let mut grid = plot_step_line(&values, rows, plot_cols, max, &g);
    lay_ideal(&mut grid, first, rows, plot_cols, max, &g);

    let (tick, spine, corner, rule) = if ctx.caps.unicode {
        ('┤', '│', '└', '─')
    } else {
        ('+', '|', '+', '-')
    };

    // A tick means "this row is labelled". Drawing one on every row put five
    // unlabelled `┤` down the axis, which reads as a scale whose numbers went
    // missing rather than as a scale with two.
    let last_row = rows.saturating_sub(1);
    for (y, row) in grid.iter().enumerate() {
        let (label, mark) = if y == 0 {
            (format!("{max:>gutter$}"), tick)
        } else if y == last_row {
            (format!("{:>gutter$}", 0), tick)
        } else {
            (" ".repeat(gutter), spine)
        };
        // The ideal is a reference and recedes; the line is the data and does
        // not. Painting them apart is what lets one row carry both without the
        // reader having to work out which is which.
        let painted: String = split_runs(row.iter().copied(), g.ideal)
            .into_iter()
            .map(|(is_ideal, part)| {
                if is_ideal {
                    ctx.paint("chart.ideal", &part)
                } else {
                    ctx.paint("accent", &part)
                }
            })
            .collect();
        out.push_str(&format!(
            "  {} {} {painted}\n",
            ctx.paint("muted", &label),
            ctx.paint("muted", &mark.to_string())
        ));
    }
    out.push_str(&format!(
        "  {} {}\n",
        " ".repeat(gutter),
        ctx.paint(
            "muted",
            &format!("{corner}{}", rule.to_string().repeat(plot_cols + 1))
        )
    ));
    out.push_str(&format!(
        "  {} {}\n",
        " ".repeat(gutter),
        ctx.paint(
            "muted",
            &axis_labels(
                series.first().unwrap().date,
                series.last().unwrap().date,
                plot_cols + 1,
                ctx.caps.unicode
            ),
        ),
    ));
    out
}

/// The two ends of the time axis, in the calendar words `list` and `agenda`
/// use (D133). Measured from the last day, so a window reaching back past New
/// Year gives its first day a year and not its last.
fn axis_labels(first: Date, last: Date, width: usize, unicode: bool) -> String {
    let fs = crate::render::calendar_date(first, last);
    let ls = crate::render::calendar_date(last, last);
    let arrow = if unicode { "→" } else { "->" };
    if width <= fs.len() + ls.len() + 1 {
        format!("{fs} {arrow} {ls}")
    } else {
        let pad = width - fs.len() - ls.len();
        format!("{fs}{}{ls}", " ".repeat(pad))
    }
}

/// The clearing estimate beside the trend clause — derived from the SAME
/// rate `render_burndown_sized` already computed for that clause (`delta`
/// over the full `len`-day window), not a second rate of its own.
///
/// It used to average a *different* window: the trend clause read "flat over
/// 30 days" (or even "up") from the whole span, while this recomputed its own
/// rate over the last `min(7, n)` days and could disagree with the sentence
/// right next to it — "flat over 30 days · ~30d to clear at current rate" is
/// two windows contradicting each other under one summary. One rate over the
/// stated window means: a window that is flat or rising has no rate a
/// clearing date can come from, so the estimate is omitted rather than
/// printed from a rate the trend clause never mentioned.
fn project_finish(len: usize, last: i64, delta: i64, mid: &str) -> String {
    if len < 2 {
        return String::new();
    }
    if last == 0 {
        return format!(" {mid} cleared");
    }
    if delta >= 0 {
        // Flat (delta == 0) or rising (delta > 0): the window's own rate is
        // not falling, so "days to clear" has no window to project from.
        return String::new();
    }
    let per_day = (-delta) as f64 / (len - 1) as f64;
    let days = (last as f64 / per_day).ceil() as i64;
    format!(" {mid} ~{days}d to clear at current rate")
}

#[cfg(test)]
mod tests;
