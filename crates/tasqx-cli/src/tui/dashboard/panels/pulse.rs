//! PULSE: tiles where they fit, facts in words where they do not.

use ratatui::style::Style as RtStyle;
use ratatui::text::{Line, Span};

use super::fit::{cell, first_fit, mid};
use super::styles::Styles;
use super::tiles::pulse_tiles;
use super::PanelCtx;
use crate::tui::dashboard::model::Dashboard;

/// The narrowest a tile gets before the three stand under one another.
const TILE_MIN: usize = 7;

/// The PULSE panel: how the work is MOVING, where the list says what it is.
///
/// Three stat tiles side by side (D318, style E): done, open and cycle time,
/// each a figure, how it moved, and its days in one row of eighth blocks: the
/// seven the first counts, the burndown's window for the second, and the third's
/// fourteen in pairs. Then the facts that are not a series, while
/// there are rows for them. Too narrow or too low for tiles, each is a line.
pub(super) fn pulse_body(dash: &Dashboard, ctx: &PanelCtx) -> Vec<Line<'static>> {
    let (s, w, height, unicode) = (&ctx.s, ctx.w, ctx.height as usize, ctx.unicode());
    let tiles = pulse_tiles(dash, s, unicode);
    let mut out: Vec<Line<'static>> = Vec::new();
    // Two seams, one cell each, with a space either side when there is room.
    let pad = if w >= 3 * (TILE_MIN + 1) + 6 { " " } else { "" };
    let seams = 2 * (1 + 2 * pad.len());
    let tw = w.saturating_sub(seams) / 3;
    if tw >= TILE_MIN && height >= 3 {
        let bar = if unicode { "│" } else { "|" };
        for row in 0..3 {
            let mut spans = Vec::new();
            for (i, t) in tiles.iter().enumerate() {
                if i > 0 {
                    spans.push(Span::styled(format!("{pad}{bar}{pad}"), s.frame));
                }
                spans.extend(match row {
                    0 => vec![Span::styled(cell(t.label(tw), tw, unicode), s.muted)],
                    1 => t.value(tw, s, unicode),
                    _ => vec![t.spark(tw, unicode)],
                });
            }
            out.push(Line::from(spans));
        }
    } else {
        let label_w = 6.min(w);
        let value_w = w.saturating_sub(label_w).min(12);
        let spark_w = w.saturating_sub(label_w + value_w + 1);
        for t in &tiles {
            let mut spans = vec![Span::styled(
                cell(t.label(label_w - 1), label_w, unicode),
                s.muted,
            )];
            spans.extend(t.value(value_w, s, unicode));
            spans.push(Span::raw(" ".repeat(usize::from(spark_w > 0))));
            spans.push(t.spark(spark_w, unicode));
            out.push(Line::from(spans));
        }
    }
    let facts = pulse_facts(dash, s, w, unicode);
    if height > out.len() + facts.len() {
        out.push(Line::default());
    }
    out.extend(facts);
    out
}

/// What the tiles do not carry: what has been left lying, whether the pile
/// grows, and the longer counts. Every line comes in forms from the sentence
/// down to the bare figures, and the first that fits is drawn: labels go
/// before values do (D313).
fn pulse_facts(dash: &Dashboard, s: &Styles, w: usize, unicode: bool) -> Vec<Line<'static>> {
    if dash.activity.since.is_none() {
        return Vec::new();
    }
    let p = &dash.pulse;
    let m = mid(unicode);
    let span = |t: String, st: RtStyle| Span::styled(t, st);
    let mut out = Vec::new();
    if let Some((id, age)) = p.oldest {
        let head = |label: &str| {
            vec![
                span(label.to_string(), s.muted),
                span(format!("#{id}"), s.accent),
                span(format!(" {age}d"), s.muted),
            ]
        };
        let ge = if unicode { "≥" } else { ">=" };
        let with = |label: &str, tail: String| {
            let mut v = head(label);
            v.push(span(tail, s.warn));
            v
        };
        let n = p.untouched;
        let forms = if n > 0 {
            vec![
                with("oldest ", format!("{m}{n} untouched {ge}14d")),
                with("oldest ", format!("{m}{n} idle {ge}14d")),
                with("", format!("{m}{n} idle {ge}14d")),
                with("", format!("{m}{n} idle")),
                head("oldest "),
                head(""),
            ]
        } else {
            vec![head("oldest "), head("")]
        };
        out.push(first_fit(forms, w, unicode));
    }
    // Growing is the state worth colouring: a backlog that is shrinking needs
    // no attention drawn to it.
    let (figure, style) = match p.churn {
        0 => ("flat".to_string(), s.muted),
        n => (format!("{n:+}"), if n > 0 { s.warn } else { s.active }),
    };
    let days = dash.burndown.days;
    let backlog = |tail: String| {
        vec![
            span("backlog ".into(), s.muted),
            span(figure.clone(), style),
            span(tail, s.muted),
        ]
    };
    out.push(first_fit(
        vec![
            backlog(format!(" over the last {days} days")),
            backlog(format!(" in {days}d")),
            backlog(String::new()),
        ],
        w,
        unicode,
    ));
    let [_, d14, d30] = p.done;
    out.push(first_fit(
        vec![
            vec![
                span("done ".into(), s.muted),
                span(d14.to_string(), s.plain),
                span(format!(" in 14d{m}"), s.muted),
                span(d30.to_string(), s.plain),
                span(" in 30d".into(), s.muted),
            ],
            vec![
                span("done ".into(), s.muted),
                span(format!("{d14}/{d30}"), s.plain),
                span(" 14/30d".into(), s.muted),
            ],
            vec![
                span(format!("{d14}/{d30}"), s.plain),
                span(" done".into(), s.muted),
            ],
        ],
        w,
        unicode,
    ));
    out
}
