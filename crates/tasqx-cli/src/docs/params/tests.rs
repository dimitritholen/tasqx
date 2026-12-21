use super::*;
use crate::docs::verbs::GLOBAL_FLAGS;

fn row<'a>(name: &'a str, ty: &'a str) -> Param<'a> {
    Param {
        name: name.into(),
        ty: ty.into(),
        html_desc: "What it <em>does</em>.".into(),
        ..Param::default()
    }
}

#[test]
fn a_flag_is_split_into_its_name_and_its_value() {
    let split = |cell| split_flag(cell);
    let want = |a: &str, b: &str| (a.to_string(), b.to_string());
    assert_eq!(split("<code>--json</code>"), want("--json", ""));
    assert_eq!(
        split("<code>--theme &lt;name&gt;</code>"),
        want("--theme", "<name>")
    );
    for (flag, _) in GLOBAL_FLAGS {
        assert!(split(flag).0.starts_with("--"), "`{flag}`");
    }
}

/// A link can name one option, the search finds it by its name, and it says
/// whether it is needed.
#[test]
fn an_option_is_a_row_with_an_address() {
    let needed = Param {
        required: true,
        ..row("filter", "string")
    };
    let limit = Param {
        default: Some("50".into()),
        ..row("--limit", "<n>")
    };
    let html = param_table("demo", "Option", &[needed, limit]);
    for want in [
        "<tr id=\"demo-filter\" data-param=\"filter\">",
        "<code>filter</code> <i>string</i> <em>required</em>",
        "<tr id=\"demo-limit\" data-param=\"--limit\">",
        "<i>&lt;n&gt;</i></td>",
        "What it <em>does</em>. Default <code>50</code>.",
    ] {
        assert!(html.contains(want), "no {want} in {html}");
    }
    assert!(!html.contains("In the title"));
}

#[test]
fn a_spelling_for_the_title_gets_a_column() {
    let due = Param {
        inline: &["due:"],
        ..row("--due", "<due>")
    };
    let html = param_table("demo", "Option", &[due, row("--triage", "")]);
    assert!(html.contains("<th>In the title</th>"));
    assert!(html.contains("<td><code>due:</code></td>"));
    assert!(
        html.contains("<code>--triage</code></td><td></td>"),
        "{html}"
    );
}

#[test]
fn a_name_is_escaped() {
    let html = param_table("demo", "Option", &[row("<script>", "<img>")]);
    assert!(!html.contains("<script>") && !html.contains("<img>"));
    assert!(html.contains("id=\"demo-script\""));
}

/// A client has to know which keys it must check for. A key that is always
/// there and never null says nothing.
#[test]
fn a_field_says_when_it_can_be_absent() {
    assert_eq!(presence(false, false), "");
    assert!(presence(true, false).contains("null"));
    assert!(presence(false, true).contains("missing"));
    assert!(presence(true, true).contains("missing"));
}
