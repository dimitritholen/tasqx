//! A value the shell quoted reaches the store and the filter parser whole.

use super::support::{bin, fresh_config_dir};

/// C2 — `+"a tag"` was split at the space on the WRITE path, and the leftover
/// fragment was absorbed by the title.
///
/// `tasqx add "painting job" +"needs paint"` stored the tag `needs` and RENAMED
/// the task to `painting job paint`, exit 0, no warning. `modify` was worse:
/// `modify 1 +"big job"` set the title to `job`, destroying it.
///
/// This is D13's bug one token later — sugar re-splitting an argv element the
/// shell had already delimited — so it is D13's fix, extended to `+tag`. Only
/// the real binary reproduces it: the mangling happens between argv and the
/// parser, so a hand-built `Vec` in a unit test can be written to hide it.
///
/// D172 then ruled a tag may not contain whitespace at all, so the whole argv
/// element now reaches the core as ONE tag and is refused there, naming it —
/// and a fragment of it still never reaches the title, because nothing is
/// written.
#[test]
fn a_shell_quoted_tag_survives_add_and_modify_whole() {
    let dir = fresh_config_dir("spaced-tag");
    let run = |tag: &str, args: &[&str]| bin(tag, &dir).args(args).output().expect("run tasqx");
    let json = |tag: &str, args: &[&str]| -> String {
        let out = run(tag, args);
        assert!(
            out.status.success(),
            "{args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).to_string()
    };
    let refused = |args: &[&str], tag: &str| {
        let out = run("spaced-tag", args);
        let err = String::from_utf8_lossy(&out.stderr);
        assert_eq!(
            out.status.code(),
            Some(2),
            "{args:?} must be bad_request: {err}"
        );
        assert!(
            err.contains(&format!("{tag:?}")),
            "the refusal names the WHOLE argv element as the tag: {err}"
        );
    };

    json("spaced-tag", &["init", "work"]);
    refused(&["add", "painting job", "+needs paint"], "needs paint");
    json("spaced-tag", &["add", "painting job"]);

    // `modify` routes `+tag` to a follow-up `tag.add` (D13) through the same
    // parser, so it carried the identical bug — and there it ate the title whole.
    refused(&["modify", "1", "+big job"], "big job");
    let shown = json("spaced-tag", &["--json", "show", "1"]);
    assert!(
        shown.contains(r#""title": "painting job""#),
        "a refused sugar-only modify must not touch the title: {shown}"
    );

    // The literal-quote form (quotes reaching argv unstripped) must agree with
    // the shell-stripped form — the same equivalence C1 relies on when reading.
    refused(&["add", "second", r#"+"needs paint""#], "needs paint");
}

/// C5 — the READ side joined argv with spaces, so C2's quoting was unreachable.
///
/// C2 taught the WRITE side that the shell's argument boundaries are
/// information: `tasqx add "painted" +"needs paint"` stores the tag whole. The
/// read side then took the same argv, joined it with spaces and handed the flat
/// string to the filter tokenizer, which re-split it at the space the shell had
/// already consumed — so `tasqx list +"needs paint"` failed with `unknown
/// filter token "paint"`. A tag you could create in the natural shell form
/// could not be filtered for in the natural shell form, and the two sides
/// disagreed about what the shell had already decided.
///
/// D172 later refused a tag containing a space, so the tag below carries a
/// paren instead — the other character only quoting carries through.
///
/// Both spellings must converge on the same filter, exactly as C2 made the two
/// write-side spellings converge, and an ordinary multi-element filter
/// (`+api status:done`) must still parse as several tokens — the failure mode a
/// blanket "quote every element" fix would introduce.
///
/// All four read commands that take a filter tail are pinned: they each had
/// their own `join(" ")` and would drift apart one at a time otherwise. Only
/// the real binary reproduces any of it — the bug is the argv split, so a unit
/// test that hand-builds the Vec encodes the buggy split as its own input.
#[test]
fn a_shell_quoted_filter_value_reaches_the_parser_whole() {
    let dir = fresh_config_dir("read-quoting");
    let run = |args: &[&str]| -> std::process::Output {
        bin("read-quoting", &dir)
            .args(args)
            .output()
            .expect("run tasqx")
    };
    let ok = |args: &[&str]| -> String {
        let out = run(args);
        assert!(
            out.status.success(),
            "{args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).to_string()
    };

    ok(&["init", "Home Renovation"]);
    ok(&["add", "painted", "+needs(paint)"]);
    ok(&["add", "unrelated", "+api"]);

    // `list`: the literal-quote form is what the tool teaches and must work.
    let s = ok(&["list", r#"+"needs(paint)""#]);
    assert!(
        s.contains("painted"),
        "the literal form must select the quoted tag: {s}"
    );
    assert!(
        !s.contains("unrelated"),
        "and must not widen to every task: {s}"
    );
    // A value key with a space behaves the same; `Home Renovation` is the
    // project `add` accepted whole one command earlier.
    let s = ok(&["list", r#"project:"Home Renovation""#]);
    assert!(
        s.contains("painted") && s.contains("unrelated"),
        "the literal form names the project: {s}"
    );

    // N1a: the shell-STRIPPED form is still not guessed back into one value. The
    // re-quoting heuristic could not tell a spaced value from a whole expression
    // passed as one argument. Since D210 the stray word is a title term, so the
    // stripped form is answered as the first word AND a title term: no row here
    // is tagged `needs`, so it selects nothing.
    let out = run(&["list", "+needs paint"]);
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert!(
        !String::from_utf8_lossy(&out.stdout).contains("painted"),
        "`+needs paint` must not select the spaced tag"
    );
    assert!(
        String::from_utf8_lossy(&out.stderr).contains(r#"+"needs paint""#),
        "an empty `+needs paint` must hint the quoted spelling on stderr: {out:?}"
    );
    // The project form is still refused: `Home` is no project.
    let out = run(&["list", "project:Home Renovation"]);
    assert_eq!(out.status.code(), Some(4), "{out:?}");
    // And the reading the heuristic used to lose now works, which is the point:
    // an element that opens with a prefix and continues into an EXPRESSION was
    // read as one tag literally named `api or +nosuch`, and answered "No tasks."
    let s = ok(&["list", "+api or +nosuch"]);
    assert!(
        s.contains("unrelated") && !s.contains("painted"),
        "an expression in one argv element: {s}"
    );

    // Several argv elements must still be several tokens: this filter matches
    // nothing precisely because both predicates are read and ANDed.
    let s = ok(&["list", "+api", "status:done"]);
    assert!(
        // Finding #4 (audit-2026-09): the empty-result line now quotes the
        // filter back (D55's rule, extended from `pick` to `list`), so the
        // needle is the message's own opening rather than the whole sentence.
        s.contains("No tasks match"),
        "a multi-element filter must stay multi-token: {s}"
    );
    let s = ok(&["list", "+api", "status:pending"]);
    assert!(
        s.contains("unrelated") && !s.contains("painted"),
        "and still select: {s}"
    );

    // `export`, `report` and `watch` each carried their own join.
    let s = ok(&["export", r#"+"needs(paint)""#]);
    assert!(
        s.contains("painted") && !s.contains("unrelated"),
        "export takes a filter too: {s}"
    );
    let s = ok(&["report", "project", r#"+"needs(paint)""#]);
    assert!(
        s.contains("Home Renovation"),
        "report's tail after group_by is a filter: {s}"
    );
    // `watch` blocks on a daemon, so only its argument handling is reachable:
    // the filter must at least not be rejected as unparseable before connecting.
    let out = run(&["watch", r#"+"needs(paint)""#, "--json"]);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        !err.contains("unknown filter token"),
        "watch must not mis-split its filter: {err}"
    );
}

/// C8: the write-side sugar tokenizer and the read-side filter grammar
/// disagreed about the SAME quoting syntax.
///
/// `filter/grammar.rs`'s GRAMMAR documents `QUOTED := a run between double quotes;
/// backslash escapes a quote or a backslash`, and the read side implements it.
/// The write side had its own second tokenizer that treated `"` as a pure
/// delimiter with no escapes at all, so:
///   * `add wall '+say"hi'` stored the tag `sayhi`, exit 0 — the quote silently
///     swallowed, and the documented escape unmatchable for tags because no
///     write path could mint a value containing a quote;
///   * `add t 'project:My "Big" Project'` split at the embedded quote and then
///     blamed the user for a project (`My`) that exists and is reachable both
///     via `--project` and via the read-side filter;
///   * `add t 'project:"My \"Big\" Project"'` stored the mangled literal
///     `My \Big\ Project`, because `\` was ordinary text on the write side.
///
/// The fix is ONE rule, not a third tokenizer: the write side now splits with
/// `tasqx_core::filter::split_words`, the same scanner the read side's
/// `tokenize` is built on. This test is the guard that they cannot drift apart
/// again — it pins the ROUND TRIP, creating each value through sugar and then
/// naming that exact value in a filter.
///
/// Through the real binary, and in BOTH argument orders and BOTH quoting
/// spellings: the bug is the argv split, so a unit test that hand-builds the
/// Vec encodes the buggy split as its own input, and the previous fix in this
/// cluster passed against a broken tree by testing only one order.
#[test]
fn one_quoting_rule_spans_the_write_and_read_sides() {
    let dir = fresh_config_dir("one-quoting-rule");
    let run = |args: &[&str]| -> std::process::Output {
        bin("one-quoting-rule", &dir)
            .args(args)
            .output()
            .expect("run tasqx")
    };
    let ok = |args: &[&str]| -> String {
        let out = run(args);
        assert!(
            out.status.success(),
            "{args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).to_string()
    };

    // Every character the grammar has to survive at once: a space, a double
    // quote, a backslash and a paren — the last three being exactly the ones
    // the read side calls out as special.
    let project = r#"a "b" \c (d)"#;
    // The literal-quote spelling of each, i.e. what `filter::quote` emits.
    let project_lit = r#"project:"a \"b\" \\c (d)""#;
    let tag_lit = r#"+"say\"hi""#;

    ok(&["init", project]);

    // Sugar must be able to NAME the value, in either token order.
    ok(&["add", "before", project_lit, tag_lit]);
    ok(&["add", "after", tag_lit, project_lit]);
    // …and the value must arrive whole, not with its escapes eaten.
    let s = ok(&["list", "--json"]);
    assert_eq!(
        s.matches(r#""a \"b\" \\c (d)""#).count(),
        2,
        "sugar must store the project verbatim, both orders: {s}"
    );
    assert_eq!(
        s.matches(r#""say\"hi""#).count(),
        2,
        "and the tag verbatim: {s}"
    );

    // The round trip closes: the read side names what the write side created.
    let s = ok(&["list", project_lit]);
    assert!(
        s.contains("before") && s.contains("after"),
        "filter must name the project: {s}"
    );
    let s = ok(&["list", tag_lit]);
    assert!(
        s.contains("before") && s.contains("after"),
        "filter must name the tag: {s}"
    );

    // The two spellings converge, as they already do on the read side: a value
    // whose only special character is a space needs no quotes once the shell
    // has drawn the argument boundary.
    // The WRITE side still honours the argv boundary the shell drew — sugar
    // gets one element and has no expression grammar to be ambiguous against —
    // so both spellings create the same project. The READ side is where the
    // ambiguity lives, and since N1a it teaches the literal form rather than
    // guessing (see `a_shell_quoted_filter_value_reaches_the_parser_whole`).
    ok(&["init", "Home Renovation"]);
    ok(&["add", "stripped", "project:Home Renovation"]);
    ok(&["add", "literal", r#"project:"Home Renovation""#]);
    let s = ok(&["list", r#"project:"Home Renovation""#]);
    assert!(
        s.contains("stripped") && s.contains("literal"),
        "both write spellings converge: {s}"
    );

    // A lone quote is now a refusal, not a silent swallow. `+say"hi` opens a
    // quoted run that never closes; guessing where it ended is how the tag
    // `sayhi` — a value the user never typed — used to get stored.
    let out = run(&["add", "wall", r#"+say"hi"#]);
    assert_eq!(
        out.status.code(),
        Some(2),
        "an unterminated quote must be a bad_request"
    );
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("unterminated"), "and must say so: {err}");
    assert!(
        err.contains('\\'),
        "and name the escape that is the way out: {err}"
    );
    let s = ok(&["list", "--json"]);
    assert!(
        !s.contains("sayhi"),
        "nothing may be stored from a refused line: {s}"
    );

    // A whole-element value is NOT truncated — the shell drew that boundary —
    // so an unknown name there stays the plain typo message it should be.
    let out = run(&["add", "t", "project:No Such Project"]);
    assert_eq!(
        out.status.code(),
        Some(4),
        "an unknown project is still not_found"
    );
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("No Such Project"),
        "the whole name is named: {err}"
    );
    assert!(
        !err.contains("before the first space"),
        "nothing was cut, so say nothing: {err}"
    );

    // But a `project:` token that really WAS cut at a space must not present the
    // fragment as though the user typed it. `project:My "Big" Project` splits
    // into three tokens on both sides — the read side rejects the strays, and
    // the write side used to answer `no project named My (create it with
    // `tasqx init My`)` about a project that existed and was reachable both via
    // `--project` and via the filter. Only the sugar path could not name it.
    ok(&["init", r#"My "Big" Project"#]);
    let out = run(&["add", "t", r#"project:My "Big" Project"#]);
    assert_eq!(out.status.code(), Some(4), "still a not_found");
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("before the first space") && err.contains(r#"project:"My"#),
        "the message must own the cut and show the spelling that names a whole one: {err}"
    );

    // And the spelling it advises must actually work.
    ok(&["add", "t2", r#"project:"My \"Big\" Project""#]);
    let s = ok(&["list", r#"project:"My \"Big\" Project""#]);
    assert!(
        s.contains("t2"),
        "the advised spelling must round trip: {s}"
    );

    // A whole `project:` token that names an unknown project with embedded
    // quotes and spaces gets the plain (non-cut) not_found message — but the
    // `tasqx init …` hint inside it used to interpolate the name raw, so
    // pasting it verbatim handed clap `My "Big" Project` as three arguments
    // instead of one and failed with an unrelated usage error. The hint must
    // be shell-quoted the way the cut-name branch above already is.
    let out = run(&["add", "quoted", r#"project:"My \"Small\" Project""#]);
    assert_eq!(out.status.code(), Some(4), "still a not_found");
    let err = String::from_utf8_lossy(&out.stderr).to_string();
    assert!(
        err.contains(r#"tasqx init 'My "Small" Project'"#),
        "the hint must be a single shell-safe argument: {err}"
    );
}
