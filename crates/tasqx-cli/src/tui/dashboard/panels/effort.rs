//! EFFORT: the estimate left, by project.

use ratatui::style::Style as RtStyle;
use ratatui::text::{Line, Span};
use tasqx_core::markdown::dur_compact;

use super::bars::{bar_spans, name_and_bar};
use super::fit::{cell, empty, first_fit, mid, more_line};
use super::PanelCtx;
use crate::tui::dashboard::model::Dashboard;
use crate::tui::task_row as row;

/// How long the work is going to take, one bar per project (D318).
///
/// The bar and its value are the ESTIMATE of the open work, and nothing else.
/// They were the larger of the estimate and the tracked time, so a bar did
/// not say which of the two it was. A project nobody estimated says so.
pub(super) fn effort_body(dash: &Dashboard, ctx: &PanelCtx) -> Vec<Line<'static>> {
    let (s, w, height, unicode) = (&ctx.s, ctx.w, ctx.height as usize, ctx.unicode());
    let e = &dash.effort;
    if e.by_project.is_empty() {
        return empty("nothing estimated or tracked yet", ctx);
    }
    let sp = |t: String, st: RtStyle| Span::styled(t, st);
    let (est, spent) = (dur_compact(e.est_open_secs), dur_compact(e.tracked_secs));
    // "on it", not "tracked": both numbers are scoped to the OPEN rows, so
    // this is time already spent on the work that REMAINS — not the store's
    // lifetime total, which is what `report.summary` reports and what
    // PROJECTS shows per row.
    let head = |left: &str, on: &str| {
        vec![
            sp(est.clone(), s.strong),
            sp(format!("{left}{}", mid(unicode)), s.muted),
            sp(spent.clone(), s.plain),
            sp(on.to_string(), s.muted),
        ]
    };
    let mut out = vec![first_fit(
        vec![
            head(" est left", " tracked on it"),
            head(" est left", " tracked"),
            head(" left", " spent"),
            vec![sp(est.clone(), s.strong), sp(" est left".into(), s.muted)],
        ],
        w,
        unicode,
    )];

    let value = |est: i64| match est {
        0 => "no est".to_string(),
        n => dur_compact(n),
    };
    // A bar per project, scaled to the biggest — the comparison is between
    // projects, and an absolute scale would draw every row the same length on
    // a store where nothing is estimated in days.
    let rows = &e.by_project;
    let top = rows.iter().map(|r| r.1).max().unwrap_or(0) as f64;
    let val_w = rows
        .iter()
        .map(|r| row::cells(&value(r.1)))
        .max()
        .unwrap_or(0);
    let name_of = |n: &Option<String>| n.clone().unwrap_or_else(|| "(none)".into());
    let names: Vec<String> = rows.iter().map(|r| name_of(&r.0)).collect();
    let free = w.saturating_sub(val_w + 2);
    let (name_w, bar_w) = name_and_bar(names.iter().map(String::as_str), free);
    let room = height.saturating_sub(1);
    let shown = if rows.len() > room && room > 1 {
        room - 1
    } else {
        rows.len().min(room)
    };
    for (r, name) in rows.iter().zip(&names).take(shown) {
        let mut spans = vec![sp(cell(name, name_w, unicode), s.project)];
        spans.extend(bar_spans(r.1 as f64, top, bar_w, s.chart_time, unicode));
        spans.push(sp(
            format!("{:>val_w$}", value(r.1)),
            if r.1 > 0 { s.plain } else { s.muted },
        ));
        out.push(Line::from(spans));
    }
    out.extend(
        (room > 1)
            .then(|| more_line(rows.len() - shown, s, w, unicode))
            .flatten(),
    );
    out
}
