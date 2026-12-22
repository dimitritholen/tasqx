//! The styles of a row, on the ground and on the band.

use ratatui::style::Style;

use crate::theme::{Caps, Theme};
use crate::tui::rt_style;

/// Which ground a drawn line takes: the caller lays it, because the
/// dashboard builds lines and `pick` paints cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ground {
    Plain,
    /// The selected task's title lines (`surface.selected`).
    Selected,
    /// The selected task's context line (`surface.context`).
    Context,
}

/// The colours of a row's signals on one ground: the canvas, or the
/// selected task's context band (task #153).
pub(super) struct Signals {
    /// The words with no signal of their own: `muted` on the canvas, the
    /// band's own words on it.
    pub(super) plain: Style,
    /// One style per urgency band under the top one, quiet first, read as
    /// [`Theme::ramp_band`] reads them; empty when the theme has no ramp.
    ramp: Vec<Style>,
    /// The top band: bold in every theme, one without a ramp included.
    top: Style,
    pub(super) tag: Style,
}

impl Signals {
    fn of(theme: &Theme, caps: &Caps, band: Option<&str>) -> Self {
        // A theme that paints no band draws the line on the canvas.
        let band = band.filter(|b| theme.role(b).bg.is_some());
        let role = |r: &str| {
            rt_style(
                match band {
                    Some(b) => theme.role_on(r, b),
                    None => theme.role(r),
                },
                caps,
            )
        };
        let at = |t: f64| {
            rt_style(
                match band {
                    Some(b) => theme.ramp_on(t, b),
                    None => theme.ramp_style(t),
                },
                caps,
            )
        };
        // The last anchor is the top band's alone, unless it is the only one.
        let anchors = theme.ramp().len();
        let under = anchors.saturating_sub(1).max(anchors.min(1));
        let ramp = (0..under).map(|i| at(i as f64 / under as f64)).collect();
        Signals {
            plain: match band {
                Some(b) => rt_style(theme.role(b), caps),
                None => role("muted"),
            },
            ramp,
            top: at(1.0),
            tag: role("tag"),
        }
    }

    /// The urgency band's style, as `list`'s gauge is coloured: urgency 12
    /// (`urgency::DUE_WEIGHT`) is the top of the scale.
    pub(super) fn urgency(&self, u: f64) -> Style {
        let t = (u / tasqx_core::urgency::DUE_WEIGHT).clamp(0.0, 1.0);
        if t >= 1.0 {
            return self.top;
        }
        let at = (t * self.ramp.len() as f64).floor() as usize;
        self.ramp.get(at).copied().unwrap_or(self.plain)
    }
}

/// The roles a row reads, resolved once per frame.
pub(crate) struct Look {
    pub(super) muted: Style,
    pub(super) accent: Style,
    /// `priority.H`, `priority.M` and `priority.L`, for the letter.
    priority: [Style; 3],
    /// The signals on the canvas, and on the selected task's context band.
    pub(super) canvas: Signals,
    pub(super) band: Signals,
    /// The selected title: accent and bold, so the row is marked by more
    /// than the glyph where colour is gone (`NO_COLOR`, `mono`), the way
    /// `list`'s cursor row was (D124). Plain on a terminal with no escapes.
    pub(super) chosen: Style,
    pub(super) plain: Style,
    pub(super) warn: Style,
    pub(super) overdue: Style,
    pub(super) running: Style,
    pub(super) project: Style,
}

impl Look {
    pub(crate) fn of(theme: &Theme, caps: &Caps) -> Self {
        let role = |r: &str| rt_style(theme.role(r), caps);
        let accent = role("accent");
        Look {
            muted: role("muted"),
            accent,
            priority: [role("priority.H"), role("priority.M"), role("priority.L")],
            chosen: if caps.ansi {
                accent.add_modifier(ratatui::style::Modifier::BOLD)
            } else {
                accent
            },
            plain: Style::default(),
            warn: role("warn"),
            overdue: role("overdue"),
            running: role("timer.active"),
            project: role("project"),
            canvas: Signals::of(theme, caps, None),
            band: Signals::of(theme, caps, Some("surface.context")),
        }
    }

    pub(super) fn priority(&self, letter: Option<&str>) -> Style {
        match letter {
            Some("H") => self.priority[0],
            Some("M") => self.priority[1],
            Some("L") => self.priority[2],
            _ => self.plain,
        }
    }
}
