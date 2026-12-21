//! Candidates that come from the command tree alone, with no store read.

use super::support::{candidates, complete_bash, BUDGET, GENEROUS, SEP, VAR};
use crate::common;
use std::process::Command;

/// The completion callback parses the words it is given against the same
/// `clap::Command` the argv pre-pass exists for, so it inherits the same
/// problem: `-needs` is filter grammar that looks exactly like a flag.
///
/// This is the test the pre-pass fix exists for, and the numbers in it are
/// MEASURED against a build with the pre-pass removed, not imagined. Without it,
/// completing `-needs` in `list`'s filter position offers `-needsh` and
/// `-needsV`: clap reads the word as an unknown short-flag cluster and helpfully
/// suggests appending the short flags it does know. Those two strings are
/// unusable — neither is a tag exclusion and neither is a flag — so their
/// absence is the assertion, and it is one no other guard in the suite makes,
/// because every existing guard exercises the parse path rather than the
/// completion path.
/// `note`'s pre-pass marks a subverb's name typed as the first word with a
/// control character (D241's CLI). The marker must never reach a candidate,
/// and the completer must answer on every shape of a `note` line.
#[test]
fn the_note_text_marker_never_reaches_a_candidate() {
    for (cursor, words) in [
        (2, &["tasqx", "note", "ed"][..]),
        (2, &["tasqx", "note", "edit"][..]),
        (3, &["tasqx", "note", "edit", ""][..]),
        (3, &["tasqx", "note", "3", "ar"][..]),
        (4, &["tasqx", "note", "3", "archive", ""][..]),
        (3, &["tasqx", "note", "--", "7"][..]),
    ] {
        let out = complete_bash(cursor, words);
        assert_eq!(out.status.code(), Some(0), "{words:?}");
        assert!(out.stderr.is_empty(), "{words:?}: {:?}", out.stderr);
        for c in candidates(&out) {
            assert!(!c.contains('\u{2}'), "{words:?} offered {c:?}");
        }
    }
}

/// Completion follows the parser (D241): a subverb follows a note's id, so the
/// first word after `note` is never offered one, and the word after an id is.
#[test]
fn note_subverbs_are_offered_after_an_id_and_never_first() {
    const SUBVERBS: [&str; 5] = ["edit", "archive", "unarchive", "rm", "promote"];
    let got = |cursor, words: &[&str]| {
        let out = complete_bash(cursor, words);
        assert_eq!(out.status.code(), Some(0), "{words:?}");
        candidates(&out)
    };
    for first in ["", "ed", "pro"] {
        let c = got(2, &["tasqx", "note", first]);
        assert!(
            !c.iter().any(|c| SUBVERBS.contains(&c.as_str())),
            "`note {first}<TAB>` offered a subverb: {c:?}"
        );
    }
    let after_id = got(3, &["tasqx", "note", "7", ""]);
    for s in SUBVERBS {
        assert!(
            after_id.contains(&s.to_string()),
            "{s} missing: {after_id:?}"
        );
    }
    assert!(!after_id.iter().any(|c| c == "--project"), "{after_id:?}");
    assert_eq!(got(3, &["tasqx", "note", "7", "ar"]), vec!["archive"]);
}

#[test]
fn a_filter_token_beginning_with_a_dash_does_not_derail_the_completer() {
    let out = complete_bash(2, &["tasqx", "list", "-needs"]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "the callback must exit 0 mid-filter"
    );
    assert!(
        out.stderr.is_empty(),
        "the callback must never write to stderr, got {:?}",
        String::from_utf8_lossy(&out.stderr)
    );
    for junk in candidates(&out) {
        assert!(
            !junk.starts_with("-needs"),
            "`-needs` was read as a short-flag cluster and grew into {junk:?} — \
             the argv pre-pass is not reaching the completion engine"
        );
    }

    // And the word after it: the engine must still be inside `list`, which it
    // shows by offering `list`'s flags rather than erroring out.
    let after = complete_bash(3, &["tasqx", "list", "-needs", ""]);
    assert_eq!(after.status.code(), Some(0));
    assert!(
        candidates(&after).iter().any(|c| c == "--json"),
        "after a tag exclusion the engine must still be completing `list`, got {:?}",
        candidates(&after)
    );
}

/// Subcommand completion is the free win the whole feature rides on: no value
/// providers are attached yet, and `tasqx lis<TAB>` must already offer `list`.
#[test]
fn a_partial_subcommand_completes_from_claps_own_tree() {
    let out = complete_bash(1, &["tasqx", "lis"]);
    assert!(
        candidates(&out).iter().any(|c| c == "list"),
        "`tasqx lis<TAB>` must offer `list`, got {:?}",
        candidates(&out)
    );
}

