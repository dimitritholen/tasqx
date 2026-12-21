//! TOKENS: the four buckets per project.

use ratatui::text::{Line, Span};

use super::fit::{empty, mid, split_row};
use super::PanelCtx;
use crate::tokens;
use crate::tui::dashboard::model::Dashboard;
use crate::tui::task_row as row;

pub(super) fn tokens_body(dash: &Dashboard, ctx: &PanelCtx) -> Vec<Line<'static>> {
    let (s, w, height, unicode) = (&ctx.s, ctx.w, ctx.height, ctx.unicode());
    let rows = &dash.tokens.rows;
    if rows.is_empty() {
        return empty("no token spend attributed yet", ctx);
    }
    let height = height as usize;
    // The four buckets, never summed into one number and never priced (D48),
    // on as many lines as they need: cut, the line would lose the two a
    // reader pays most for.
    let mut legend: Vec<String> = Vec::new();
    for (i, (_, short, _)) in tokens::BUCKETS.iter().enumerate() {
        let part = format!("{short} {}", tokens::compact(dash.tokens.totals[i]));
        match legend.last_mut() {
            Some(l) if row::cells(l) + 3 + row::cells(&part) <= w || height < 4 => {
                l.push_str(mid(unicode));
                l.push_str(&part);
            }
            _ => legend.push(part),
        }
    }
    let visible = height.saturating_sub(legend.len()).max(1);
    let mut out: Vec<Line<'static>> = rows
        .iter()
        .take(visible)
        .map(|r| {
            let name = r.name().unwrap_or("(none)");
            let total = tokens::compact(r.total());
            Line::from(Span::styled(split_row(name, &total, w, unicode), s.project))
        })
        .collect();
    out.extend(
        legend
            .iter()
            .map(|l| Line::from(Span::styled(row::cut(l, w, unicode), s.muted))),
    );
    out
}
