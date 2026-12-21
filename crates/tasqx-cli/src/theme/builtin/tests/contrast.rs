//! Whether the built-ins can be read, and told apart, at every colour depth.

use crate::theme::builtin::{builtin, BUILTINS};
use crate::theme::caps::ColorDepth;
use crate::theme::rgb::{index_contrast, Rgb};
use crate::theme::roles::{HEAT_ROLES, SURFACE_ROLES};
use crate::theme::style::Style;
use crate::theme::test_support::{
    contrast, displayed, floor, ground, hex, shown, DARK_PROFILE, GRAPHIC_ROLES,
};

/// Every text token of every built-in that paints its own background
/// reads at 4.5:1 or better on the background it is drawn on, and every
/// line or frame at 3:1 (WCAG 2 AA). A built-in that paints no background
/// draws on the reader's own terminal colours, which no test can know;
/// `the_legacy_builtins_paint_no_surface` pins that those paint nothing.
#[test]
fn every_painted_builtin_reads_at_4_5_to_1() {
    let mut painted = 0;
    for name in BUILTINS {
        let t = builtin(name).unwrap();
        if t.role("surface.canvas").bg.is_none() {
            continue;
        }
        painted += 1;
        for role in SURFACE_ROLES {
            assert!(
                t.role(role).fg.is_some(),
                "{name} {role} has no text colour"
            );
        }
        let body = t.role("surface.canvas").fg.unwrap();
        for role in t.role_names() {
            // A role with no colour of its own is read in the canvas's.
            let fg = t.role(&role).fg.unwrap_or(body);
            let bg = ground(&t, &role).expect("a painted theme grounds every role");
            let floor = floor(&role);
            let got = contrast(fg, bg);
            assert!(
                got >= floor,
                "{name} {role}: {} on {} is {got:.2}:1, under {floor}:1",
                fg.hex(),
                bg.hex()
            );
        }
        let canvas = t.role("surface.canvas").bg.unwrap();
        for c in t.ramp() {
            let got = contrast(*c, canvas);
            assert!(got >= 4.5, "{name} ramp {}: {got:.2}:1", c.hex());
        }
    }
    assert_eq!(painted, 2, "slate and slate-light paint their background");
}

/// A painted theme keeps its contrast where the terminal has only 256 or
/// 16 colours: each pair is judged as the indices the terminal is sent,
/// read in the reference xterm colours, and a foreground whose nearest
/// index falls under the floor takes the nearest one that clears it.
/// Under the plain nearest-colour mapping slate-light's keys read at
/// 3.18:1 and its muted words at 4.00:1 on 16 colours.
#[test]
fn every_painted_builtin_reads_at_4_5_to_1_at_256_and_16_colours() {
    for name in ["slate", "slate-light"] {
        let t = builtin(name).unwrap();
        for depth in [ColorDepth::Ansi256, ColorDepth::Ansi16] {
            // The heatmap's steps are not nudged and have a test of their
            // own, `the_heatmaps_steps_are_told_apart_in_every_builtin`.
            let heat = |role: &String| HEAT_ROLES.contains(&role.as_str());
            for role in t.role_names().into_iter().filter(|r| !heat(r)) {
                let floor = floor(&role);
                let (fg, bg) = shown(&t, &role, depth);
                let got = contrast(fg, bg);
                assert!(
                    got >= floor,
                    "{name} {role} at {depth:?}: {} on {} is {got:.2}:1",
                    fg.hex(),
                    bg.hex()
                );
                // xterm draws a bold colour 0-7 as its bright twin
                // (boldColors), so a pair that keeps its bold there is
                // judged in both.
                let s = t.role(&role);
                if let Some(i) = s.fg_index(depth).filter(|&i| i < 8) {
                    if depth == ColorDepth::Ansi16 && s.bold_at(depth) {
                        let got = contrast(Rgb::reference(i + 8), bg);
                        assert!(
                            got >= floor,
                            "{name} {role} bold at 16: bright {} on {} is {got:.2}:1",
                            i + 8,
                            bg.hex()
                        );
                    }
                }
            }
            let (_, canvas) = shown(&t, "surface.canvas", depth);
            for x in [0.0, 0.5, 1.0] {
                let i = t.ramp_style(x).fg_index(depth).unwrap();
                let got = contrast(Rgb::reference(i), canvas);
                assert!(got >= 4.5, "{name} ramp {x} at {depth:?}: {got:.2}:1");
            }
        }
    }
}

