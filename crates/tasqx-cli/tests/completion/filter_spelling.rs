//! A filter candidate is offered only as a word the shell and clap pass on
//! unchanged.

use super::support::{
    bin_on, complete_bash_in, seeded_filter, BUDGET, GENEROUS, SEP, SHORT_FLAG_TAG_EXCLUSION,
    SHORT_FLAG_TAG_SUGAR, VAR,
};
use crate::common;
use std::process::Command;

/// Under PowerShell the two `@` shapes are offered QUOTED, because PowerShell
/// throws an unquoted `@word` away.
///
/// # The defect this pins
///
/// PowerShell's splatting operator claims a leading `@` even in an argument to a
/// native executable, and the token does not arrive mangled — it disappears:
///
/// ```text
///   PS> tasqx list @nonsensetoken     -> every task, exit 0
///   PS> tasqx list '@nonsensetoken'   -> unknown filter token, exit 2
/// ```
///
/// So Tab-completing `@blocked` there listed EVERY task at exit 0, which is the
/// silent-drop class delivered by the menu. It shipped because the comment
/// exempting these shapes cited a measurement made with `@working` itself — a
/// token that selects pending|active and therefore returns the same rows whether
/// it survives or is dropped. A probe that cannot fail is not a measurement, and
/// the assertion below is written against a token that CAN fail.
///
/// Driven through the real binary with `$TASQX_COMPLETE=powershell`, which is
/// what the shipped registration sets. The bash spelling is asserted in the same
/// test so the special case is proven to be narrow rather than merely present:
/// ten of the twelve shapes were re-measured in PowerShell and pass through
/// untouched, so quoting them all would be a cost with no defect behind it.
#[test]
fn the_at_shapes_are_quoted_for_the_one_shell_that_eats_them() {
    let (db, socket) = seeded_filter("powershell-at");

    // Each shell's registration reads the candidates back its own way, so the
    // test has to as well: bash separates on `$_CLAP_IFS`, PowerShell writes one
    // candidate per LINE and never sets that variable
    // (`clap_complete-4.6.7/src/env/shells.rs`). Splitting PowerShell's output on
    // the bash sentinel returns one string with newlines in it, which compares
    // unequal to everything and would have made this test unwritable rather than
    // wrong — but only after looking like a quoting failure.
    let complete_in = |shell: &str, words: &[&str], cursor: usize| -> Vec<String> {
        let mut cmd = Command::new(common::tasqx_exe());
        cmd.env(VAR, shell)
            .env(BUDGET, GENEROUS)
            .env("TASQX_DB", &db)
            .env("TASQX_SOCK", &socket)
            .env("_CLAP_COMPLETE_INDEX", cursor.to_string());
        if shell == "bash" {
            cmd.env("_CLAP_IFS", SEP.to_string());
        }
        let out = cmd
            .arg("--")
            .args(words)
            .output()
            .expect("run the completion callback");
        assert_eq!(out.status.code(), Some(0), "the callback must exit 0");
        assert!(out.stderr.is_empty(), "the callback must not write stderr");
        let sep = if shell == "bash" { SEP } else { '\n' };
        String::from_utf8_lossy(&out.stdout)
            .split(sep)
            .map(str::trim)
            .filter(|c| !c.is_empty())
            .map(str::to_string)
            .collect()
    };

    let ps = complete_in("powershell", &["tasqx", "list", "@"], 2);
    assert_eq!(
        ps,
        ["'@working'", "'@blocked'", "'@claimed'", "'@stalled'"],
        "PowerShell throws an unquoted `@word` away, so the candidate must carry \
         its quotes or completing it silently lists every task"
    );

    // Matched on the BARE spelling — it is what the user typed. Filtering on the
    // quoted one would make this menu answer nothing the moment `@` is pressed,
    // which is the failure mode `deliverable_as_one_word` records for quoted
    // values on the engine-filtered surfaces.
    assert_eq!(
        complete_in("powershell", &["tasqx", "list", "@w"], 2),
        ["'@working'"]
    );

    // Every other shape is untouched there, so the special case is as narrow as
    // the defect. `project:` is the interesting one: it is a stub, not a value.
    let ps_all = complete_in("powershell", &["tasqx", "list", ""], 2);
    assert!(
        ps_all.iter().any(|c| c == "project:") && ps_all.iter().any(|c| c == "and"),
        "only the `@` shapes are quoted under PowerShell, got {ps_all:?}"
    );

    // And bash, which delivers `@` intact, keeps the bare spelling.
    assert_eq!(
        complete_in("bash", &["tasqx", "list", "@"], 2),
        ["@working", "@blocked", "@claimed", "@stalled"],
        "quoting these outside PowerShell would insert literal quote characters \
         into a command line that does not need them"
    );

    let _ = std::fs::remove_dir_all(db.parent().expect("fixture dir"));
}

