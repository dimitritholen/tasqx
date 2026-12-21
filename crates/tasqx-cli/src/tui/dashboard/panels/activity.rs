//! ACTIVITY: a cell a day.

use jiff::civil::Date;
use jiff::ToSpan;
use ratatui::style::Style as RtStyle;
use ratatui::text::{Line, Span};

use super::fit::{cell, empty, first_fit, mid};
use super::PanelCtx;
use crate::render;
use crate::tui::dashboard::charts;
use crate::tui::dashboard::model::{self, Dashboard};
use crate::tui::rt_style;

/// How a day on the heatmap is drawn. Nothing done is a dot; work is a square
/// in the ramp's colour where the terminal keeps the steps apart, else a glyph
/// of its own per step, so no step rests on a colour nobody can see (D318).
struct Heat {
    colour: Option<[RtStyle; 4]>,
    unicode: bool,
    muted: RtStyle,
    done: RtStyle,
}

impl Heat {
    fn of(ctx: &PanelCtx) -> Self {
        let steps = if ctx.unicode() {
            ctx.theme.heat(ctx.caps.depth)
        } else {
            None
        };
        Heat {
            colour: steps.map(|h| h.map(|st| rt_style(st, ctx.caps))),
            unicode: ctx.unicode(),
            muted: ctx.s.muted,
            done: ctx.s.chart_done,
        }
    }

    fn step(&self, step: usize) -> Span<'static> {
        if let (Some(c), 1..) = (&self.colour, step) {
            return Span::styled("■", c[step - 1]);
        }
        let glyphs = if self.unicode {
            ["·", "░", "▒", "▓", "█"]
        } else {
            [".", ":", "+", "*", "#"]
        };
        Span::styled(glyphs[step], if step == 0 { self.muted } else { self.done })
    }
}

