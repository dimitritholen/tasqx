use super::*;

/// The text a reader copies: the markup without its tags.
fn shown(html: &str) -> String {
    let text: String = html
        .split('<')
        .map(|piece| piece.split_once('>').map_or(piece, |(_, text)| text))
        .collect();
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}

#[test]
fn a_value_is_coloured_by_kind_and_escaped() {
    let v = serde_json::json!({"title": "a <b>", "n": 3, "ok": true, "nil": null, "none": []});
    let html = html(&v, 0);
    for want in [
        "<span class=\"j-k\">&quot;title&quot;</span>",
        "<span class=\"j-n\">3</span>",
        "<span class=\"j-b\">true</span>",
        "<span class=\"j-b\">null</span>",
        "&lt;b&gt;",
        ": []",
    ] {
        assert!(html.contains(want), "no {want} in {html}");
    }
    assert!(!html.contains("<b>"));
}

/// A note can carry a tab or an escape byte. Dropping one would show an answer
/// the API never sent, and a copied example would not parse.
#[test]
fn what_is_shown_parses_back_to_the_value() {
    let nasty = "tab\t cr\r bs\u{8} esc\u{1b} quote\" slash\\ nl\n <b>&";
    let value = serde_json::json!({ nasty: [nasty, { "k": nasty }], "plain": 1 });
    let back: Value = serde_json::from_str(&shown(&html(&value, 0))).expect("it is JSON");
    assert_eq!(back, value);
}
