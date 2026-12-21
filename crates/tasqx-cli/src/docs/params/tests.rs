use super::*;
use crate::docs::verbs::GLOBAL_FLAGS;

/// One flag cell, two halves — over every shape [`GLOBAL_FLAGS`] really
/// holds, so a new one that parses badly is a red test and not a badge
/// reading `--socket <addr>` next to an empty name.
#[test]
fn split_flag_separates_the_name_from_the_value_shape() {
    assert_eq!(
        split_flag("<code>--json</code>"),
        ("--json".into(), "flag".into())
    );
    assert_eq!(
        split_flag("<code>--theme &lt;name&gt;</code>"),
        ("--theme".into(), "<name>".into())
    );
    assert_eq!(
        split_flag("<code>--socket &lt;addr&gt;</code>"),
        ("--socket".into(), "<addr>".into())
    );
    assert_eq!(
        split_flag("<code>--help</code>, <code>--version</code>"),
        ("--help, --version".into(), "flag".into())
    );
    // Every real row yields a name that starts like a flag: the guarantee
    // the id scheme and the badge both rest on.
    for (flag, _) in GLOBAL_FLAGS {
        let (name, ty) = split_flag(flag);
        assert!(name.starts_with("--"), "`{flag}` parsed to name `{name}`");
        assert!(!ty.is_empty(), "`{flag}` parsed to an empty type badge");
    }
}

/// A parameter row is addressable, typed, and says whether it is needed.
#[test]
fn param_table_renders_an_addressable_typed_row() {
    let html = param_table(
        "demo",
        &[
            Param {
                name: "filter",
                ty: "string",
                required: true,
                default: None,
                html_desc: "A <code>filter</code> expression.".into(),
            },
            Param {
                name: "limit",
                ty: "integer",
                required: false,
                default: Some("50"),
                html_desc: "How many rows.".into(),
            },
        ],
    );
    assert!(html.contains("id=\"demo-filter\""), "{html}");
    assert!(html.contains("data-param=\"filter\""), "{html}");
    assert!(html.contains("<span class=\"pill req\">required</span>"));
    assert!(html.contains("<span class=\"pill opt\">optional</span>"));
    assert!(html.contains("<span class=\"badge\">string</span>"));
    assert!(html.contains("default <code>50</code>"), "{html}");
    // The required row has no default, and says nothing about one.
    assert_eq!(html.matches("class=\"pdef\"").count(), 1);
    // Descriptions are trusted markup, like every other cell in this file.
    assert!(html.contains("A <code>filter</code> expression."));
}

/// A name is the one thing in a parameter row that a future generated
/// reference could take from a schema rather than a literal here.
#[test]
fn param_table_escapes_the_name_and_the_type() {
    let html = param_table(
        "demo",
        &[Param {
            name: "<script>x</script>",
            ty: "<img>",
            required: false,
            default: Some("\"quoted\""),
            html_desc: "safe".into(),
        }],
    );
    assert!(!html.contains("<script>"), "raw markup survived: {html}");
    assert!(!html.contains("<img>"), "raw markup survived: {html}");
    assert!(html.contains("&lt;script&gt;"));
    assert!(html.contains("&quot;quoted&quot;"));
}

/// A parameter/field list is a real definition list, not anonymous divs:
/// every `dt` (name and type) is paired with a following `dd`
/// (description), so assistive tech announces "term, definition" instead
/// of two unlabelled groups (PR #61 review).
#[test]
fn every_param_row_pairs_a_dt_with_a_following_dd() {
    let params = param_table(
        "demo",
        &[Param {
            name: "filter",
            ty: "string",
            required: true,
            default: None,
            html_desc: "A filter expression.".into(),
        }],
    );
    let fields = field_list(&[("head one".to_string(), "desc one".to_string())]);
    for html in [params, fields] {
        assert!(html.starts_with("<dl class=\"params\">"), "{html}");
        let dts = html.matches("<dt class=\"param-h\">").count();
        let dds = html.matches("<dd class=\"param-d\">").count();
        assert_eq!(dts, dds, "{html}");
        assert!(dts > 0, "no rows rendered: {html}");
        for after in html.split("<dt class=\"param-h\">").skip(1) {
            let (_, rest) = after.split_once("</dt>").expect("a closed dt");
            assert!(
                rest.trim_start().starts_with("<dd class=\"param-d\">"),
                "a dt with no following dd: {html}"
            );
        }
    }
}
