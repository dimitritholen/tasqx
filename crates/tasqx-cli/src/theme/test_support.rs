//! What the theme tests measure with: contrast, the floors, and the ground a role is read on.

use crate::theme::caps::ColorDepth;
use crate::theme::rgb::Rgb;
use crate::theme::roles::{Theme, HEAT_ROLES};
use crate::theme::style::Style;

/// A scratch themes directory, unique per test so the suite's threads cannot
/// collide, and never the user's real `~/.config/tasqx/themes`.
pub(super) fn scratch_themes_dir(tag: &str) -> std::path::PathBuf {
    let mut d = std::env::temp_dir();
    d.push(format!("tasqx-theme-diag-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).expect("create scratch themes dir");
    d
}

pub(super) fn write_theme(dir: &std::path::Path, name: &str, src: &str) {
    std::fs::write(dir.join(format!("{name}.toml")), src).expect("write theme file");
}

/// WCAG 2 contrast ratio: the one the HTML report already clears its
/// palette with.
pub(super) fn contrast(a: Rgb, b: Rgb) -> f64 {
    crate::html::contrast_ratio(a, b)
}

pub(super) fn hex(s: &str) -> Rgb {
    Rgb::parse_hex(s).unwrap()
}

/// Roles that draw a line or a frame, not words: WCAG's non-text floor
/// (3:1) applies to them, not the 4.5:1 text floor.
pub(super) const GRAPHIC_ROLES: [&str; 2] = ["card.frame", "chart.ideal"];

/// The contrast floor a role is held to: WCAG's for non-text where it
/// draws a line or fills a cell, the one for text everywhere else.
pub(super) fn floor(role: &str) -> f64 {
    if GRAPHIC_ROLES.contains(&role) || HEAT_ROLES.contains(&role) {
        3.0
    } else {
        4.5
    }
}

/// The background a role's words land on: its own, the strip's for a
/// key, or the canvas.
pub(super) fn ground(t: &Theme, role: &str) -> Option<Rgb> {
    let strip = (role == "surface.key").then(|| t.role("surface.keys").bg);
    t.role(role)
        .bg
        .or(strip.flatten())
        .or(t.role("surface.canvas").bg)
}

/// The colours a role's words and their ground become on a 256- or
/// 16-colour terminal: the reference colours of the indices sent. A role
/// with no colour of its own is read in the canvas's.
pub(super) fn shown(t: &Theme, role: &str, depth: ColorDepth) -> (Rgb, Rgb) {
    let canvas = t.role("surface.canvas");
    let s = t.role(role);
    let fg = s
        .fg_index(depth)
        .or(canvas.fg_index(depth))
        .unwrap_or_else(|| panic!("{} {role} has no colour at {depth:?}", t.name));
    let ground = s
        .ground_index(depth)
        .unwrap_or_else(|| panic!("{} {role} has no ground at {depth:?}", t.name));
    (Rgb::reference(fg), Rgb::reference(ground))
}

/// A dark terminal profile, for the built-ins that paint no ground of
/// their own: the background Windows Terminal showed in task #153's
/// captures. Campbell's own black is darker, so it reads better still.
pub(super) const DARK_PROFILE: &str = "#141414";

/// What a terminal shows for a role's words: its colour at `depth`, or
/// `plain` for a role without one, and half of it when the role is
/// faint, which is how Windows Terminal draws SGR 2.
pub(super) fn displayed(s: &Style, depth: ColorDepth, plain: Rgb) -> Rgb {
    let c = match depth {
        ColorDepth::Truecolor => s.fg,
        _ => s.fg_index(depth).map(Rgb::reference),
    }
    .unwrap_or(plain);
    if s.dim {
        Rgb::new(c.r / 2, c.g / 2, c.b / 2)
    } else {
        c
    }
}
