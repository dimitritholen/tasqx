//! Quoting: what a shell leaves of it, what the parser reads and what `quote` writes.

use super::super::words::tokenize;
use super::*;

/// `from_argv` joins and nothing else. Documents the revert, so a future
/// reader sees the absence is a decision rather than an omission.
///
/// The guard that matters is the e2e one in `cli/tests/regressions/filters.rs`:
/// this test builds the argv split itself and so would agree with a wrong
/// split.
#[test]
fn from_argv_joins_and_does_not_guess() {
    let go = |args: &[&str]| from_argv(&args.iter().map(|s| s.to_string()).collect::<Vec<_>>());
    // Several elements stay several tokens, as they always did.
    assert_eq!(go(&["+api", "status:done"]), "+api status:done");
    // Literal quotes pass through to the tokenizer, which understands them.
    assert_eq!(go(&[r#"+"needs paint""#]), r#"+"needs paint""#);
    // An expression in one element stays an expression. The re-quoting
    // heuristic read this as one tag named `api or +web` and answered
    // "No tasks." — the silent wrong answer that got it reverted.
    assert_eq!(go(&["+api or +web"]), "+api or +web");
    assert_eq!(go(&["(+api or +web)"]), "(+api or +web)");
    // And the shell-stripped value is NOT put back together. It is two
    // tokens: the value's first word and a title term (D210).
    assert_eq!(go(&["project:Home Renovation"]), "project:Home Renovation");
}

/// The literal-quote spelling selects a spaced value on both a `key:` value
/// and a tag. The shell-stripped spelling is no longer refused (D210: a
/// bare word is a title term), so it reads as the value's first word AND a
/// title term, and must NOT select the spaced row on the strength of the
/// stripped words alone.
#[test]
fn a_spaced_value_needs_literal_quotes_and_the_stripped_form_is_a_title_term() {
    let tags = ["needs paint".to_string()];
    let ctx = MatchCtx {
        title: "",
        status: Status::Pending,
        priority: None,
        project: Some("Home Renovation"),
        tags: &tags,
        due: None,
        completed: None,
        blocked: false,
    };
    for literal in [r#"+"needs paint""#, r#"project:"Home Renovation""#] {
        assert!(parsed(literal).matches(&ctx), "{literal:?} must select");
    }
    for stripped in ["+needs paint", "project:Home Renovation"] {
        assert!(
            !parsed(stripped).matches(&ctx),
            "{stripped:?} is a one-word value plus a title term, not the spaced value"
        );
    }
}

/// A project or tag whose name contains a space was simply not expressible.
/// `project:Home Renovation` tokenized to `project:Home` + a stray
/// `Renovation`, and no quoting form worked because there was no quoting at
/// all — so every filter naming such a project was silently wrong before
/// D27 (the stray was the always-true term) and a hard error after it.
///
/// The values here are deliberately hostile: a space needs the quoting, a
/// `(` proves quoting also suppresses grouping, and a `"` proves the escape
/// exists. Asserted through `matches` rather than on the token list, so this
/// guards what a user gets back and not how the tokenizer spells it.
#[test]
fn a_quoted_value_carries_spaces_parens_and_quotes_through_to_matching() {
    for name in [
        "Home Renovation",
        "a (b)",
        "say \"hi\"",
        "back\\slash",
        "  padded  ",
    ] {
        let f = parsed(&format!("project:{}", quote(name)));
        let ctx = MatchCtx {
            title: "",
            status: Status::Pending,
            priority: None,
            project: Some(name),
            tags: &[],
            due: None,
            completed: None,
            blocked: false,
        };
        assert!(
            f.matches(&ctx),
            "project:{name:?} must match its own project"
        );
        // Load-bearing: without it, a filter that lost everything after the
        // first space would still "pass" against a project named `Home`.
        let other = MatchCtx {
            title: "",
            project: Some("Home"),
            ..ctx
        };
        assert!(
            !f.matches(&other),
            "project:{name:?} must not match a mere prefix"
        );
    }
}

/// The same round trip for a tag, which reaches `predicate` down the `+`/`-`
/// arm instead of the `project:` one — a quoting fix applied only where the
/// bug was reported would pass the test above and leave this broken.
#[test]
fn a_quoted_tag_value_round_trips_through_include_and_exclude() {
    let name = "needs paint";
    let tags: Vec<String> = vec![name.to_string()];
    let none: Vec<String> = vec![];
    assert!(parsed(&format!("+{}", quote(name))).matches(&ctx_tagged(&tags)));
    assert!(!parsed(&format!("+{}", quote(name))).matches(&ctx_tagged(&none)));
    assert!(!parsed(&format!("-{}", quote(name))).matches(&ctx_tagged(&tags)));
    assert!(parsed(&format!("-{}", quote(name))).matches(&ctx_tagged(&none)));
}

/// Quoting suppresses the *word-splitting* metacharacters — whitespace and
/// parentheses — exactly as a shell does, which is the rule that makes it
/// teachable. A project named `a (b)` otherwise breaks grouping, which is
/// the space bug wearing a different hat: the `(` opens a group nobody
/// opened and the parse either fails or silently reassociates.
#[test]
fn quoting_suppresses_grouping_and_keyword_meaning() {
    let ctx = MatchCtx {
        title: "",
        status: Status::Done,
        priority: None,
        project: Some("a (b) or c"),
        tags: &[],
        due: None,
        completed: None,
        blocked: false,
    };
    // The whole value is one predicate: if `(`, `)` or `or` kept their
    // meaning this is a different — and matching — filter tree.
    let f = parsed(&format!("project:{} and status:done", quote("a (b) or c")));
    assert!(f.matches(&ctx));
    // And the unquoted spelling must NOT select the row: it is project `a`
    // and title terms (D210), not the spaced name.
    assert!(!parsed("project:a (b) or c and status:done").matches(&ctx));
}

/// An unterminated quote is an error, not a quote silently closed at end of
/// input. Same reasoning as the unclosed `(` above it: guessing what the
/// user meant evaluates a filter they did not write.
#[test]
fn an_unterminated_quote_is_refused() {
    for bad in ["project:\"Home", "project:\"", "+\"a b", "project:\"a\\"] {
        let err = Filter::parse(bad, anchor()).unwrap_err().to_string();
        assert!(
            err.contains("unterminated"),
            "{bad:?} must be refused as unterminated, got {err:?}"
        );
    }
}

/// `quote` is the one escaping helper every composition site uses, so its
/// round trip is the property the whole fix rests on. Asserted over values
/// chosen to hit each escape rule, and by *parsing back*, not by comparing
/// against a second hand-written escaping — that would only prove `quote`
/// agrees with itself.
#[test]
fn quote_round_trips_every_value_through_the_parser() {
    for v in [
        "plain",
        "two words",
        "a (b)",
        "quote\"inside",
        "back\\slash",
        "\\",
        "\"",
        "and",
        "or",
        "(",
        ")",
        "+tag",
        "project:x",
        "tab\there",
    ] {
        let f = Filter::parse(&format!("project:{}", quote(v)), anchor())
            .unwrap_or_else(|e| panic!("quote({v:?}) must parse back: {e}"));
        let ctx = MatchCtx {
            title: "",
            status: Status::Pending,
            priority: None,
            project: Some(v),
            tags: &[],
            due: None,
            completed: None,
            blocked: false,
        };
        assert!(f.matches(&ctx), "quote({v:?}) did not round trip");
    }

    // The empty value is NOT in the list above and is asserted here instead,
    // moved rather than deleted when `project:` stopped accepting it.
    //
    // It never named a reachable project: `project.create` refuses an empty
    // name (`missing or empty required field: name`), so `project:""` asked
    // for something that cannot exist and answered "No tasks." at exit 0.
    // The round-trip property this test is about — that `quote` escapes a
    // value the parser reads back — is vacuous for a value no project can
    // hold, and keeping the case as a success pinned the one silent token in
    // the grammar as though it were intended.
    //
    // Asserted as a refusal so the case is still covered: if `project:`
    // starts accepting an empty value again, this reddens rather than
    // quietly passing.
    assert!(
        Filter::parse(&format!("project:{}", quote("")), anchor()).is_err(),
        "an empty project name cannot exist, so `project:\"\"` must be \
         refused rather than matching nothing at exit 0"
    );
}

/// C8: the WRITE side must close the same round trip over the same values.
///
/// `quote` composes a literal that the read side parses back; this asserts
/// the write side's scanner reads that identical literal back to the same
/// value, as ONE word — so anything `quote` can emit, `tasqx add` can type.
/// Before the two sides shared a scanner, `quote("quote\"inside")` was
/// unreadable by sugar (it stored `quoteinside`), which made the escape this
/// grammar documents unmatchable for tags.
///
/// The same list as the read-side round trip above, deliberately: one value
/// added there and not here is exactly how the two would drift apart again.
#[test]
fn split_words_reads_back_everything_quote_can_emit() {
    for v in [
        "plain",
        "two words",
        "a (b)",
        "quote\"inside",
        "back\\slash",
        "\\",
        "\"",
        "",
        "and",
        "or",
        "(",
        ")",
        "+tag",
        "project:x",
        "tab\there",
    ] {
        let src = format!("project:{}", quote(v));
        let words = split_words(&src, "task text")
            .unwrap_or_else(|e| panic!("quote({v:?}) must scan on the write side: {e}"));
        assert_eq!(words.len(), 1, "quote({v:?}) must stay ONE word: {src}");
        assert_eq!(
            words[0].text,
            format!("project:{v}"),
            "quote({v:?}) lost its value"
        );
        assert!(words[0].quoted, "quote({v:?}) is quoted by construction");
    }
}

/// Parens are the ONE difference between the two callers, and it is lexical:
/// the read side groups with them, the write side has a title that may
/// contain them (`tasqx add "call (mom)"`). Everything about QUOTED is shared.
#[test]
fn parens_break_tokens_only_on_the_read_side() {
    let words = split_words("call (mom)", "task text").expect("scans");
    let texts: Vec<&str> = words.iter().map(|w| w.text.as_str()).collect();
    assert_eq!(
        texts,
        ["call", "(mom)"],
        "a paren is ordinary text in a title"
    );

    let toks = tokenize("call (mom)").expect("scans");
    let texts: Vec<&str> = toks.iter().map(|t| t.text.as_str()).collect();
    assert_eq!(
        texts,
        ["call", "(", "mom", ")"],
        "but grouping on the read side"
    );
}

/// An unterminated quote is refused on both sides, and the message names the
/// surface it was refused on — "in filter" is a lie about a `tasqx add`.
#[test]
fn an_unterminated_quote_is_refused_and_names_its_surface() {
    // `.err()` rather than `expect_err`, which would demand Debug on the
    // success type purely to serve a test.
    let e = split_words("+say\"hi", "task text")
        .err()
        .expect("must be refused")
        .to_string();
    assert!(e.contains("unterminated") && e.contains("task text"), "{e}");
    let e = tokenize("+say\"hi")
        .err()
        .expect("must be refused")
        .to_string();
    assert!(e.contains("unterminated") && e.contains("filter"), "{e}");
}

/// A command that changes tasks refuses what a list looks for in the titles.
#[test]
fn bare_words_are_what_the_parser_looks_for_in_titles() {
    let bare = |text| bare_words(text, anchor()).expect("words").join(" ");
    for (text, words) in [
        ("(+old)or(2)", "2"),
        ("+old OR -new And due:today", ""),
        ("title:bank or title:\"the bank\"", ""),
        ("(bank +old) \"and\" \"a:b\"", "bank and a:b"),
        ("@working status:any", ""),
    ] {
        assert_eq!(bare(text), words, "{text}");
    }
}
