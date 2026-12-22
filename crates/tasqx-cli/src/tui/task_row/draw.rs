//! The lines of one row.

use ratatui::text::{Line, Span};

use super::context::{context_units, separator, Kind};
use super::facts::{Edge, Facts};
use super::fit::{Fit, CURSOR, EDGE_GAP, ID_GAP};
use super::look::{Ground, Look};
use super::text::{cells, cut, fill};
use super::title::title_lines;
use crate::render;

/// The row's lines and the ground each takes.
///
/// `selected` gives the row its room; `marked` draws the cursor and the band
/// on it. They differ on a panel that has lost focus: it keeps its selection
/// open, so Tab does not reflow it, but draws no cursor, because the keys act
/// on the focused panel and two cursors would not say which.
pub(crate) fn lines(
    f: &Facts,
    selected: bool,
    marked: bool,
    fit: &Fit,
    look: &Look,
    unicode: bool,
) -> Vec<(Line<'static>, Ground)> {
    let (title_w, edge_on) = fit.title_w();
    let id_w = fit.cols.id_w;
    let marker = match (marked, unicode) {
        (false, _) => "  ",
        (true, true) => "▸ ",
        (true, false) => "> ",
    };
    let edge_text = f.edge.text(unicode);
    let edge_style = match f.edge {
        Edge::Running(_) => look.running,
        Edge::Blocked | Edge::Stalled(_) => look.warn,
        Edge::Overdue => look.overdue,
        Edge::Due(_) | Edge::Nothing => look.muted,
    };
    let titles = if selected {
        title_lines(&f.title, title_w, fit.title_lines, unicode)
    } else {
        vec![cut(&f.title, title_w, unicode)]
    };
    let mut out = Vec::with_capacity(titles.len() + 1);
    let ground = if marked {
        Ground::Selected
    } else {
        Ground::Plain
    };
    for (i, text) in titles.iter().enumerate() {
        let mut spans = if i == 0 {
            // The priority letter in its colour, in the gap before the title
            // (task #153): in cells the row already had, so no title loses a
            // cell to it. The ID stays quiet, so the letter beside it reads.
            let letter = f.priority_letter();
            vec![
                Span::styled(marker, look.accent),
                Span::styled(
                    render::pad(&format!("#{}", f.short_id), id_w + 1),
                    if marked { look.accent } else { look.muted },
                ),
                Span::styled(letter.unwrap_or(" ").to_string(), look.priority(letter)),
                Span::raw(" ".repeat(ID_GAP - 2)),
            ]
        } else {
            vec![Span::raw(" ".repeat(CURSOR + id_w + ID_GAP))]
        };
        spans.push(Span::styled(
            fill(text, title_w, unicode),
            if marked { look.chosen } else { look.plain },
        ));
        if i == 0 && fit.cols.project_w > 0 {
            let name = f.project.as_deref().unwrap_or("");
            spans.push(Span::raw(" ".repeat(EDGE_GAP)));
            spans.push(Span::styled(
                fill(name, fit.cols.project_w, unicode),
                look.project,
            ));
        }
        if i == 0 && edge_on && !edge_text.is_empty() {
            let pad = fit.cols.edge_w.saturating_sub(cells(&edge_text));
            spans.push(Span::raw(" ".repeat(EDGE_GAP + pad)));
            spans.push(Span::styled(edge_text.clone(), edge_style));
        }
        out.push((Line::from(spans), ground));
    }
    if selected && fit.context {
        let indent = CURSOR + id_w + ID_GAP;
        let room = fit.width.saturating_sub(indent);
        // Its signals in their own colours, read on the band when the row
        // is marked and on the canvas when it is not (task #153).
        let on = if marked { &look.band } else { &look.canvas };
        let mut spans = vec![Span::raw(" ".repeat(indent))];
        let sep = Span::styled(separator(unicode), on.plain);
        for (n, (text, kind)) in context_units(f, room, fit.project, unicode)
            .into_iter()
            .enumerate()
        {
            if n > 0 {
                spans.push(sep.clone());
            }
            let style = match kind {
                Kind::Urgency => on.urgency(f.urgency),
                Kind::Tags => on.tag,
                Kind::Plain => on.plain,
            };
            spans.push(Span::styled(text, style));
        }
        out.push((
            Line::from(spans),
            if marked {
                Ground::Context
            } else {
                Ground::Plain
            },
        ));
    }
    out
}
