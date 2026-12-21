//! What is refused, and the message it is refused with.

use super::super::grammar::TOKEN_SHAPES;
use super::*;

/// Only a bare word becomes a title term. A word that is a malformed token
/// of the grammar stays an error.
#[test]
fn malformed_tokens_are_still_refused() {
    for input in [
        "due.before:",
        "bogus:thing",
        "@nonsense",
        "--flag",
        "-",
        "+",
        "status:nope",
        r#""""#,
    ] {
        assert!(Filter::parse(input, anchor()).is_err(), "{input:?}");
    }
}

/// **A closed vocabulary refuses a typo; an open one merely fails to match.**
///
/// This test used to pin the opposite rule — `status:pendign` matched no row
/// and said nothing — on D27's stated ground that "values are data and the
/// set of valid ones is a runtime question". That ground is simply false for
/// `status:`. [`Status::ALL`] is five compile-time variants; the set is as
/// closed as the token grammar itself, and every *other* closed vocabulary in
/// this codebase already refuses an unknown member — `parse_sort` on a sort
/// key, `Status::parse` on `task.modify` and `store.import`, `Priority::parse`
/// beside it. `status:` answering a typo with silence made it the last one,
/// and made the same input a `bad_request` on the write path and a confident
/// empty table on the read path.
///
/// A project name or a tag stays on the old rule, and that is not an
/// inconsistency: those vocabularies genuinely *are* runtime questions, and
/// the write path already refuses an unknown project (D23), so a filter
/// naming one cannot be answering a question the store could have answered.
///
/// The empty value is in this list on purpose. `status:` with nothing after
/// it is not a member of the closed set, so it takes the same refusal — which
/// also matches how the grammar already treats an empty value for `+` and
/// `-`, where a bare `+` is an unknown token rather than a match-nothing tag.
#[test]
fn an_unrecognised_status_value_is_refused_naming_the_accepted_set() {
    // All whitespace-free: a value containing a space is split by the
    // tokenizer long before status parsing sees it, so those inputs would
    // exercise the tokenizer rather than this rule.
    for bogus in ["bogus", "canceled", "PENDING", "Done", "pending2", ""] {
        let err = Filter::parse(&format!("status:{bogus}"), anchor())
            .expect_err(&format!(
                "status:{bogus:?} must be refused, not silently match nothing"
            ))
            .to_string();
        assert!(
            err.contains(&format!("{bogus:?}")),
            "the refusal must name the offending value; got {err:?}"
        );
        // Driven off `Status::ALL`, so a sixth variant joins the message the
        // day it exists rather than when someone remembers this string.
        for s in Status::ALL {
            assert!(
                err.contains(s.as_str()),
                "the refusal must list {:?} as an accepted value; got {err:?}",
                s.as_str()
            );
        }
    }
}

/// An unrecognised priority is refused naming the accepted set, on D34's
/// terms: priority is closed and compile-time, so a typo must not be
/// answered with the same silent empty table an open vocabulary earns.
#[test]
fn an_unrecognised_priority_value_is_refused_naming_the_accepted_set() {
    let err = refused("priority:X");
    assert!(err.contains("unknown priority"), "{err}");
    assert!(
        err.contains('H') && err.contains('M') && err.contains('L'),
        "{err}"
    );
}

/// `project:` with no value at all must not be refused as an "unknown
/// filter token" — that message then lists `project:` itself among the
/// tokens it claims not to recognise, a contradiction that leaves an
/// agent with no repair that converges (re-sending `project:` fails
/// identically). The real fault is the missing value, so the message
/// must say that instead.
#[test]
fn bare_project_colon_names_the_missing_value_not_an_unknown_token() {
    let err = Filter::parse("project:", anchor()).unwrap_err().to_string();
    assert!(
        !err.contains("unknown filter token"),
        "the token is recognised (it's `project:`); the value is missing: {err:?}"
    );
    assert!(
        err.contains("project:") && err.to_lowercase().contains("needs a value"),
        "expected a message naming `project:` and that it needs a value, got {err:?}"
    );
}

