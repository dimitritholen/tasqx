use super::strip;

#[test]
fn a_bracket_that_held_only_references_goes() {
    assert_eq!(strip("held (D236)."), "held.");
    assert_eq!(strip("held (D236, D240) here"), "held here");
    assert_eq!(strip("kept (DESIGN.md D198), so"), "kept, so");
    assert_eq!(strip("status (DESIGN D24)"), "status");
    assert_eq!(strip("never notifies (§9)"), "never notifies");
    assert_eq!(strip("nothing is written (#638)."), "nothing is written.");
    assert_eq!(strip("no event (#86)"), "no event");
    assert_eq!(strip("a bucket (#212, D48a) and"), "a bucket and");
    assert_eq!(strip("be reached (#228.2). Next"), "be reached. Next");
    assert_eq!(
        strip("(porter tokenizer, #128) so"),
        "(porter tokenizer) so"
    );
    assert_eq!(strip("The model          (§7) defers"), "The model defers");
}

#[test]
fn a_bracket_with_words_in_it_keeps_them() {
    assert_eq!(
        strip("one (a recurrence, D170); null"),
        "one (a recurrence); null"
    );
    assert_eq!(
        strip("off it (not the table — D59/D60)"),
        "off it (not the table)"
    );
    assert_eq!(strip("(D148: the first page)"), "(the first page)");
}

#[test]
fn a_possessive_reads_as_the_rule_it_names() {
    assert_eq!(
        strip("whatever D6's rule stopped"),
        "whatever the rule stopped"
    );
    assert_eq!(strip("by D6&#39;s rule"), "by the rule");
    assert_eq!(strip("the D203 key"), "the key");
}

#[test]
fn what_is_not_a_reference_stays() {
    for text in [
        "D",
        "D1234",
        "3D2",
        "SHA-D12",
        "Hold #12 for",
        "&#39;x&#39;",
        "notes #1 and #4.",
        "#8217x",
        "id=\"D12\"",
        "Dec 12",
    ] {
        assert_eq!(strip(text), text);
    }
}
