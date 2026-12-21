//! Which argv elements are flags and which are filter text.

use super::support::{bin, fresh_config_dir};

/// C3 — `-tag` exclusion, core filter grammar, was never typable from a shell.
///
/// `filter/grammar.rs` documents `"-" WORD  # exclude tag`, the guide and the manual
/// both advertise it, and every filter positional was declared without
/// `allow_hyphen_values` — so clap rejected `tasqx list -needs` as an unknown
/// `-n` flag before tasqx saw a single token. A documented feature that has
/// never once run.
///
/// This is the `--due -1d` / `--remind -1h` trap (D13's neighbours, which carry
/// the opt-in with a comment calling it "required, not cosmetic") re-armed on
/// the POSITIONAL side, where it was simply missed.
///
/// The first fix reached for `allow_hyphen_values` and cost a regression;
/// `cli/argv.rs` explains why and what replaced it, and C3r below pins the
/// half this test does not. Only the real binary reproduces any of it: the bug
/// lives in argv parsing, above the point a unit test can reach.
#[test]
fn a_leading_hyphen_tag_exclusion_reaches_the_filter_parser() {
    let dir = fresh_config_dir("hyphen-filter");
    let run = |args: &[&str]| {
        bin("hyphen-filter", &dir)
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

    ok(&["add", "paint the shed", "+needs", "+home"]);
    ok(&["add", "other thing", "+home"]);

    // `list`: the excluded task is gone, the other one stays.
    let listed = ok(&["list", "-needs"]);
    assert!(
        !listed.contains("paint the shed"),
        "-needs must exclude the tagged task: {listed}"
    );
    assert!(
        listed.contains("other thing"),
        "-needs must not exclude everything else: {listed}"
    );

    // Every other filter-taking argument carries the same grammar and so must
    // accept the same token — `report` takes group_by first, `export` and
    // `watch` take a bare filter.
    let exported = ok(&["export", "-needs"]);
    assert!(
        !exported.contains("paint the shed"),
        "export must honour -tag too: {exported}"
    );
    assert!(
        exported.contains("other thing"),
        "export must still return the rest: {exported}"
    );
    assert!(
        run(&["report", "project", "-needs"]).status.success(),
        "report must accept -tag"
    );

    // Making `-tag` typable must not cost the flags: `--json` before the
    // filter still switches the output format instead of reaching the parser
    // as filter text. (After the filter is C3r's job.)
    let json = ok(&["list", "--json", "+home"]);
    assert!(
        json.trim_start().starts_with('{'),
        "--json must stay a flag, not become filter text: {json}"
    );

    // And an unknown flag must still be rejected, not silently treated as a
    // filter token — `--bogus` briefly parsed as "exclude the tag `-bogus`",
    // excluded nothing, and listed EVERY task with exit 0. The message must
    // name what was typed, since that is the whole recovery.
    let bogus = run(&["list", "--bogus"]);
    assert!(
        !bogus.status.success(),
        "an unknown flag must stay an error, not become filter text"
    );
    let err = String::from_utf8_lossy(&bogus.stderr);
    assert!(
        err.contains("--bogus"),
        "the error must name the offending flag: {err}"
    );
    assert!(
        err.contains("-tag"),
        "and point at the shape that does work: {err}"
    );
}

/// #130 — a mistyped FLAG on a filter-taking command fell straight to the
/// filter-DSL explanation ("a tag exclusion takes one dash…"), which is
/// correct grammar but the wrong story: `--output` is not a mistyped filter
/// token, it is one edit away from the real flag, `--out`. Close enough
/// (edit distance <= 2) gets named directly; anything not close to a real
/// flag still falls back to the C3 message pinned above.
#[test]
fn an_unrecognized_flag_close_to_a_real_one_is_named() {
    let dir = fresh_config_dir("flag-typo-hint");
    let run = |args: &[&str]| {
        bin("flag-typo-hint", &dir)
            .args(args)
            .output()
            .expect("run tasqx")
    };

    let out = run(&["report", "--html", "--output", "/tmp/flag-typo-hint.html"]);
    assert!(
        !out.status.success(),
        "an unrecognized flag must still be refused"
    );
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("--output") && err.contains("did you mean \"--out\"?"),
        "close typo must be named directly, not buried in the filter-DSL message: {err}"
    );
    assert!(
        !err.contains("a tag exclusion takes one dash"),
        "the near-flag hint must preempt the generic filter-DSL fallback: {err}"
    );

    // A token with nothing close among the subcommand's flags keeps the C3
    // fallback — the near-flag check must not swallow every unknown flag.
    let far = run(&["report", "--bogus"]);
    let far_err = String::from_utf8_lossy(&far.stderr);
    assert!(
        far_err.contains("a tag exclusion takes one dash"),
        "an unrelated flag must still fall back to the filter-DSL explanation: {far_err}"
    );
}

