//! A partial override, and what the parser keeps.

use super::*;

use crate::theme::builtin::builtin;
use crate::theme::rgb::Rgb;
use crate::theme::test_support::hex;

#[test]
fn extends_partial_override_merges() {
    let src = r##"
name    = "mine"
extends = "nord"

[palette]
danger = "#ff0000"

[roles]
tag        = { fg = "#123456" }
priority.H = { fg = "danger", bold = true }
"##;
    let user = parse_user_theme(src).expect("parse");
    assert_eq!(user.extends.as_deref(), Some("nord"));
    let base = builtin("nord").unwrap();
    let merged = merge(&base, &user);

    // Overridden: tag fg is the user hex.
    assert_eq!(merged.role("tag").fg, Some(Rgb::new(0x12, 0x34, 0x56)));
    // Overridden palette anchor flows into priority.H's "danger" reference.
    assert_eq!(
        merged.role("priority.H").fg,
        Some(Rgb::new(0xff, 0x00, 0x00))
    );
    assert!(merged.role("priority.H").bold);
    // NOT overridden: header falls through to nord's accent (bold).
    assert_eq!(merged.role("header"), base.role("header"));
    assert!(merged.role("header").bold);
    // NOT overridden: ramp inherited from base.
    assert_eq!(merged.ramp().len(), base.ramp().len());
}

#[test]
fn color_only_override_keeps_base_emphasis() {
    // Recoloring an emphasized role via `fg` alone must preserve the base
    // role's bold (attribute-partial merge), not silently de-emphasize it.
    let src = r##"
extends = "nord"
[roles]
header = { fg = "#abcdef" }
"##;
    let user = parse_user_theme(src).expect("parse");
    let base = builtin("nord").unwrap();
    let merged = merge(&base, &user);
    assert_eq!(merged.role("header").fg, Some(Rgb::new(0xab, 0xcd, 0xef)));
    assert!(
        merged.role("header").bold,
        "base bold survives a color-only override"
    );
    // An explicit `bold = false` still clears it.
    let src2 = r##"
extends = "nord"
[roles]
header = { bold = false }
"##;
    let user2 = parse_user_theme(src2).expect("parse");
    let merged2 = merge(&base, &user2);
    assert!(
        !merged2.role("header").bold,
        "explicit bold=false clears emphasis"
    );
    // fg untouched by the emphasis-only override.
    assert_eq!(merged2.role("header").fg, base.role("header").fg);
}

#[test]
fn extends_ramp_override() {
    let src = r##"
extends = "nord"
[roles]
urgency.ramp = ["#000000", "#ffffff"]
"##;
    let user = parse_user_theme(src).unwrap();
    let merged = merge(&builtin("nord").unwrap(), &user);
    assert_eq!(merged.ramp(), &[Rgb::new(0, 0, 0), Rgb::new(255, 255, 255)]);
}

/// #737: theme files moved from the `toml` crate onto `toml_edit`. The
/// overlay read from a file using every shape a role or palette entry
/// takes must be the one the old parser produced, down to the order and
/// spelling of the dropped-value notes (`toml::Table` iterated sorted).
#[test]
fn a_theme_file_parses_to_the_same_overlay_on_one_parser() {
    let src = r##"
name = "mine"
extends = "nord"  # trailing comment

[palette]
zz = "#gggggg"
danger = "#ff0000"
aa = 5
mm = 'lit'
ff = 1.0

[roles]
tag = { fg = "danger", underline = true, }
priority.H = { fg = "#123456", bold = true }
urgency.ramp = ["#000000", 7, "#ffffff"]

[roles.status]
done = { dim = true }
note = "not a style"

[roles.header]
fg = "#abcdef"
bold = false
"##;
    let user = parse_user_theme(src).expect("parse");
    assert_eq!(user.name.as_deref(), Some("mine"));
    assert_eq!(user.extends.as_deref(), Some("nord"));
    assert_eq!(
        user.palette.into_iter().collect::<Vec<_>>(),
        vec![("danger".to_string(), Rgb::new(0xff, 0, 0))]
    );
    assert_eq!(
        user.dropped,
        vec![
            "palette.aa = 5 is not #rrggbb; ignored",
            "palette.ff = 1.0 is not #rrggbb; ignored",
            "palette.mm = \"lit\" is not #rrggbb; ignored",
            "palette.zz = \"#gggggg\" is not #rrggbb; ignored",
        ]
    );
    assert_eq!(
        format!("{:?}", user.roles),
        "{\"header\": StyleSpec { fg: Some(\"#abcdef\"), bg: None, bold: Some(false), \
         dim: None, underline: None }, \"priority.H\": StyleSpec { fg: Some(\"#123456\"), \
         bg: None, bold: Some(true), dim: None, underline: None }, \"status.done\": \
         StyleSpec { fg: None, bg: None, bold: None, dim: Some(true), underline: None }, \
         \"tag\": StyleSpec { fg: Some(\"danger\"), bg: None, bold: None, dim: None, \
         underline: Some(true) }}"
    );
    assert_eq!(
        user.ramp,
        Some(vec!["#000000".to_string(), "#ffffff".to_string()])
    );
    let err = parse_user_theme("[palette\n").unwrap_err();
    assert_eq!(
        err,
        "invalid theme TOML: TOML parse error at line 1, column 9\n  |\n1 | [palette\n  \
         |         ^\nunclosed table, expected `]`\n"
    );
}

/// A user file can set a role's background, by hex or by palette anchor,
/// and a bg-only override keeps the base role's foreground.
#[test]
fn a_user_role_can_set_a_background() {
    let src = r##"
extends = "slate"
[palette]
band = "#336699"
[roles]
surface.selected = { bg = "band" }
surface.keys = { fg = "#ffffff", bg = "#000000" }
"##;
    let user = parse_user_theme(src).unwrap();
    let base = builtin("slate").unwrap();
    let t = merge(&base, &user);
    assert_eq!(t.role("surface.selected").bg, Some(hex("#336699")));
    assert_eq!(
        t.role("surface.selected").fg,
        base.role("surface.selected").fg
    );
    assert!(t.role("surface.selected").bold);
    assert_eq!(t.role("surface.keys").bg, Some(hex("#000000")));
    assert_eq!(t.role("surface.keys").fg, Some(hex("#ffffff")));
}
