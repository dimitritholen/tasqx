//! A resolved theme and its roles.

use std::collections::BTreeMap;

use crate::theme::caps::{Caps, ColorDepth};
use crate::theme::rgb::{Rgb, LINE_FLOOR, TEXT_FLOOR};
use crate::theme::style::Style;

/// A named, resolved theme: palette anchors, role styles, and the urgency ramp.
#[derive(Clone, Debug)]
pub struct Theme {
    pub name: String,
    pub(super) palette: BTreeMap<String, Rgb>,
    pub(super) roles: BTreeMap<String, Style>,
    /// Roles that read another role until a theme file names them: the key
    /// strip of a theme that paints no ground is `accent` keys over `muted`
    /// words, whatever a file makes of those two.
    pub(super) derived: BTreeMap<String, String>,
    pub(super) ramp: Vec<Rgb>,
}

impl Theme {
    /// Look up a role's style; unknown roles render as plain text.
    pub fn role(&self, name: &str) -> Style {
        match (self.roles.get(name), self.derived.get(name)) {
            (Some(style), _) => *style,
            (None, Some(source)) => self.role(source),
            (None, None) => Style::default(),
        }
    }

    /// Set each role's [`Style::ground`] from the canvas, and a key's from
    /// the strip, after the roles are final: built, or merged with a file.
    pub(super) fn grounded(mut self) -> Theme {
        let canvas = self.role("surface.canvas").bg;
        let strip = self.role("surface.keys").bg.or(canvas);
        for (name, style) in self.roles.iter_mut() {
            style.ground = match name.as_str() {
                "surface.key" => strip,
                n if HEAT_ROLES.contains(&n) => None,
                _ => canvas,
            };
        }
        self
    }

    /// `role` read on `band`'s background, for words laid on a band that
    /// keep their own colour, as the selected task's context line keeps its
    /// priority, urgency and tags (task #153). The style carries the band's
    /// background, so a 256- or 16-colour terminal is sent the index that
    /// reads on it ([`Rgb::index_on`]). Words that would read under 4.5:1 on
    /// the band at truecolor (a theme file's choice) take the band's own
    /// words instead. A band with no background (a theme that paints no
    /// ground) leaves the role as it is.
    pub fn role_on(&self, role: &str, band: &str) -> Style {
        self.on(self.role(role), band)
    }

    /// [`Theme::ramp_style`] read on `band`'s background, as
    /// [`Theme::role_on`] reads a role.
    pub fn ramp_on(&self, t: f64, band: &str) -> Style {
        self.on(self.ramp_style(t), band)
    }

    fn on(&self, mut s: Style, band: &str) -> Style {
        let b = self.role(band);
        let Some(bg) = b.bg else { return s };
        if s.fg
            .is_none_or(|fg| crate::html::contrast_ratio(fg, bg) < TEXT_FLOOR)
        {
            s.fg = b.fg;
        }
        s.bg = Some(bg);
        s.ground = Some(bg);
        s
    }

    /// The heatmap's four steps of work, when this theme and `depth` keep them
    /// apart: as the terminal shows them, each at least 1.2 times lighter than
    /// the last, or each that much darker, so the order survives without
    /// telling hues apart, and each at least 3:1 on the canvas this theme
    /// paints, a file's own included. `None` (no colour, 16 colours, `mono`,
    /// slate at 256, or a theme file whose steps are too close, out of order
    /// or lost in its canvas) means the caller must tell them apart by glyph.
    pub fn heat(&self, depth: ColorDepth) -> Option<[Style; 4]> {
        let steps = HEAT_ROLES.map(|r| self.role(r));
        let shown = |c: Rgb| match depth {
            ColorDepth::Truecolor => Some(c),
            ColorDepth::Ansi256 => Some(Rgb::reference(c.to_xterm256())),
            ColorDepth::Ansi16 | ColorDepth::None => None,
        };
        let canvas = self.role("surface.canvas").bg.and_then(shown);
        let mut light: Vec<f64> = Vec::new();
        for s in &steps {
            let shown = shown(s.fg?)?;
            if canvas.is_some_and(|on| crate::html::contrast_ratio(shown, on) < LINE_FLOOR) {
                return None;
            }
            // Contrast with black is luminance, whichever way the ramp runs.
            light.push(crate::html::contrast_ratio(shown, Rgb::new(0, 0, 0)));
        }
        let apart = |up: bool| {
            light
                .windows(2)
                .all(|w| if up { w[1] / w[0] } else { w[0] / w[1] } >= 1.2)
        };
        (apart(true) || apart(false)).then_some(steps)
    }