/// C3r — the fix for C3 broke the ordinary case: a flag typed AFTER the filter.
///
/// `allow_hyphen_values` on a multi-value positional does not mean "let a
/// leading hyphen through when it is not a flag" — it means "once this
/// positional starts consuming, every remaining hyphen token is one of its
/// values", and clap does not exempt its own declared flags. So `tasqx list
/// -needs` began working and `tasqx list @working --json` stopped: `--json`
/// reached the filter grammar as text and was rejected as a mistyped flag.
///
/// The C3 guard above missed it because it only ever wrote the flag FIRST
/// (`list --json +home`), the one order the setting does not affect. Both
/// orders are pinned here, on both filter-taking commands that have flags.
///
/// Only the real binary reproduces this. A unit test that hand-builds the
/// argv Vec chooses the split it is testing and so agrees with whatever the
/// code does — the bug IS the split.
#[test]
fn a_flag_after_a_filter_positional_is_still_a_flag() {
    let dir = fresh_config_dir("hyphen-filter-order");
    let run = |args: &[&str]| {
        bin("hyphen-filter-order", &dir)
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

    ok(&["add", "paint the shed", "+needs", "+home"]);
    ok(&["add", "other thing", "+home"]);

    // (b) a real flag is a flag in EVERY position, not only before the filter.
    for args in [
        vec!["list", "--json", "+home"],
        vec!["list", "+home", "--json"],
        vec!["list", "@working", "--json"],
        vec!["list", "-needs", "--json"],
    ] {
        let out = ok(&args);
        assert!(
            out.trim_start().starts_with('{'),
            "{args:?} must emit JSON, not a table: {out}"
        );
    }
    for args in [
        vec!["report", "project", "--html"],
        vec!["report", "project", "+home", "--html"],
    ] {
        let out = ok(&args);
        assert!(
            out.contains("<html"),
            "{args:?} must emit HTML, not a table: {out}"
        );
    }

    // (a) a leading-hyphen FILTER token still reaches the grammar, in every
    // position — including after a flag, and including the quoted form the
    // shell hands over as one token with a space in it.
    let after_flag = ok(&["list", "--json", "-needs"]);
    assert!(
        !after_flag.contains("paint the shed"),
        "-needs after a flag must still exclude: {after_flag}"
    );
    assert!(
        after_flag.contains("other thing"),
        "-needs must not exclude everything: {after_flag}"
    );
    let before_flag = ok(&["list", "-needs", "--json"]);
    assert!(
        !before_flag.contains("paint the shed"),
        "-needs before a flag must still exclude: {before_flag}"
    );
    let mixed = ok(&["list", "+home", "-needs"]);
    assert!(
        !mixed.contains("paint the shed"),
        "-needs beside another token must exclude: {mixed}"
    );
    // The quoted form, as a shell hands it over: one token, inner quotes intact
    // (`tasqx list '-"needs(paint)"'`). It survives the join-and-retokenize trip.
    // A paren, not a space: D172 refuses a tag containing whitespace.
    ok(&["add", "fence job", "+needs(paint)"]);
    let quoted = ok(&["list", "-\"needs(paint)\""]);
    assert!(
        !quoted.contains("fence job"),
        "a quoted tag exclusion must exclude: {quoted}"
    );
    assert!(
        quoted.contains("other thing"),
        "and must not exclude everything: {quoted}"
    );

    // (b) an unknown flag stays an ERROR wherever it appears — never silent
    // filter text that widens the result set, and never a bare clap usage dump:
    // the message names what was typed and the shape that would have worked.
    for args in [
        vec!["list", "--nosuchflag"],
        vec!["list", "+home", "--nosuchflag"],
    ] {
        let out = run(&args);
        assert!(
            !out.status.success(),
            "{args:?}: an unknown flag must stay an error"
        );
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(
            err.contains("--nosuchflag"),
            "{args:?}: name the offending flag: {err}"
        );
        assert!(
            err.contains("-tag"),
            "{args:?}: point at the shape that works: {err}"
        );
    }
}

/// C7: the argv pre-pass sentinel leaked into flag VALUES.
///
/// `prepass` escaped every single-dash token after a filter subcommand, but
/// `unescape` only ever runs on the filter tail — so a single-dash token that
/// clap consumed as a flag's value kept its raw U+0001 and was used, and
/// printed, as-is: `tasqx list --theme -nord` answered
/// `unknown theme "\u{1}nord"` and then rendered the default. Before the
/// pre-pass existed the same line failed cleanly with `unexpected argument`.
///
/// The assertion is deliberately not "this one command errors" but "no output
/// on any path contains the sentinel": the bug is structural, so the guard is
/// the property, not the symptom. Both argument ORDERS and both quoting
/// SPELLINGS (`--theme -nord` and `--theme=-nord`) are exercised, because the
/// two previous bugs in this cluster both hid in the order that was not tested.
/// Through the real binary: the escape decision IS the argv split, and a unit
/// test that builds the Vec itself would encode the buggy split as its input.
#[test]
fn the_argv_sentinel_never_reaches_a_flag_value() {
    let dir = fresh_config_dir("sentinel-leak");
    // TASQX_FORCE_COLOR because the theme is only RESOLVED on the tty path, and
    // a test harness is not a tty: without it `--theme` is never read and the
    // leak this test exists for is invisible.
    let run = |args: &[&str]| {
        bin("sentinel-leak", &dir)
            .env("TASQX_FORCE_COLOR", "1")
            .args(args)
            .output()
            .expect("run tasqx")
    };

    assert!(run(&["add", "paint the shed", "+needs"]).status.success());

    for args in [
        vec!["list", "--theme", "-nord"],
        vec!["list", "-needs", "--theme", "-nord"],
        vec!["list", "--theme", "-nord", "-needs"],
        vec!["list", "--theme=-nord"],
        vec!["list", "--socket", "-x"],
        vec!["export", "--theme", "-nord"],
        vec!["watch", "--socket", "-x"],
        vec!["report", "project", "--out", "-x"],
        vec!["report", "project", "-needs", "--out", "-x"],
    ] {
        let out = run(&args);
        let seen = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        // Both spellings of the leak: raw, as a Display message prints it, and
        // `\u{1}` as a Debug-formatted one does. The theme warning quotes the
        // name with `{:?}`, so the raw-byte check alone silently passed it.
        assert!(
            !seen.contains('\u{1}') && !seen.contains("\\u{1}"),
            "{args:?} leaked the argv escape sentinel into a value: {seen:?}"
        );
    }

    // And the value itself must arrive intact, not merely sentinel-free: a
    // leading-dash theme name is a name the resolver should reject BY NAME.
    let out = run(&["list", "--theme=-nord"]);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("-nord"),
        "the warning must name the value the user typed: {err}"
    );
}