/// A theme that paints no ground keeps the plain nearest-colour mapping:
/// it has no ground to judge a pair on, and nord's bytes stay nord's.
#[test]
fn a_legacy_theme_quantises_to_the_nearest_colour() {
    let t = builtin("nord").unwrap();
    for role in t.role_names() {
        let Some(fg) = t.role(&role).fg else { continue };
        assert_eq!(
            t.role(&role).fg_index(ColorDepth::Ansi16),
            Some(fg.to_ansi16())
        );
        assert_eq!(
            t.role(&role).fg_index(ColorDepth::Ansi256),
            Some(fg.to_xterm256())
        );
    }
}

/// Task #153: every word of every built-in reads at 4.5:1 as the
/// terminal shows it, faint included. nord's IDs, dates and key hints
/// were 1.3:1 on a dark profile, solarized's 1.5:1, because faint was
/// laid over a grey the theme had already picked. A theme that paints no
/// ground is judged on a dark profile, and its secondary words on its own
/// upstream background too, where a reader who picked it is likely to be.
#[test]
fn every_builtins_words_read_as_the_terminal_shows_them() {
    for name in BUILTINS {
        let t = builtin(name).unwrap();
        let canvas = t.role("surface.canvas");
        let painted = canvas.bg.is_some();
        // Campbell's text colour, where the theme names none.
        let plain = canvas.fg.unwrap_or(hex("#cccccc"));
        for depth in [ColorDepth::Truecolor, ColorDepth::Ansi256] {
            let reads = |what: &str, s: &Style, on: Rgb| {
                let c = displayed(s, depth, plain);
                let got = contrast(c, on);
                assert!(
                    got >= 4.5,
                    "{name} {what} at {depth:?}: {} on {} is {got:.2}:1",
                    c.hex(),
                    on.hex()
                );
            };
            let on = |role: &str| match ground(&t, role).filter(|_| painted) {
                Some(g) if depth == ColorDepth::Truecolor => g,
                Some(g) => Rgb::reference(g.to_xterm256()),
                None => hex(DARK_PROFILE),
            };
            for role in t.role_names() {
                if floor(&role) == 4.5 {
                    reads(&role, &t.role(&role), on(&role));
                }
            }
            for x in [0.0, 0.5, 1.0] {
                reads("ramp", &t.ramp_style(x), on("surface.canvas"));
            }
            if !painted {
                let own = t.palette_color("bg").unwrap();
                reads("muted on its own ground", &t.role("muted"), own);
            }
        }
    }
}

#[test]
fn the_heatmaps_steps_are_told_apart_in_every_builtin() {
    for name in BUILTINS {
        let t = builtin(name).unwrap();
        for depth in [ColorDepth::Ansi16, ColorDepth::None] {
            assert!(t.heat(depth).is_none(), "{name} at {depth:?}");
        }
        if name == "mono" {
            assert!(t.heat(ColorDepth::Truecolor).is_none());
            continue;
        }
        let own = t.palette_color("bg").unwrap();
        let mut grounds = vec![t.role("surface.canvas").bg.unwrap_or(own)];
        if t.role("surface.canvas").bg.is_none() {
            grounds.push(hex(DARK_PROFILE));
        }
        for (depth, apart) in [(ColorDepth::Truecolor, 1.4), (ColorDepth::Ansi256, 1.2)] {
            let steps = match t.heat(depth) {
                Some(steps) => steps,
                // Rounded onto a neighbour: the glyphs take over.
                None if depth == ColorDepth::Ansi256 => continue,
                None => panic!("{name} has no ramp at {depth:?}"),
            };
            for on in &grounds {
                let mut last = 0.0;
                for (i, s) in steps.iter().enumerate() {
                    let c = displayed(s, depth, hex("#cccccc"));
                    let got = contrast(c, *on);
                    assert!(
                        got >= 3.0 && got >= last * apart,
                        "{name} heat.{} at {depth:?}: {} on {} is {got:.2}:1 after {last:.2}:1",
                        i + 1,
                        c.hex(),
                        on.hex()
                    );
                    last = got;
                }
            }
        }
    }
}

/// Task #34: the light theme reads on a plain white terminal too, not only
/// on its own off-white canvas, so a printed table, which paints no
/// canvas, still gets 4.5:1.
#[test]
fn slate_light_reads_on_white() {
    let t = builtin("slate-light").unwrap();
    let white = hex("#ffffff");
    for role in t.role_names() {
        let s = t.role(&role);
        let Some(fg) = s.fg else { continue };
        if s.bg.is_some() || GRAPHIC_ROLES.contains(&role.as_str()) {
            continue;
        }
        let got = contrast(fg, white);
        assert!(
            got >= floor(&role),
            "slate-light {role}: {} on white is {got:.2}:1",
            fg.hex()
        );
    }
    for c in t.ramp() {
        assert!(contrast(*c, white) >= 4.5, "ramp {}", c.hex());
    }
}