    /// Paint `text` with the named role at the given capability.
    pub fn paint(&self, role: &str, text: &str, caps: &Caps) -> String {
        self.role(role).paint(text, caps)
    }

    /// A named palette anchor (for the HTML palette export).
    pub fn palette_color(&self, name: &str) -> Option<Rgb> {
        self.palette.get(name).copied()
    }

    /// The urgency ramp's anchors, quiet first (D119).
    pub fn ramp(&self) -> &[Rgb] {
        &self.ramp
    }

    /// The ramp anchor for a position `t` on the urgency scale (0..=1, where 1
    /// is "as urgent as an overdue task"). None when the theme defines no ramp
    /// (e.g. `mono`).
    ///
    /// Read in BANDS, one per anchor, and never blended (D119). With `n`
    /// anchors, band `i` covers `t` in `[i/(n-1), (i+1)/(n-1))` and the last
    /// anchor is reached only at the top. The built-ins' three anchors
    /// therefore change at 6 and at 12. A blend from a grey low stop to
    /// `warn` passes through a dark tan that reads as more orange than `warn`
    /// itself, which put M rows visually above H rows. The gauge's length
    /// already carries the magnitude, so all the colour has to say is which
    /// threshold a row has crossed.
    pub fn ramp_band(&self, t: f64) -> Option<Rgb> {
        let last = self.ramp.len().checked_sub(1)?;
        let i = (t.clamp(0.0, 1.0) * last as f64).floor() as usize;
        Some(self.ramp[i.min(last)])
    }

    /// The urgency ramp as a `Style` for a position on the urgency scale.
    pub fn ramp_style(&self, t: f64) -> Style {
        let mut base = self.ramp_band(t).map_or_else(Style::default, Style::fg);
        base.ground = self.role("surface.canvas").bg;
        // The top band is bold in every theme, `mono` included, because
        // `NO_COLOR` keeps emphasis and drops hue. The `overdue` role pairs
        // `danger` with bold for the same reason. Nothing below the top band
        // is bold, so the one emphasis left spends where it matters.
        if t >= 1.0 {
            base.bold()
        } else {
            base
        }
    }

    /// Names of the roles this theme defines (for `theme show`).
    pub fn role_names(&self) -> Vec<String> {
        let names: std::collections::BTreeSet<&String> =
            self.roles.keys().chain(self.derived.keys()).collect();
        names.into_iter().cloned().collect()
    }
}

/// The roles a full-screen view paints its ground with (D301). Every built-in
/// defines all five, so a screen reads them without asking whether the theme
/// has them:
///
/// - `surface.canvas`: the whole frame, body text on the theme's ground.
/// - `surface.selected`: the band under the selected row; its foreground
///   replaces every colour on that row, so a state word stays readable on it.
/// - `surface.context`: the quieter band under the selected row's facts.
/// - `surface.keys`: the key strip, and its descriptions.
/// - `surface.key`: a key in the strip.
///
/// A theme that paints no ground (`nord` and the other upstream palettes)
/// leaves the first three empty, so they draw nothing, and sets the strip to
/// its `muted` and `accent` roles: exactly what those screens drew before.
pub const SURFACE_ROLES: [&str; 5] = [
    "surface.canvas",
    "surface.selected",
    "surface.context",
    "surface.keys",
    "surface.key",
];

/// The colours of the dashboard's charts, each read from an older role until a
/// theme file names it (D318), so a file that moves `project` or `tag` moves
/// the line drawn in it too. `chart.open` is the open tasks wherever they are
/// drawn, `chart.scope` the burndown's scope line, `chart.done` finished work
/// and `chart.time` a length of time.
pub const CHART_ROLES: [(&str, &str); 4] = [
    ("chart.open", "project"),
    ("chart.scope", "tag"),
    ("chart.done", "timer.active"),
    ("chart.time", "tag"),
];

/// The activity heatmap's steps, a quiet day to the busiest (D318); a day with
/// nothing done is a dot in `muted`, told apart by its shape. They fill cells
/// and never carry words, so the floor for words does not move them: a step
/// nudged to 4.5:1 would land on its neighbour.
pub const HEAT_ROLES: [&str; 4] = ["heat.1", "heat.2", "heat.3", "heat.4"];

#[cfg(test)]
mod tests;