/// Eighteen aliases come free from clap's tree, and they behave in a way
/// worth pinning because it is not the obvious one and the docs must not
/// over-promise it.
///
/// `#[command(alias = "…")]` declares a HIDDEN alias, and clap's engine emits
/// those with `hide(true)`, which means they surface only when no VISIBLE
/// candidate matches the partial word. Measured on this tree: `tasqx x<TAB>`
/// offers `x` (nothing visible starts with x), `tasqx ls<TAB>` offers `ls`, and
/// `tasqx mod<TAB>` offers `modify` rather than `mod` — because the canonical
/// name matched first. Every one of those completes to something that runs,
/// which is the property that matters; "every alias is listed" is not true and
/// must not be claimed.
#[test]
fn aliases_complete_when_no_canonical_name_claims_the_prefix() {
    for (typed, want) in [("x", "x"), ("ls", "ls"), ("mod", "modify")] {
        let got = candidates(&complete_bash(1, &["tasqx", typed]));
        assert!(
            got.iter().any(|c| c == want),
            "`tasqx {typed}<TAB>` must offer {want:?}, got {got:?}"
        );
    }
    // The bare prompt lists the canonical surface only — hidden aliases stay
    // hidden while anything visible matches, which is what keeps the first Tab
    // from printing seventy entries.
    let bare = candidates(&complete_bash(1, &["tasqx", ""]));
    assert!(bare.iter().any(|c| c == "list"), "got {bare:?}");
    assert!(
        !bare.iter().any(|c| c == "ls"),
        "the bare prompt must not list hidden aliases, got {bare:?}"
    );
}

/// A closed value set declared to clap is the only thing a completion engine can
/// offer for a flag, and this is the end of that wire: through the real binary,
/// into the real shell protocol.
///
/// The hidden-spelling behaviour in the middle assertion is measured, not
/// assumed. clap's engine filters possible values with a case-SENSITIVE
/// `starts_with`, so `--priority m<TAB>` matches `medium` and `med` but not `M`,
/// and the hidden pair surfaces because nothing visible matched. Every candidate
/// that comes back parses, which is the property that matters; "you always get
/// the canonical letter" is not true and should not be promised.
#[test]
fn closed_value_sets_reach_the_shell() {
    assert_eq!(
        candidates(&complete_bash(4, &["tasqx", "add", "x", "--priority", ""])),
        ["H", "M", "L"],
        "the bare prompt offers the canonical letters only"
    );
    assert_eq!(
        candidates(&complete_bash(
            4,
            &["tasqx", "add", "x", "--priority", "hi"]
        )),
        ["high"],
        "a partial word no canonical letter matches surfaces the long spelling"
    );
    assert_eq!(
        candidates(&complete_bash(
            5,
            &["tasqx", "memory", "search", "q", "--scope", ""]
        )),
        ["all", "docs", "annotations"],
        "the scope vocabulary comes from the engine's MEMORY_SCOPES"
    );
}

/// A `ValueHint` is the only thing that makes a path arg completable: without
/// one, clap's engine takes the `ValueHint::Unknown` arm and offers NOTHING —
/// not a wrong answer, no answer. `command/tests.rs`'s drift guard keeps the hints
/// attached; this proves a hint actually produces filenames through the binary.
#[test]
fn a_path_arg_completes_real_filenames() {
    let dir = std::env::temp_dir().join(format!("tasqx-complete-path-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create the fixture dir");
    std::fs::write(dir.join("report-target.html"), b"").expect("write a file to find");

    let mut c = Command::new(common::tasqx_exe());
    let out = c
        .env(VAR, "bash")
        .env(BUDGET, GENEROUS)
        .env("_CLAP_COMPLETE_INDEX", "3")
        .env("_CLAP_IFS", SEP.to_string())
        // `complete_path` resolves a relative partial word against the working
        // directory clap is handed, which is this process's cwd.
        .current_dir(&dir)
        .args(["--", "tasqx", "docs", "--out", "report-"])
        .output()
        .expect("run the completion callback");

    assert!(
        candidates(&out).iter().any(|c| c == "report-target.html"),
        "`docs --out report-<TAB>` must offer the file, got {:?}",
        candidates(&out)
    );

    let _ = std::fs::remove_dir_all(&dir);
}
