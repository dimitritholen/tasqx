//! What every built-in defines: its roles, its ramp and its emphasis.

use super::*;

use crate::theme::load::resolve_name;
use crate::theme::roles::{CHART_ROLES, HEAT_ROLES, SURFACE_ROLES};
use crate::theme::style::Style;
use crate::theme::template::{Em, Hue, TEMPLATE};
use crate::theme::test_support::GRAPHIC_ROLES;

mod contrast;

#[test]
fn all_builtins_load() {
    for name in BUILTINS {
        let t = builtin(name).unwrap_or_else(|| panic!("missing {name}"));
        assert_eq!(t.name, name);
        // Every built-in defines the core roles.
        for role in [
            "header",
            "overdue",
            "priority.H",
            "project",
            "tag",
            "card.frame",
            "card.label",
            "card.strong",
        ] {
            assert!(
                t.role_names().iter().any(|r| r == role),
                "{name} missing {role}"
            );
        }
    }
}

/// The four colored built-ins repeat a structurally identical role table
/// where only the hexes differ, and `all_builtins_load` checks a hand-fixed
/// eight-role list — so role #16 present in three themes and missing from
/// the fourth passed the suite. Derived from the themes themselves: every
/// colored built-in must define exactly the role-name set nord does, so a
/// role added to one joins all four or this goes red naming the gap.
/// `mono` is exempt by design — it is the deliberately-reduced theme.
#[test]
fn the_colored_builtins_define_one_role_set() {
    let reference: Vec<String> = builtin("nord").unwrap().role_names();
    for name in BUILTINS.iter().filter(|n| **n != "mono") {
        let roles = builtin(name).unwrap().role_names();
        assert_eq!(
            roles, reference,
            "{name} defines a different role set than nord — a role added \
             to one colored theme must be added to all of them"
        );
    }
}

/// D119: every coloured built-in's ramp runs quiet, then `warn`, then
/// `danger`, and the quiet end is the achromatic `table.label` grey.
///
/// It used to start at the theme's green, the hue `timer.active` uses, so a
/// cold row's urgency read as reassuring rather than quiet (#329). The
/// middle and top are the palette's own `warn` and `danger` so the ramp
/// cannot disagree with the roles that already mean those things.
#[test]
fn every_coloured_builtin_ramp_runs_quiet_then_warn_then_danger() {
    for name in BUILTINS.iter().filter(|n| **n != "mono") {
        let t = builtin(name).unwrap();
        let quiet = t.role("table.label").fg.expect("table.label has a colour");
        assert_eq!(
            t.ramp(),
            &[
                quiet,
                t.palette_color("warn").unwrap(),
                t.palette_color("danger").unwrap(),
            ],
            "{name}'s ramp is not quiet → warn → danger"
        );
        // A theme on the reader's own ground keeps D119's achromatic
        // grey. A painted one uses its quiet text, which is tuned to its
        // canvas and measured by the contrast test (D301).
        let painted = t.role("surface.canvas").bg.is_some();
        assert!(
            painted || (quiet.r == quiet.g && quiet.g == quiet.b),
            "{name}'s quiet end has a hue: {quiet:?}"
        );
    }
}

/// The top band is bold in EVERY built-in, not only in `mono`.
///
/// `NO_COLOR` keeps emphasis and drops hue (DESIGN.md §8), so a top band
/// that was `danger` and nothing else gave the one overdue row on a real
/// store no mark at all under it. The `overdue` role is `danger` plus
/// bold for the same reason.
#[test]
fn the_top_band_is_bold_in_every_builtin_so_it_survives_no_color() {
    for name in BUILTINS {
        let t = builtin(name).unwrap();
        assert!(t.ramp_style(1.0).bold, "{name}: top band not bold");
        assert!(!t.ramp_style(0.99).bold, "{name}: bold below the top band");
    }
}

/// Every built-in is a palette row of the one role template: each defines
/// exactly the template's roles plus the surface roles, with the emphasis
/// column its row selects (coloured or colourless), and only a colourless row drops hue.
#[test]
fn every_builtin_is_a_palette_row_of_the_one_template() {
    let names: Vec<&str> = PALETTES.iter().map(|(n, _)| *n).collect();
    assert_eq!(names, BUILTINS);
    let mut template: Vec<&str> = TEMPLATE.iter().map(|r| r.0).collect();
    template.extend(SURFACE_ROLES);
    template.extend(CHART_ROLES.map(|(role, _)| role));
    template.extend(HEAT_ROLES);
    template.sort_unstable();
    for (name, p) in &PALETTES {
        let t = builtin(name).unwrap();
        assert_eq!(t.role_names(), template, "{name}");
        for &(role, hue, coloured, colourless) in &TEMPLATE {
            let s = t.role(role);
            let em = if p.hues.is_some() {
                coloured
            } else {
                colourless
            };
            let want = (
                matches!(em, Em::Bold | Em::BoldUnderline),
                matches!(em, Em::Dim),
                matches!(em, Em::BoldUnderline),
            );
            assert_eq!((s.bold, s.dim, s.underline), want, "{name} {role}");
            let hued = p.hues.is_some() && !matches!(hue, Hue::Plain);
            assert_eq!(s.fg.is_some(), hued, "{name} {role} fg");
        }
    }
}