/// The ACTIVITY panel: tasks done per day as a calendar (D318, style F).
///
/// A column is a week and a row a weekday, newest week on the right, as many
/// weeks as fit up to a year. Below seven rows a calendar has no room for its
/// weekdays, so each row is a run of days instead, two weeks or more, led by
/// the date it starts on. A day before the store's first task is left blank:
/// nothing was recorded, which is not a day of nothing done.
pub(super) fn activity_body(dash: &Dashboard, ctx: &PanelCtx) -> Vec<Line<'static>> {
    let (s, w, height, unicode) = (&ctx.s, ctx.w, ctx.height as usize, ctx.unicode());
    let a = &dash.activity;
    let Some(since) = a.since else {
        return empty("nothing done yet — finished tasks show here", ctx);
    };
    let today = dash.today;
    let first_age = model::Activity::age(today, since);
    if a.done.iter().all(|n| *n == 0) {
        let since = if first_age < model::ACTIVITY_DAYS as i64 {
            format!("since {}", render::calendar_date(since, today))
        } else {
            "in a year".to_string()
        };
        return empty(
            &format!("nothing done {since} — finished tasks show here"),
            ctx,
        );
    }
    let heat = Heat::of(ctx);
    let weekday = today.weekday().to_monday_zero_offset() as i64;
    // `None` for a day to come or one before the record.
    let count = |ago: i64| -> Option<u32> {
        (0..=first_age)
            .contains(&ago)
            .then(|| a.done.get(ago as usize).copied())
            .flatten()
    };
    let date = |ago: i64| today.saturating_sub(ago.days());
    let day = |ago: i64, top: u32| match count(ago) {
        Some(n) => heat.step(charts::heat_step(n, top)),
        None => Span::raw(" "),
    };

    let calendar = height >= 7 && w >= 24;
    let side = calendar && height < 9;
    // A strip's date gives way to its days: a week is thirteen cells.
    let lead = match (calendar, w) {
        (true, _) => 4,
        (false, 20..) => 7,
        (false, _) => 0,
    };
    // The key beside the days, and what they add up to where that fits too.
    let per_side = match (side, w) {
        (false, _) => 0,
        (true, ..40) => 8,
        (true, _) => 11,
    };
    let cells = w.saturating_sub(lead + per_side).div_ceil(2);
    let most = model::ACTIVITY_DAYS / 7;
    // The first day on screen, as days ago. Both arrangements start on a
    // Monday and end on the Sunday of this week.
    let rows = height.saturating_sub(1).max(1);
    let per_row = (cells / 7).max(1);
    // A year where it was recorded, and half a year at least: a wide panel
    // over a young store would be mostly a blank it has nothing to say about.
    let known = a.weeks(today);
    let weeks = if calendar {
        cells.min(most).min(known.max(26))
    } else {
        // No row of nothing but days before the record.
        (per_row * rows)
            .min(most)
            .min(known.next_multiple_of(per_row))
    };
    let oldest = weekday + 7 * (weeks as i64 - 1);
    let on_screen = (0..=oldest).filter_map(count);
    let top = charts::heat_top(on_screen.clone());
    let total: u64 = on_screen.clone().map(u64::from).sum();
    let best = on_screen.max().unwrap_or(0);

    let mut out: Vec<Line<'static>> = Vec::new();
    if calendar {
        if height >= 8 {
            out.push(Line::from(Span::styled(
                format!(
                    "{}{}",
                    " ".repeat(lead),
                    months(weeks, w - lead, oldest, &date)
                ),
                s.muted,
            )));
        }
        const DAYS: [&str; 7] = ["Mon", "", "Wed", "", "Fri", "", "Sun"];
        const KEY: [&str; 5] = ["more", "", "", "", "less"];
        for (r, name) in DAYS.iter().enumerate() {
            let mut spans = vec![Span::styled(cell(name, lead, unicode), s.muted)];
            for c in 0..weeks as i64 {
                if c > 0 {
                    spans.push(Span::raw(" "));
                }
                spans.push(day(oldest - 7 * c - r as i64, top));
            }
            if let Some(word) = KEY.get(r.wrapping_sub(1)).filter(|_| side) {
                spans.push(Span::styled(format!("  {word:<4} "), s.muted));
                spans.push(heat.step(5 - r));
            }
            if r == 6 && per_side == 11 {
                let text = format!("  {} done", charts::count(total));
                spans.push(Span::styled(text, s.muted));
            }
            out.push(Line::from(spans));
        }
    } else {
        for r in 0..weeks.div_ceil(per_row) {
            let start = oldest - (7 * per_row * r) as i64;
            let label = render::calendar_date(date(start), today);
            let label = if lead == 7 { label } else { String::new() };
            let mut spans = vec![Span::styled(cell(&label, lead, unicode), s.muted)];
            for i in 0..(7 * per_row) as i64 {
                if i > 0 {
                    spans.push(Span::raw(" "));
                }
                spans.push(day(start - i, top));
            }
            out.push(Line::from(spans));
        }
    }
    if side || out.len() >= height {
        return out;
    }

    let m = mid(unicode);
    let legend = |tail: String| {
        let mut v = vec![Span::styled(cell("", lead, unicode) + "less ", s.muted)];
        for i in 0..5 {
            v.push(heat.step(i));
            v.push(Span::raw(" "));
        }
        v.push(Span::styled(format!("more{tail}"), s.muted));
        v
    };
    let total = charts::count(total);
    let when = if first_age < oldest {
        format!("since {}", render::calendar_date(since, today))
    } else {
        format!("in {weeks} weeks")
    };
    let bare: Vec<Span<'static>> = legend(String::new())
        .into_iter()
        .enumerate()
        .map(|(i, sp)| {
            if i == 0 {
                Span::styled("less ", s.muted)
            } else {
                sp
            }
        })
        .collect();
    out.push(first_fit(
        vec![
            legend(format!("{m}{total} done {when}{m}most in a day {best}")),
            legend(format!("{m}{total} done {when}")),
            legend(format!("{m}{total} done")),
            legend(String::new()),
            bare,
        ],
        w,
        unicode,
    ));
    out
}

/// The month names over the calendar's columns, each at the first week that
/// starts in it. A name that would run into the next, or past `room`, is left
/// out: only the month cut off at either edge can.
fn months(weeks: usize, room: usize, oldest: i64, date: &dyn Fn(i64) -> Date) -> String {
    let month = |c: usize| date(oldest - 7 * c as i64).month();
    let starts: Vec<usize> = (0..weeks)
        .filter(|c| *c == 0 || month(*c) != month(c - 1))
        .collect();
    let mut out = String::new();
    for (i, c) in starts.iter().enumerate() {
        let next = starts.get(i + 1).map_or(room + 1, |n| n * 2);
        if c * 2 + 3 >= next {
            continue;
        }
        out.push_str(&" ".repeat(c * 2 - out.len()));
        out.push_str(tasqx_core::datetime::month_abbrev(month(*c)).unwrap_or(""));
    }
    out
}
