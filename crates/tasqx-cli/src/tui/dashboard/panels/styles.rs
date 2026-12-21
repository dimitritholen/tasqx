//! The styles a panel body is drawn in.

use ratatui::style::Style as RtStyle;

use crate::theme::{Caps, Theme};
use crate::tui::rt_style;

pub(super) struct Styles {
    pub(super) muted: RtStyle,
    pub(super) accent: RtStyle,
    pub(super) warn: RtStyle,
    pub(super) overdue: RtStyle,
    pub(super) active: RtStyle,
    pub(super) project: RtStyle,
    /// The charts' own colours (`theme::CHART_ROLES`, D318).
    pub(super) chart_open: RtStyle,
    pub(super) chart_scope: RtStyle,
    pub(super) chart_done: RtStyle,
    pub(super) chart_time: RtStyle,
    /// An axis, or a seam between tiles.
    pub(super) frame: RtStyle,
    pub(super) plain: RtStyle,
    /// The one figure of a tile or a line that is read first.
    pub(super) strong: RtStyle,
    /// The selected row's band (`surface.selected`, D301): empty under a
    /// theme that paints no ground, so the glyph stays the whole cursor.
    pub(super) selected: RtStyle,
    /// The band under the selected task's context line
    /// (`surface.context`, D312).
    pub(super) context: RtStyle,
}

pub(super) fn styles(theme: &Theme, caps: &Caps) -> Styles {
    Styles {
        muted: rt_style(theme.role("muted"), caps),
        accent: rt_style(theme.role("accent"), caps),
        warn: rt_style(theme.role("warn"), caps),
        overdue: rt_style(theme.role("overdue"), caps),
        active: rt_style(theme.role("timer.active"), caps),
        project: rt_style(theme.role("project"), caps),
        chart_open: rt_style(theme.role("chart.open"), caps),
        chart_scope: rt_style(theme.role("chart.scope"), caps),
        chart_done: rt_style(theme.role("chart.done"), caps),
        chart_time: rt_style(theme.role("chart.time"), caps),
        frame: rt_style(theme.role("card.frame"), caps),
        plain: RtStyle::default(),
        strong: rt_style(theme.role("card.strong"), caps),
        selected: rt_style(theme.role("surface.selected"), caps),
        context: rt_style(theme.role("surface.context"), caps),
    }
}
