//! The one role template that every built-in is made from.

use std::collections::BTreeMap;

use crate::theme::rgb::Rgb;
use crate::theme::roles::{Theme, CHART_ROLES, HEAT_ROLES, SURFACE_ROLES};
use crate::theme::style::{Style, StyleSpec};

/// The canonical role set every built-in defines. Palette anchors: `bg`, `fg`,
/// `accent`, `warn`, `danger`, `muted` plus the role-specific hexes.
///
/// The `card.*` roles are deliberately the same achromatic grays in every
/// colored built-in (D76): the task card's design is "structure recedes into
/// gray, only what you act on is emphasized", and a card that turned blue under
/// nord would put the frame back in competition with the content. The grays are
/// mid-tone on purpose — readable on light and dark grounds alike — and
/// `card.strong` carries no color at all, so emphasis is always the terminal's
/// own strongest foreground. A user theme file can still override all three.
///
/// The urgency ramp follows the same reasoning (D119): its quiet end is that
/// grey (`table.label`'s `#8a8a8a`) in every coloured built-in, and its other
/// two anchors are the palette's own `warn` and `danger`. A cold row should
/// recede. It should not be painted in the green `timer.active` means.
fn build(
    name: &str,
    palette: &[(&str, &str)],
    roles: &[(&str, StyleSpec)],
    ramp: &[&str],
) -> Theme {
    let palette: BTreeMap<String, Rgb> = palette
        .iter()
        .filter_map(|(k, v)| Rgb::parse_hex(v).map(|c| (k.to_string(), c)))
        .collect();
    let resolve = |fg: Option<&str>| -> Option<Rgb> {
        let s = fg?;
        if let Some(c) = Rgb::parse_hex(s) {
            Some(c)
        } else {
            palette.get(s).copied()
        }
    };
    let roles: BTreeMap<String, Style> = roles
        .iter()
        .map(|(k, spec)| {
            (
                k.to_string(),
                Style {
                    fg: resolve(spec.fg.as_deref()),
                    bg: resolve(spec.bg.as_deref()),
                    ground: None,
                    bold: spec.bold.unwrap_or(false),
                    dim: spec.dim.unwrap_or(false),
                    underline: spec.underline.unwrap_or(false),
                },
            )
        })
        .collect();
    let ramp: Vec<Rgb> = ramp.iter().filter_map(|h| Rgb::parse_hex(h)).collect();
    Theme {
        name: name.to_string(),
        palette,
        roles,
        derived: BTreeMap::new(),
        ramp,
    }
    .grounded()
}

/// Emphasis a role carries on top of (or instead of) its hue.
#[derive(Clone, Copy)]
pub(super) enum Em {
    No,
    Bold,
    Dim,
    BoldUnderline,
}

