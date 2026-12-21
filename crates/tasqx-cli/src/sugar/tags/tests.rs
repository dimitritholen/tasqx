use crate::sugar::parse_add;
use crate::sugar::parsed::{AddFlags, ParseContext};
use crate::sugar::tags::tag_arguments;

// ---- tag_arguments (the `tag`/`untag` verbs) ----------------------------

fn words(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

/// The property the whole helper exists for: `tasqx tag 42 +api` and
/// `tasqx modify 42 +api` must name the SAME tag. Sending `+api` verbatim
/// would create a tag literally called `+api` — invisible next to the `api`
/// the sugar path writes, and unreachable by the `+api` filter token.
#[test]
fn a_tag_means_the_same_thing_with_and_without_the_plus() {
    assert_eq!(tag_arguments(&words(&["api"])).unwrap(), ["api"]);
    assert_eq!(tag_arguments(&words(&["+api"])).unwrap(), ["api"]);
    // And the sugar path, which is the surface this must agree with.
    let sugared = parse_add(
        &words(&["x", "+api"]),
        AddFlags::default(),
        ParseContext::Add,
    )
    .unwrap();
    assert_eq!(sugared.tags, tag_arguments(&words(&["+api"])).unwrap());
}

/// Duplicates collapse and the typed order survives, exactly as in
/// [`parse_add`] — two spellings of one tag in one command is a typo-shaped
/// mistake, not a request for two links.
#[test]
fn duplicate_tags_collapse_and_keep_their_order() {
    assert_eq!(
        tag_arguments(&words(&["release", "+api", "api", "release"])).unwrap(),
        ["release", "api"]
    );
}

/// D172: the names are the core's stored spelling, so `Perf` and `perf`
/// are one tag and the echo can mark the tag that was stored.
#[test]
fn tag_arguments_are_the_stored_lowercase_spelling() {
    assert_eq!(
        tag_arguments(&words(&["+Perf", "perf", "ÜNÏ"])).unwrap(),
        ["perf", "ünï"]
    );
}

/// A bare `+` reaches the TITLE on `add` (C6). There is no title on
/// `tag`/`untag`, so the only alternatives are a refusal and a silent
/// deletion — and a silently deleted argument on a write is the failure
/// this repository keeps paying for. The message has to name the fix.
#[test]
fn a_bare_plus_is_refused_rather_than_dropped() {
    let err = tag_arguments(&words(&["+"])).expect_err("a bare `+` names no tag");
    assert!(err.message.contains('+'), "{}", err.message);
    assert!(
        err.message.contains("api"),
        "the refusal must show a working spelling: {}",
        err.message
    );
}

/// The empty word, refused here rather than at the core. The core's own
/// message ("`tags` contains an empty string") is true and says nothing
/// about WHICH argument the shell handed over empty.
#[test]
fn an_empty_tag_word_is_refused_at_the_cli() {
    let err = tag_arguments(&words(&["api", ""])).expect_err("an empty tag names nothing");
    assert!(err.message.contains("empty"), "{}", err.message);
}
