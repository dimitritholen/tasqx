//! The header's counts.

use ratatui::style::Style as RtStyle;
use ratatui::text::Span;

use super::fit::mid;
use super::styles::styles;
use crate::theme::{Caps, Theme};
use crate::tui::dashboard::model::Dashboard;
use crate::tui::{rt_style, task_row as row};

/// The header line's spans.
///
/// Names no project (#200/D62). Every count here is STORE-WIDE, and the bar
/// used to set the default project's name beside them — `tasqx work · 5 open`
/// on a store with more than one project, while the PROJECTS panel eight
/// lines below, built from the same snapshot, gave `work` a different `open`.
/// Nothing was miscounted; the line simply put a name next to numbers that
/// were not its, with no way for a reader to tell which half to believe. The
/// default project is still marked — the `*` `project.list` already spends on
/// it — in the PROJECTS panel, which is the one place a project name and a
/// project's own counts are the same row. A header scope strip that makes the
/// counts follow a chosen project is D62's fuller fix and is not this one.
///
/// `done/week` is PULSE's seven days (D318): the tile under it says the same.
pub fn status_line(dash: &Dashboard, width: u16, theme: &Theme, caps: &Caps) -> Vec<Span<'static>> {
    let bar = &dash.status;
    let s = styles(theme, caps);
    let header = rt_style(theme.role("header"), caps);
    let mut spans = vec![Span::styled("tasqx".to_string(), header)];
    let sep = || Span::styled(mid(caps.unicode), s.muted);

    // Zero counts stay legible rather than turning invisible: colour is
    // emphasis here, never the only channel.
    spans.push(sep());
    // Named, not left plain: the line is drawn over the frame's rule, and a
    // word with no colour would take the rule's (task #153).
    spans.push(Span::styled(format!("{} open", bar.open), s.muted));
    let mut budget = width as usize;
    for sp in &spans {
        budget = budget.saturating_sub(row::cells(&sp.content));
    }
    // Narrow terminals drop the tail fields rather than truncating mid-word.
    let extras: [(String, RtStyle); 5] = [
        (
            format!("{} active", bar.active),
            if bar.active > 0 { s.active } else { s.muted },
        ),
        (
            format!("{} overdue", bar.overdue),
            if bar.overdue > 0 { s.overdue } else { s.muted },
        ),
        (
            format!("{} blocked", bar.blocked),
            if bar.blocked > 0 { s.warn } else { s.muted },
        ),
        (
            format!("{} triage", bar.triage),
            if bar.triage > 0 { s.warn } else { s.muted },
        ),
        (format!("{} done/week", dash.pulse.done[0]), s.muted),
    ];
    for (text, style) in extras {
        let need = row::cells(&text) + 3;
        if need > budget {
            break;
        }
        budget -= need;
        spans.push(sep());
        spans.push(Span::styled(text, style));
    }
    spans
}