/// A doubled dash is a mistyped flag, not a tag exclusion.
///
/// The dash count is the whole discriminator between filter text and a
/// flag: `cli/argv.rs` reads it to decide what to hide from clap, and on
/// the API and MCP paths this parser is the only thing that reads it at
/// all. Parsed as a tag exclusion, `--json` excluded nothing and so matched
/// everything, turning a typo into a silently wider result set. The
/// single-dash form must keep working exactly as before.
#[test]
fn a_doubled_dash_is_rejected_rather_than_matching_everything() {
    let err = Filter::parse("--json", anchor())
        .expect_err("`--json` is a flag, not a tag exclusion")
        .to_string();
    assert!(
        err.contains("--json"),
        "the error must name what was typed: {err}"
    );
    assert!(
        err.contains("-tag"),
        "and point at the shape that works: {err}"
    );

    let f = Filter::parse("-needs", anchor()).expect("one dash is still a tag exclusion");
    let tagged = vec!["needs".to_string()];
    fn ctx(tags: &[String]) -> MatchCtx<'_> {
        MatchCtx {
            title: "",
            status: Status::Pending,
            priority: None,
            project: None,
            tags,
            due: None,
            completed: None,
            blocked: false,
        }
    }
    assert!(
        !f.matches(&ctx(&tagged)),
        "-needs must exclude the tagged task"
    );
    assert!(f.matches(&ctx(&[])), "-needs must keep everything else");
}

/// Every refusal's exact text, one input per kind: the messages are built in
/// one `Display` impl, away from the sites that raise them.
#[test]
fn every_refusal_keeps_its_exact_message() {
    let deep = format!("{}+a{}", "(".repeat(65), ")".repeat(65));
    let date = datetime::parse_when("garbage", anchor())
        .expect_err("garbage is no date")
        .message;
    let cases = [
        ("+a )", r#"unexpected ")" in filter"#.to_string()),
        (
            r#""abc"#,
            r#"unterminated '"' in filter (a quoted value must be closed; write \" for a literal quote)"#
                .to_string(),
        ),
        (
            r#""a\x""#,
            r#"unknown escape "\x" in filter (inside quotes only \" and \\ are escapes)"#.to_string(),
        ),
        ("+a and", "expected a filter term".to_string()),
        (deep.as_str(), "filter nests more than 64 '(' groups deep".to_string()),
        ("(+a", "unclosed '(' in filter".to_string()),
        (
            "--json",
            format!(
                r#"unknown flag "--json" (a tag exclusion takes one dash, as -tag; filter tokens are {TOKEN_SHAPES})"#
            ),
        ),
        (
            "project:",
            r#"`project:` needs a value — e.g. project:finly-next, or project:"tasqx review 2026-09" when it contains a space"#
                .to_string(),
        ),
        (
            "title:",
            r#"`title:` needs a value — e.g. title:review, or title:"weekly planning" when it contains a space"#
                .to_string(),
        ),
        (
            "status:nope",
            format!(
                r#"unknown status "nope" (expected one of: {} — or `status:blocked` for the derived blocked flag)"#,
                Status::accepted()
            ),
        ),
        (
            "priority:X",
            r#"unknown priority "X" (expected one of: H, high, M, medium, med, L, low)"#.to_string(),
        ),
        ("due.before:garbage", format!("`due.before:` needs a date — {date}")),
        (
            "foo:bar",
            format!(r#"unknown filter token "foo:bar" (expected {TOKEN_SHAPES})"#),
        ),
    ];
    for (input, want) in cases {
        assert_eq!(refused(input), want, "{input:?}");
    }
    assert_eq!(
        split_words(r#""a"#, "task text").err().map(|e| e.to_string()),
        Some(
            r#"unterminated '"' in task text (a quoted value must be closed; write \" for a literal quote)"#
                .to_string()
        )
    );
}