/// `--socket` on a verb that opens the store in-process was accepted and
/// silently ignored (2026-08-31 daemon field test, finding #3): with a daemon
/// owning one store and `TASQX_DB` naming another, `tasqx api --socket <addr>`
/// wrote to `$TASQX_DB` — creating a second store and answering `short_id: 1`
/// from it — while the plain CLI verb beside it, same flag, routed to the
/// daemon. Two live tasks numbered 1, in two files, from two commands that
/// differ only in a flag one of them discards. D73 rules the flag refused on
/// every verb that cannot honour it: `api`, `mcp`, `chart`, `report --html`.
///
/// The refusal must fire before any transport opens, so none of these needs a
/// daemon, stdin, or a readable store — which is also why a hang here is a
/// failure and not an environment problem.
#[test]
fn an_explicit_socket_on_a_verb_that_cannot_honour_it_is_refused_not_ignored() {
    let dir = fresh_config_dir("inert-socket");
    for args in [
        &["--socket", "tasqx-reg-inert", "api"][..],
        &["--socket", "tasqx-reg-inert", "mcp", "serve"][..],
        &["--socket", "tasqx-reg-inert", "mcp", "selftest"][..],
        &["--socket", "tasqx-reg-inert", "chart", "burndown"][..],
        &["--socket", "tasqx-reg-inert", "report", "--html"][..],
    ] {
        let out = bin("inert-socket", &dir)
            .args(args)
            .output()
            .expect("run tasqx");
        assert_eq!(
            out.status.code(),
            Some(2),
            "{args:?} must refuse the flag as bad_request, got stdout={} stderr={}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.contains("--socket is not honoured here"),
            "{args:?} must name the flag and the refusal: {stderr}"
        );
        assert!(
            stderr.contains("D73"),
            "{args:?} must cite the ruling so the reader can find the why: {stderr}"
        );
    }

    // The control: an ordinary verb still takes the flag — it routes through a
    // reachable daemon or falls back in-process (here `--no-daemon` from the
    // fixture short-circuits the fallback). The refusal is per-verb, not global.
    let out = bin("inert-socket", &dir)
        .args(["--socket", "tasqx-reg-inert", "list"])
        .output()
        .expect("run tasqx");
    assert!(
        out.status.success(),
        "`list --socket` must not be refused: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}
