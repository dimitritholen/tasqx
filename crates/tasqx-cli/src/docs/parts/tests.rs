use super::*;

/// The heading slug keeps every dash, because shipped ids were made that way.
/// A parameter's id does not.
#[test]
fn a_heading_keeps_every_dash_and_a_row_runs_them_together() {
    assert_eq!(slug("Work it, finish it"), "work-it--finish-it");
    assert_eq!(slug("One-shot or daemon?"), "one-shot-or-daemon-");
    assert_eq!(row_slug("--no-daemon"), "no-daemon");
    assert_eq!(row_slug("-p, --priority"), "p-priority");
    assert_eq!(row_slug("!!!"), "");
}

#[test]
fn a_description_is_escaped_before_its_code_is_marked() {
    let out = describe("a `key` and <b>not bold</b> & co");
    assert_eq!(
        out,
        "a <code>key</code> and &lt;b&gt;not bold&lt;/b&gt; &amp; co"
    );
    assert_eq!(
        describe("`<i>` left open: `x"),
        "<code>&lt;i&gt;</code> left open: <code>x</code>"
    );
}

#[test]
fn a_paragraph_opens_with_its_first_sentence() {
    assert_eq!(split_sentence("One. Two. Three."), ("One.", "Two. Three."));
    assert_eq!(split_sentence("No full stop"), ("No full stop", ""));
    assert_eq!(
        split_sentence("A task, incl. its project. More."),
        ("A task, incl. its project.", "More.")
    );
    assert_eq!(
        opening("One. Two."),
        "<p class=\"lead\">One.</p><p>Two.</p>"
    );
    assert_eq!(opening("One."), "<p class=\"lead\">One.</p>");
}
