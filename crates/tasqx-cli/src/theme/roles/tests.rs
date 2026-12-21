//! The ramp's bands, and a role read on another's ground.

use crate::theme::builtin::builtin;
use crate::theme::caps::ColorDepth;
use crate::theme::test_support::hex;
use crate::theme::user_file::{merge, parse_user_theme};

/// D119: the ramp is read in bands, one per anchor, and never blended.
///
/// Blending from a grey low stop to `warn` passes through a dark tan of
/// the same hue as `warn` and lower lightness, and that reads as MORE
/// orange than `warn` itself: rendered on a real store, the M rows looked
/// warmer than the H rows above them. So rule 6's ranking broke in the
/// colour channel. The bar already carries the magnitude, which leaves the
/// colour to say only which threshold a row has crossed.
#[test]
fn the_ramp_is_read_in_bands_not_blended() {
    let t = builtin("nord").unwrap();
    let a = t.ramp().to_vec();
    assert_eq!(a.len(), 3);
    for (at, want) in [
        (0.0, a[0]),
        (0.49, a[0]),
        (0.5, a[1]),
        (0.99, a[1]),
        (1.0, a[2]),
        (1.7, a[2]),
    ] {
        assert_eq!(t.ramp_style(at).fg, Some(want), "at {at}");
    }
}

/// The key strip of a theme that paints no ground is `accent` keys over
/// `muted` words, read after a user file is merged: a file that recolours
/// `accent` or `muted` recolours the strip, as it did before the strip
/// had roles of its own. A strip role the file names itself wins.
#[test]
fn a_legacy_themes_key_strip_follows_a_users_accent_and_muted() {
    let nord = builtin("nord").unwrap();
    let with = |roles: &str| {
        let src = format!("extends = \"nord\"\n[roles]\n{roles}");
        merge(&nord, &parse_user_theme(&src).unwrap())
    };
    let t = with("accent = { fg = \"#123456\" }\nmuted = { fg = \"#654321\" }\n");
    assert_eq!(t.role("surface.key"), t.role("accent"));
    assert_eq!(t.role("surface.key").fg, Some(hex("#123456")));
    assert_eq!(t.role("surface.keys").fg, Some(hex("#654321")));
    assert!(t.role_names().contains(&"surface.key".to_string()));

    let t = with("accent = { fg = \"#123456\" }\nsurface.key = { fg = \"#111111\" }\n");
    assert_eq!(t.role("surface.key").fg, Some(hex("#111111")));
    assert_eq!(t.role("surface.key").bold, nord.role("accent").bold);
    assert_eq!(t.role("accent").fg, Some(hex("#123456")));
}

/// The activity heatmap's steps (D318) clear the floor of a line, 3:1, on
/// every ground they can land on, and each is clearly stronger than the
/// one before it: by 1.4 times at truecolor, and by 1.2 where 256 colours
/// round them. Where a depth or a theme cannot keep them
/// apart, `heat` says so and the panel draws a glyph per step instead.
/// A ramp is only a ramp on the ground it is painted on: a file that
/// changes the canvas and nothing else can put a step in the canvas's own
/// colour, and the glyphs take over.
#[test]
fn a_step_the_canvas_swallows_turns_the_ramp_into_glyphs() {
    let on = |canvas: &str| {
        let file =
            format!("extends = \"slate\"\n[roles]\nsurface.canvas = {{ bg = \"{canvas}\" }}\n");
        merge(
            &builtin("slate").unwrap(),
            &parse_user_theme(&file).unwrap(),
        )
        .heat(ColorDepth::Truecolor)
    };
    assert!(on("#101b22").is_some(), "slate's own canvas");
    assert!(on("#077665").is_none(), "heat.1's own colour");
    assert!(on("#5cbfab").is_none(), "a step in the middle");
}

/// A chart takes the colour of the thing it draws until a file names its
/// own role, and a file that makes two heat steps one loses the ramp, not
/// the difference between the steps.
#[test]
fn a_theme_file_moves_the_charts_through_the_roles_they_follow() {
    let load = |src: &str| merge(&builtin("slate").unwrap(), &parse_user_theme(src).unwrap());
    let t = load("extends = \"slate\"\n[roles]\nproject = { fg = \"#ffffff\" }\n");
    assert_eq!(t.role("chart.open").fg, Some(hex("#ffffff")));
    let t = load(
        "extends = \"slate\"\n[roles]\nproject = { fg = \"#ffffff\" }\n\
         chart.open = { fg = \"#eeeeee\" }\nheat.1 = { fg = \"#89ecd6\" }\n",
    );
    assert_eq!(t.role("chart.open").fg, Some(hex("#eeeeee")));
    assert!(t.heat(ColorDepth::Truecolor).is_none());
}

/// A theme that paints no band reads its roles as they are, and a file
/// that puts a role's colour too close to the band gets the band's own
/// words instead of an unreadable signal.
#[test]
fn a_role_on_a_band_that_would_not_read_takes_the_bands_words() {
    let nord = builtin("nord").unwrap();
    assert_eq!(nord.role_on("tag", "surface.context"), nord.role("tag"));
    let src = "extends = \"slate\"\n[roles]\ntag = { fg = \"#1b363e\" }\n";
    let t = merge(&builtin("slate").unwrap(), &parse_user_theme(src).unwrap());
    let band = t.role("surface.context");
    let got = t.role_on("tag", "surface.context");
    assert_eq!((got.fg, got.bg), (band.fg, band.bg));
}