/// `mono` has no ramp, so the top band reads as bold and nothing below it
/// does: the one emphasis mono has is spent where a coloured theme spends
/// `danger`, not on a row that is merely high priority.
#[test]
fn mono_has_no_ramp_color_and_bolds_only_the_top_band() {
    let t = builtin("mono").unwrap();
    assert_eq!(t.ramp_style(0.5).fg, None);
    assert!(!t.ramp_style(0.9).bold, "below the top band is not bold");
    assert!(t.ramp_style(1.0).bold, "the top band must still read");
}

/// The owner's ruling of 2026-12-20: slate/mint is the default, and the
/// old default stays selectable by name.
#[test]
fn slate_is_the_default_and_nord_stays_selectable() {
    assert_eq!(DEFAULT_THEME, "slate");
    assert_eq!(resolve_name(None, None, None), "slate");
    assert_eq!(default_theme().name, "slate");
    for name in [
        "slate",
        "slate-light",
        "nord",
        "gruvbox",
        "dracula",
        "solarized",
        "mono",
    ] {
        assert!(BUILTINS.contains(&name), "{name} is not a built-in");
        assert_eq!(builtin(name).unwrap().name, name);
    }
}

/// Task #64's acceptance, hex for hex: the palette of the approved
/// terminal study (docs/maintainers/terminal-style.md, "Dark slate and
/// mint").
#[test]
fn slate_is_the_approved_slate_and_mint_palette() {
    let t = builtin("slate").unwrap();
    let pair = |role: &str| {
        let s = t.role(role);
        (s.fg.map(|c| c.hex()), s.bg.map(|c| c.hex()))
    };
    let both = |fg: &str, bg: &str| (Some(fg.to_string()), Some(bg.to_string()));
    assert_eq!(pair("surface.canvas"), both("#ebeff0", "#101b22"));
    assert_eq!(pair("surface.selected"), both("#0c2424", "#9ce7d4"));
    assert!(t.role("surface.selected").bold, "the selected band is bold");
    assert_eq!(pair("surface.context"), both("#c1e8e3", "#1a353d"));
    assert_eq!(pair("surface.keys"), both("#d8e2e7", "#1d2c37"));
    // A key is read on the strip's ground and carries none of its own,
    // so a file that moves the strip moves the keys with it.
    assert_eq!(pair("surface.key"), (Some("#80e3ce".to_string()), None));
    assert!(t.role("surface.key").bold, "keys in the strip are bold");
    let fg = |role: &str| t.role(role).fg.map(|c| c.hex());
    let some = |h: &str| Some(h.to_string());
    assert_eq!(fg("muted"), some("#a7bac5"));
    for role in ["accent", "header", "timer.active"] {
        assert_eq!(fg(role), some("#80e3ce"), "{role}");
    }
    for role in ["overdue", "danger", "priority.H"] {
        assert_eq!(fg(role), some("#ffb49a"), "{role}");
    }
    for role in ["warn", "priority.M"] {
        assert_eq!(fg(role), some("#f4cf82"), "{role}");
    }
    // Dimming is a colour the terminal picks, so it would undo the
    // measured contrast: a painted theme dims nothing.
    for role in t.role_names() {
        assert!(!t.role(&role).dim, "slate dims {role}");
    }
}

/// Faint is a colour the terminal picks, so it is never laid over one the
/// theme picked. Only `mono`, which picks none, dims, and only the lines
/// of a frame or a chart (task #153).
#[test]
fn nothing_with_a_colour_or_words_is_faint() {
    for name in BUILTINS {
        let t = builtin(name).unwrap();
        for role in t.role_names() {
            let line = name == "mono" && GRAPHIC_ROLES.contains(&role.as_str());
            assert_eq!(t.role(&role).dim, line, "{name} {role}");
        }
    }
}

/// The old built-ins draw exactly as before: no surface is painted, the
/// selected row keeps only its marker, and the key strip is `accent` keys
/// over `muted` words.
#[test]
fn the_legacy_builtins_paint_no_surface() {
    for name in ["nord", "gruvbox", "dracula", "solarized", "mono"] {
        let t = builtin(name).unwrap();
        for role in t.role_names() {
            assert_eq!(t.role(&role).bg, None, "{name} {role} paints a background");
        }
        assert_eq!(t.role("surface.canvas"), Style::default(), "{name}");
        assert_eq!(t.role("surface.selected"), Style::default(), "{name}");
        assert_eq!(t.role("surface.context"), Style::default(), "{name}");
        assert_eq!(t.role("surface.key"), t.role("accent"), "{name}");
        assert_eq!(t.role("surface.keys"), t.role("muted"), "{name}");
    }
}
