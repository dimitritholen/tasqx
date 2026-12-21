//! `tasqx chart`: which tasks and events each chart draws.

use serde_json::json;
use tasqx_core::Engine;

use crate::command::ChartKind;
use crate::theme::Ctx;
use crate::tui::dashboard_screen::{burndown_members, events_since, lifecycle_events_since};
use crate::{chart, CmdOutcome};

/// `tasqx chart <kind>`: read the event log and render a native terminal chart.
/// `tasqx chart throughput|heatmap|burndown`.
///
/// Each arm computes its SERIES once and hands the same values to both the
/// renderer and the JSON. The series is the answer; the sparkline is one way of
/// looking at it, and a script that wants the numbers should not have to parse
/// block glyphs back into integers to get them.
pub(crate) fn run_chart(engine: &Engine, ctx: &Ctx, kind: Option<ChartKind>) -> CmdOutcome {
    let anchor = chart::today();
    // Bare `chart` is throughput over the whole store: the chart the other two
    // are variations of (#1124).
    let kind = kind.unwrap_or(ChartKind::Throughput {
        filter: Vec::new(),
        weeks: None,
    });
    Ok(match kind {
        ChartKind::Throughput { filter, weeks } => {
            let weeks = chart::default_weeks(false, weeks);
            // At least 5 weeks back regardless of the display window (#234
            // item 4): the 4-wk velocity is always computed over the last four
            // COMPLETE ISO weeks, which `--weeks 1` alone would clip.
            let events = events_since(engine, anchor, weeks.max(5) * 7 + 7)?;
            let (members, _) = burndown_members(engine, &filter)?;
            let series = chart::throughput(&events, &members, weeks, anchor);
            let velocity = chart::velocity_4wk(&events, &members, anchor);
            let data = series
                .iter()
                .map(|b| {
                    json!({ "iso_year": b.iso_year, "iso_week": b.iso_week, "label": b.label(),
                            "added": b.added, "done": b.done, "net": b.net() })
                })
                .collect::<Vec<_>>();
            (
                json!({ "chart": "throughput", "weeks": weeks, "series": data,
                        "velocity_4wk": velocity }),
                chart::render_throughput(ctx, &series, velocity, members.is_empty()),
            )
        }
        ChartKind::Heatmap {
            filter,
            year,
            weeks,
        } => {
            let weeks = chart::default_weeks(year, weeks);
            let events = events_since(engine, anchor, weeks * 7 + 7)?;
            let (members, _) = burndown_members(engine, &filter)?;
            let days = chart::heatmap(&events, &members, weeks, anchor);
            let data = days
                .iter()
                .map(|d| json!({ "date": d.date.to_string(), "count": d.count }))
                .collect::<Vec<_>>();
            (
                json!({ "chart": "heatmap", "weeks": weeks, "series": data,
                        "current_streak": chart::current_streak(&days, anchor),
                        "best_streak": chart::best_streak(&days) }),
                chart::render_heatmap(ctx, &days, anchor, members.is_empty()),
            )
        }
        ChartKind::Burndown {
            mut filter,
            project,
            days,
        } => {
            let days_n = days.unwrap_or(30);
            // `--project` is shorthand appended to the SAME positional
            // (#663/D173 review finding): through `filter::quote`, never
            // interpolated, for the reason the dashboard's own
            // ⏎-on-PROJECTS composition gives — a project may be
            // named `Home Renovation` or `a (b)`. Appended rather than
            // replacing `filter`, so `chart burndown project:work --project
            // other` (an odd thing to type, but not refused) ANDs both terms
            // exactly as two positional terms would.
            if let Some(p) = project {
                filter.push(format!("project:{}", tasqx_core::filter::quote(&p)));
            }
            // Reported, never swallowed: an unresolvable scope used to render as
            // a cleared burndown, which is a wrong answer wearing the costume of
            // a right one.
            let (members, label) = burndown_members(engine, &filter)?;
            let events = lifecycle_events_since(engine, anchor, days_n + 1)?;
            let series = chart::burndown(&events, &members, days_n, anchor);
            let data = series
                .iter()
                .map(|p| json!({ "date": p.date.to_string(), "remaining": p.remaining }))
                .collect::<Vec<_>>();
            (
                json!({ "chart": "burndown", "days": days_n, "scope": label, "series": data }),
                chart::render_burndown(ctx, &series, &label, !members.is_empty()),
            )
        }
    })
}
