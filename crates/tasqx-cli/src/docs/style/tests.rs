use std::collections::BTreeSet;

use super::*;

/// `pushState` throws on a `file://` page, and reading `localStorage` can: the
/// first broke every link once, silently.
#[test]
fn the_script_uses_nothing_a_local_file_refuses() {
    let js = script();
    for refused in [
        "pushState",
        "replaceState",
        "localStorage",
        "sessionStorage",
        "cookie",
    ] {
        assert!(!js.contains(refused), "the script uses {refused}");
    }
}

/// Every colour is in both palettes, and nothing else sets one.
#[test]
fn both_themes_have_every_colour() {
    let names = |vars: &'static str| -> BTreeSet<&str> {
        vars.split_once("*/")
            .map_or(vars, |(_, vars)| vars)
            .split(';')
            .filter_map(|v| v.trim().split(':').next())
            .filter(|n| !n.is_empty())
            .collect()
    };
    assert_eq!(names(LIGHT_VARS), names(DARK_VARS));
    // A screen sets its own width, `--w`, on the element.
    let rules = RULES.concat().replace("var(--w)", "");
    for used in rules.split("var(--").skip(1) {
        let name = format!("--{}", used.split([')', ',']).next().unwrap_or_default());
        let known =
            names(LIGHT_VARS).contains(name.as_str()) || rules.contains(&format!("{name}:"));
        assert!(known, "no theme sets {name}");
    }
}

#[test]
fn a_reader_who_asked_for_less_motion_gets_none() {
    let moves = RULES.concat().contains("transition:") || RULES.concat().contains("animation:");
    assert!(!moves || css().contains("prefers-reduced-motion"));
}

#[test]
fn a_screen_on_its_own_page_has_no_scroll_box() {
    let page = screen_page("list").expect("`list` is captured");
    assert!(page.contains("overflow: visible"));
    assert!(page.contains("<pre class=\"out\">"));
    assert!(screen_page("no-such-screen").is_none());
}