/// A tag exclusion clap would read as its own short flag is never offered, on
/// any of the four filter commands.
///
/// # Two parsers stand between a candidate and the filter, and only one was asked
///
/// `-h` is valid filter grammar: `filter::Filter::parse` reads it as excluding
/// the tag `h`, and the JSON API applies it that way. The completion gate asked
/// exactly that parser and was satisfied. But on the CLI the token never reaches
/// the filter — `argv::prepass` leaves a one-character dash token alone on
/// purpose, so that `tasqx list -h` still prints help rather than hiding the help
/// flag behind the escape sentinel. Measured with a task tagged `h`:
/// `tasqx list -<TAB>` offered `-h`, and choosing it printed the help text at
/// exit 0 instead of filtering anything.
///
/// So the gate now asks `argv::reaches_the_filter_tail` as well, and this is the
/// end-to-end proof: the candidate is absent, and — the half that says WHY it
/// must be absent — running it does something else entirely.
///
/// The tag itself is still reachable as `+h`, which is asserted too: the rule is
/// "not excludable from the CLI", not "not completable", and withholding both
/// would be an under-offer justified by a defect in the other direction.
#[test]
fn a_tag_exclusion_clap_would_read_as_a_flag_is_never_offered() {
    let (db, socket) = seeded_filter("short-flag-tag");

    for (cursor, words) in [
        (2, &["tasqx", "list", "-"][..]),
        (2, &["tasqx", "export", "-"][..]),
        (2, &["tasqx", "watch", "-"][..]),
        (3, &["tasqx", "report", "project", "-"][..]),
    ] {
        let got = complete_bash_in(&db, &socket, cursor, words);
        // COUNTED, not searched. `-h` is legitimately in this menu once — it is
        // clap's own help flag, offered by the engine, and suppressing that
        // would be a different defect. What must not happen is the provider
        // adding a SECOND one as a tag exclusion, which is exactly how the
        // measurement read before the gate: `-V -api -h --json … -h -V`, with
        // both spellings appearing twice.
        let offered = got
            .iter()
            .filter(|c| *c == SHORT_FLAG_TAG_EXCLUSION)
            .count();
        assert_eq!(
            offered, 1,
            "`{words:?}` offers {SHORT_FLAG_TAG_EXCLUSION:?} {offered} times; \
             one is clap's help flag and any more is the provider composing a \
             tag exclusion that never reaches the filter — choosing it prints \
             help at exit 0 instead of filtering. got {got:?}"
        );
        // The seam is still alive for exclusions that DO reach the tail; without
        // this the assertion above would pass for a provider offering nothing.
        assert!(
            got.iter().any(|c| c == "-api"),
            "`{words:?}` offered no tag exclusions at all, so the check above \
             proves nothing. got {got:?}"
        );
    }

    // What the withheld candidate would have done, stated as a measurement
    // rather than as a claim in a comment.
    let ran = bin_on(&db)
        .args(["list", SHORT_FLAG_TAG_EXCLUSION])
        .output()
        .expect("run the candidate that must not be offered");
    let stdout = String::from_utf8_lossy(&ran.stdout);
    assert!(
        ran.status.success() && stdout.contains("Usage:"),
        "the premise of this guard is that `list {SHORT_FLAG_TAG_EXCLUSION}` is \
         clap's help flag; if that changed, the withholding may no longer be \
         needed. got exit {:?}, stdout {stdout:?}",
        ran.status.code()
    );

    // And the tag is still completable in the direction that works.
    let included = complete_bash_in(&db, &socket, 2, &["tasqx", "list", "+h"]);
    assert_eq!(
        included,
        [SHORT_FLAG_TAG_SUGAR],
        "the tag is not excludable from the CLI, which is not a reason to stop \
         offering it as an inclusion"
    );

    let _ = std::fs::remove_dir_all(db.parent().expect("fixture dir"));
}

/// The round-trip gate through the binary: a candidate the FILTER PARSER would
/// read as something else is never offered.
///
/// `+blocked` is the case, and it is not hypothetical — the store really holds a
/// tag named `blocked`. `filter/predicate.rs` claims that spelling for the derived
/// blocked flag before it reaches the tag branch, so a completion gated on "does
/// this parse?" offers it and Tab silently swaps "tasks tagged blocked" for
/// "tasks with an unresolved dependency", at exit 0.
///
/// `-lead` is the other half: the exclusion prefix composes `--lead`, which the
/// grammar refuses as a mistyped flag. That refusal is load-bearing rather than
/// tidiness — it is what lets `argv` tell a filter token from a flag one token at
/// a time.
///
/// Both are asserted against the SHIPPED menu rather than against the helper, so
/// a gate that exists in `candidates/` and is not reached by the wiring fails
/// here.
#[test]
fn a_filter_candidate_the_parser_reads_differently_is_never_offered() {
    let (db, socket) = seeded_filter("filter-round-trip");

    // Precondition: the traps really are in the store, so an empty menu cannot
    // masquerade as the withholding under test.
    let listed = bin_on(&db)
        .args(["--json", "list"])
        .output()
        .expect("list the store back");
    let text = String::from_utf8_lossy(&listed.stdout);
    assert!(
        text.contains("blocked") && text.contains("-lead"),
        "precondition: the store must carry the trap tags, got:\n{text}"
    );

    let included = complete_bash_in(&db, &socket, 2, &["tasqx", "list", "+"]);
    assert!(
        !included.iter().any(|c| c == "+blocked"),
        "`+blocked` is the derived blocked flag, not the tag `blocked` — \
         offering it answers a different question at exit 0. got {included:?}"
    );
    // The exclusion spelling of the same tag is unclaimed and must stay offered,
    // or the gate is refusing by name rather than by what the parser does.
    let excluded = complete_bash_in(&db, &socket, 2, &["tasqx", "list", "-b"]);
    assert!(
        excluded.iter().any(|c| c == "-blocked"),
        "`-blocked` is a plain tag exclusion and must be offered, got {excluded:?}"
    );

    assert!(
        !complete_bash_in(&db, &socket, 2, &["tasqx", "list", "-"])
            .iter()
            .any(|c| c == "--lead"),
        "a tag named `-lead` composes `--lead`, which the grammar refuses"
    );
    // ...and is perfectly includable, because `+-lead` is not flag-shaped.
    assert!(
        complete_bash_in(&db, &socket, 2, &["tasqx", "list", "+-"])
            .iter()
            .any(|c| c == "+-lead"),
        "`+-lead` is a legal include and withholding it is an under-offer"
    );

    let _ = std::fs::remove_dir_all(db.parent().expect("fixture dir"));
}
