use super::*;
use crate::docs::style::SCRIPT;

/// The heading slug does not collapse — the frozen `#h-…` anchors were
/// minted that way — and a parameter row's id does.
#[test]
fn slug_keeps_every_dash_and_a_row_id_collapses_them() {
    assert_eq!(slug("Work it, finish it"), "work-it--finish-it");
    assert_eq!(slug("One-shot or daemon?"), "one-shot-or-daemon-");
    assert_eq!(slug("Global flags"), "global-flags");
    assert_eq!(row_slug("--no-daemon"), "no-daemon");
    assert_eq!(row_slug("--theme <name>"), "theme-name");
    assert_eq!(
        row_slug("Install &amp; quickstart"),
        "install-amp-quickstart"
    );
    assert_eq!(row_slug("!!!"), "");
}

/// Exactly one tab and one panel start active, and it is the first.
#[test]
fn tabs_open_on_the_first_panel_only() {
    let html = tabs(&[("CLI", "<p>one</p>"), ("JSON API", "<p>two</p>")]);
    assert_eq!(html.matches("class=\"tab active\"").count(), 1);
    assert_eq!(html.matches("class=\"tabpanel active\"").count(), 1);
    assert!(
        html.find("class=\"tab active\"").unwrap() < html.find("JSON API").unwrap(),
        "the second tab opened instead of the first: {html}"
    );
    // Button and panel are paired by label, which is what the stored
    // preference is spelled in.
    assert_eq!(html.matches("data-tab=\"JSON API\"").count(), 2);
}

/// Labels reach an attribute as well as the visible strip.
#[test]
fn tabs_escape_their_labels() {
    let html = tabs(&[("a\"b", "<p>x</p>")]);
    assert!(
        !html.contains("a\"b"),
        "an unescaped quote broke out: {html}"
    );
    assert!(html.contains("data-tab=\"a&quot;b\""));
}

/// The two-column block keeps prose and code in their own columns, and
/// escapes the one string a caller supplies as text.
#[test]
fn ref_section_splits_prose_from_code() {
    let html = ref_section("demo-id", "A <title>", "<p>prose</p>", "<p>code</p>");
    assert!(html.contains("<section class=\"ref\" id=\"demo-id\">"));
    assert!(html.contains("<div class=\"ref-main\">"));
    assert!(html.contains("<div class=\"ref-code\"><p>code</p></div>"));
    assert!(
        html.contains("id=\"h-demo-id\""),
        "the heading is not linkable"
    );
    assert!(!html.contains("<title>"), "raw markup in the title: {html}");
    assert!(html.contains("A &lt;title&gt;"));
    // Prose precedes code in the source, so a JavaScript-less reader and a
    // one-column phone both get the sentence before the example.
    assert!(html.find("ref-main").unwrap() < html.find("ref-code").unwrap());
}

/// The placeholder panel is marked, because the script refuses to open a
/// remembered tab that turns out to be one.
#[test]
fn a_placeholder_panel_is_marked_as_one() {
    let html = tabs(&[("CLI", "<p>real</p>"), ("JSON API", &soon("Coming later."))]);
    assert!(html.contains("<div class=\"soon\"><p>Coming later.</p></div>"));
    let js = SCRIPT;
    assert!(
        js.contains("querySelector('.soon')"),
        "a remembered tab label is applied without checking for a placeholder"
    );
}