/// Where a role's hue comes from in its palette row: an anchor name (resolved
/// by [`build`]), one of the row's three per-theme hexes, one of its two
/// greys, or nothing at all.
#[derive(Clone, Copy)]
pub(super) enum Hue {
    Named(&'static str),
    Project,
    Tag,
    Timer,
    /// Labels and the quiet end of the ramp: `#8a8a8a` in the themes that
    /// paint no ground (D76, D119), the row's own quiet text in those that do.
    Quiet,
    /// The card's frame: `#585858`, or the painted row's frame grey.
    Frame,
    Plain,
}

/// The one role template every built-in is made from: role, hue, emphasis
/// when the palette row carries hues, and emphasis when it carries none.
/// `mono` (no hues) spends bold and underline where the coloured themes
/// spend colour, so it stays correct on a NO_COLOR or 16-colour terminal.
///
/// Only a line without a colour is dim: the frame and the chart's ideal in
/// `mono`. Dim is a colour the terminal picks, about half of what the theme
/// asked for, so no contrast measured here would hold on screen (task #153).
pub(super) const TEMPLATE: [(&str, Hue, Em, Em); 17] = [
    ("header", Hue::Named("accent"), Em::Bold, Em::Bold),
    ("project", Hue::Project, Em::No, Em::No),
    ("tag", Hue::Tag, Em::No, Em::No),
    ("priority.H", Hue::Named("danger"), Em::Bold, Em::Bold),
    ("priority.M", Hue::Named("warn"), Em::No, Em::No),
    ("priority.L", Hue::Named("muted"), Em::No, Em::No),
    ("overdue", Hue::Named("danger"), Em::Bold, Em::BoldUnderline),
    ("timer.active", Hue::Timer, Em::No, Em::Bold),
    ("muted", Hue::Named("muted"), Em::No, Em::No),
    ("danger", Hue::Named("danger"), Em::Bold, Em::Bold),
    ("warn", Hue::Named("warn"), Em::No, Em::No),
    ("accent", Hue::Named("accent"), Em::No, Em::Bold),
    ("table.label", Hue::Quiet, Em::No, Em::No),
    ("chart.ideal", Hue::Quiet, Em::No, Em::Dim),
    ("card.frame", Hue::Frame, Em::No, Em::Dim),
    ("card.label", Hue::Quiet, Em::No, Em::No),
    ("card.strong", Hue::Plain, Em::Bold, Em::Bold),
];

/// The ground a painted theme draws on, as (foreground, background) pairs,
/// plus the two greys that replace the upstream themes' shared ones.
pub(super) struct Surfaces {
    pub(super) canvas: (&'static str, &'static str),
    pub(super) selected: (&'static str, &'static str),
    pub(super) context: (&'static str, &'static str),
    pub(super) keys: (&'static str, &'static str),
    /// A key's foreground; it sits on `keys`' background.
    pub(super) key: &'static str,
    pub(super) quiet: &'static str,
    pub(super) frame: &'static str,
}

/// One built-in's palette row: the six anchors every built-in sets, then the
/// three hexes the coloured built-ins differ in beyond them (`project`, `tag`,
/// `timer.active`). `hues: None` is a colourless row: roles take no colour,
/// the template's colourless emphasis, and no ramp. `surfaces: Some` is a
/// theme that paints its own ground. One that paints none is read on a dark
/// profile, and its `muted` on its own `bg` too, so nord's and dracula's are
/// their upstream comment colour lifted until it reads on both, and gruvbox's
/// and solarized's the next grey up in their own scale (task #153).
pub(super) struct Palette {
    pub(super) bg: &'static str,
    pub(super) fg: &'static str,
    pub(super) accent: &'static str,
    pub(super) warn: &'static str,
    pub(super) danger: &'static str,
    pub(super) muted: &'static str,
    pub(super) hues: Option<[&'static str; 3]>,
    /// The activity heatmap's four steps of work ([`HEAT_ROLES`]). One hue,
    /// the running timer's, solved for contrast on `bg`: 3.15:1, then up in
    /// equal ratios.
    pub(super) heat: Option<[&'static str; 4]>,
    pub(super) surfaces: Option<Surfaces>,
}

/// The two greys of the themes that paint no ground (D76, D119).
const QUIET_GREY: &str = "#8a8a8a";
const FRAME_GREY: &str = "#585858";

/// A palette row run through [`TEMPLATE`], then [`SURFACE_ROLES`]. A coloured
/// row's ramp is always its quiet grey, then its own `warn` and `danger`
/// (D119); a colourless row has none.
pub(super) fn from_template(name: &str, p: &Palette) -> Theme {
    let (quiet, frame) = match &p.surfaces {
        Some(s) => (s.quiet, s.frame),
        None => (QUIET_GREY, FRAME_GREY),
    };
    let mut roles: Vec<(&str, StyleSpec)> = TEMPLATE
        .iter()
        .map(|&(role, hue, coloured, colourless)| {
            let (fg, em) = match p.hues {
                Some([project, tag, timer]) => {
                    let fg = match hue {
                        Hue::Named(s) => Some(s),
                        Hue::Project => Some(project),
                        Hue::Tag => Some(tag),
                        Hue::Timer => Some(timer),
                        Hue::Quiet => Some(quiet),
                        Hue::Frame => Some(frame),
                        Hue::Plain => None,
                    };
                    (fg, coloured)
                }
                None => (None, colourless),
            };
            let on = |b: bool| b.then_some(true);
            let spec = StyleSpec {
                fg: fg.map(str::to_string),
                bg: None,
                bold: on(matches!(em, Em::Bold | Em::BoldUnderline)),
                dim: on(matches!(em, Em::Dim)),
                underline: on(matches!(em, Em::BoldUnderline)),
            };
            (role, spec)
        })
        .collect();
    let pair = |(fg, bg): (&str, &str), bold: bool| StyleSpec {
        fg: Some(fg.to_string()),
        bg: Some(bg.to_string()),
        bold: bold.then_some(true),
        ..Default::default()
    };
    // A key carries no ground of its own: it is read on the strip's, so a
    // file that moves the strip moves the keys with it.
    let key = |fg: &str| StyleSpec {
        fg: Some(fg.to_string()),
        bold: Some(true),
        ..Default::default()
    };
    roles.extend(HEAT_ROLES.iter().enumerate().map(|(i, &r)| {
        let fg = p.heat.map(|h| h[i].to_string());
        (
            r,
            StyleSpec {
                fg,
                ..Default::default()
            },
        )
    }));
    let mut derived: BTreeMap<String, String> = CHART_ROLES
        .iter()
        .map(|&(role, from)| (role.to_string(), from.to_string()))
        .collect();
    match &p.surfaces {
        Some(s) => roles.extend(SURFACE_ROLES.into_iter().zip([
            pair(s.canvas, false),
            pair(s.selected, true),
            pair(s.context, false),
            pair(s.keys, false),
            key(s.key),
        ])),
        None => {
            roles.extend(
                SURFACE_ROLES[..3]
                    .iter()
                    .map(|&r| (r, StyleSpec::default())),
            );
            derived.insert("surface.keys".to_string(), "muted".to_string());
            derived.insert("surface.key".to_string(), "accent".to_string());
        }
    }
    let ramp: &[&str] = match p.hues {
        Some(_) => &[quiet, p.warn, p.danger],
        None => &[],
    };
    let mut theme = build(
        name,
        &[
            ("bg", p.bg),
            ("fg", p.fg),
            ("accent", p.accent),
            ("warn", p.warn),
            ("danger", p.danger),
            ("muted", p.muted),
        ],
        &roles,
        ramp,
    );
    theme.derived = derived;
    theme
}