/// Task #153: on slate the dashboard's signals were one grey. Projects,
/// tags, priority and the quiet urgency band all read `#a7bac5`, so only
/// the selection band and the odd warning had any colour at all. Each
/// signal a row carries has a hue of its own now, apart from the body
/// text, from the muted grey and from each other, at truecolor and at
/// 256 colours.
#[test]
fn a_painted_themes_signals_each_have_a_hue_of_their_own() {
    for name in ["slate", "slate-light"] {
        let t = builtin(name).unwrap();
        let signals = [
            "project",
            "tag",
            "accent",
            "priority.H",
            "priority.M",
            "muted",
        ];
        let body = t.role("surface.canvas").fg.unwrap();
        for depth in [ColorDepth::Truecolor, ColorDepth::Ansi256] {
            let at = |role: &str| {
                let s = t.role(role);
                match depth {
                    ColorDepth::Truecolor => s.fg.map(|c| (c.r, c.g, c.b)),
                    _ => s.fg_index(depth).map(|i| (i, 0, 0)),
                }
                .unwrap_or_else(|| panic!("{name} {role} has no colour"))
            };
            for (i, a) in signals.iter().enumerate() {
                for b in &signals[i + 1..] {
                    assert_ne!(at(a), at(b), "{name} {a} and {b} at {depth:?}");
                }
            }
            if depth == ColorDepth::Truecolor {
                for role in signals {
                    assert_ne!(t.role(role).fg, Some(body), "{name} {role}");
                }
            }
        }
    }
}

/// The selected task's context line keeps its signals' colours on its
/// band (task #153) where it used to take the band's one grey: each
/// role, read on `surface.context`, clears 4.5:1 at every depth, judged
/// as the colours or indices the terminal is sent.
#[test]
fn a_role_read_on_the_context_band_keeps_4_5_to_1() {
    for name in ["slate", "slate-light"] {
        let t = builtin(name).unwrap();
        let band = t.role("surface.context").bg.unwrap();
        let mut roles: Vec<Style> = ["priority.H", "priority.M", "priority.L", "tag", "project"]
            .iter()
            .map(|r| t.role_on(r, "surface.context"))
            .collect();
        roles.extend([0.0, 0.5, 1.0].map(|x| t.ramp_on(x, "surface.context")));
        for s in roles {
            let fg = s.fg.unwrap();
            assert_eq!(s.bg, Some(band), "{name}: read on the band");
            let got = contrast(fg, band);
            assert!(got >= 4.5, "{name} {} on the band: {got:.2}:1", fg.hex());
            for depth in [ColorDepth::Ansi256, ColorDepth::Ansi16] {
                let i = s.fg_index(depth).unwrap();
                let g = s.ground_index(depth).unwrap();
                let got = index_contrast(i, g);
                assert!(got >= 4.5, "{name} {} at {depth:?}: {got:.2}:1", fg.hex());
            }
        }
    }
}

/// Task #64: overdue, blocked and running stay three colours, none of
/// them the canvas's, at 256 colours. At 16 the shared quantiser folds
/// slate's coral and amber into one white, so there the words and the
/// rail glyphs carry the state (D117) and `overdue` keeps its bold, as
/// under `NO_COLOR`; none of the three may land on the canvas colour.
#[test]
fn a_painted_themes_states_stay_apart_at_256_and_16_colours() {
    for name in ["slate", "slate-light"] {
        let t = builtin(name).unwrap();
        let fg = |role: &str| t.role(role).fg.unwrap();
        let canvas = t.role("surface.canvas").bg.unwrap();
        for depth in [ColorDepth::Ansi256, ColorDepth::Ansi16] {
            let at = |c: Rgb| c.at_depth(depth).unwrap();
            let states = [fg("overdue"), fg("warn"), fg("timer.active")];
            for (i, a) in states.iter().enumerate() {
                assert_ne!(
                    at(*a),
                    at(canvas),
                    "{name} state {i} on the canvas at {depth:?}"
                );
                if depth == ColorDepth::Ansi16 {
                    continue;
                }
                for b in &states[i + 1..] {
                    assert_ne!(at(*a), at(*b), "{name} {a:?} and {b:?} at {depth:?}");
                }
            }
        }
        assert!(
            t.role("overdue").bold && !t.role("warn").bold,
            "{name}: overdue and blocked differ by weight where colour folds"
        );
    }
}
