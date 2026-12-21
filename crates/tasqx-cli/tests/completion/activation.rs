//! Which values of `$TASQX_COMPLETE` make a command a callback, and which leave
//! it a command.

use super::support::{bin_on, candidates, temp_db, BUDGET, GENEROUS, SEP, SHELLS, VAR};
use crate::common;
use crate::common::bin_isolated as bin;
use std::process::Command;

/// A `$TASQX_COMPLETE` naming a shell clap has no completer for must let the
/// command
/// RUN. It is not a callback and cannot be one.
///
/// This test previously asserted the opposite, and the opposite was a bug. The
/// discriminator used to be "argv contains `--`", but `--` is the documented way
/// to pass a leading-dash value (`tasqx add -- "-not a flag"`), so an ordinary
/// command was classified as a callback and the error arm swallowed it. Measured
/// against a real store before the fix: `COMPLETE=nushell tasqx add -- "a real
/// task"` printed nothing, exited 0, and **the task was never added** — while the
/// comment above that arm claimed to be protecting against exactly this.
///
/// `nushell` is not a strawman. `complete.rs`'s design doc names it as a known
/// gap, so a user who reads the docs and tries it anyway is the expected way to
/// arrive here, and losing their writes is the expected cost.
///
/// The assertion is on the STORE, not on stdout: a command that printed its
/// usual line but wrote nothing would be the same defect wearing a disguise.
#[test]
fn an_unrecognised_shell_name_lets_the_command_run() {
    let db = temp_db("unrecognised");

    let added = bin_on(&db)
        .env(VAR, "nushell")
        .env(BUDGET, GENEROUS)
        .args(["add", "--", "a real task"])
        .output()
        .expect("run add with an unsupported TASQX_COMPLETE");

    assert!(
        added.status.success(),
        "an unrecognised $TASQX_COMPLETE must not stop the command, got {:?} stderr {:?}",
        added.status.code(),
        String::from_utf8_lossy(&added.stderr)
    );

    let listed = bin_on(&db)
        .arg("list")
        .output()
        .expect("list the store back");
    let text = String::from_utf8_lossy(&listed.stdout);
    assert!(
        text.contains("a real task"),
        "the task must actually be in the store; an unrecognised $TASQX_COMPLETE \
         swallowed the write. got:\n{text}"
    );

    let _ = std::fs::remove_dir_all(db.parent().expect("fixture dir"));
}

/// The same property for a READ command, and for the spelling that carries no
/// `--` at all — the two halves of the old heuristic, so neither can come back.
///
/// A read is worth its own case because its failure is quieter than a write's:
/// `list` swallowed into exit 0 prints nothing, which is indistinguishable from
/// an empty store to anyone not looking at the store.
#[test]
fn an_unrecognised_shell_name_does_not_suppress_a_read_either() {
    let db = temp_db("unrecognised-read");
    let seed = bin_on(&db)
        .args(["add", "seeded task"])
        .output()
        .expect("seed the store");
    assert!(seed.status.success());

    for args in [&["list"][..], &["list", "--", "@working"][..]] {
        let out = bin_on(&db)
            .env(VAR, "nushell")
            .env(BUDGET, GENEROUS)
            .args(args)
            .output()
            .expect("run a read with an unsupported TASQX_COMPLETE");
        assert!(out.status.success(), "`{args:?}` must still run");
        assert!(
            String::from_utf8_lossy(&out.stdout).contains("seeded task"),
            "`{args:?}` produced no output under an unrecognised $TASQX_COMPLETE"
        );
    }

    let _ = std::fs::remove_dir_all(db.parent().expect("fixture dir"));
}

/// The discriminator is read out of `Shells::builtins()`, so every name clap
/// recognises must still be treated as a callback rather than falling through to
/// the dispatcher. This is the other side of the test above: widening "let it
/// run" until it swallowed the real callbacks would trade one bug for its mirror.
///
/// `TASQX_COMPLETE=<shell>` with a `--` and words is the callback protocol, and
/// the
/// proof it was served is that candidates come back rather than the command's own
/// output.
#[test]
fn every_recognised_shell_is_still_served_as_a_callback() {
    for shell in SHELLS {
        let out = Command::new(common::tasqx_exe())
            .env(VAR, shell)
            .env(BUDGET, GENEROUS)
            .env("_CLAP_COMPLETE_INDEX", "1")
            .args(["--", "tasqx", "lis"])
            .output()
            .unwrap_or_else(|e| panic!("run the {shell} callback: {e}"));

        assert_eq!(
            out.status.code(),
            Some(0),
            "the {shell} callback must exit 0"
        );
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(
            text.contains("list"),
            "the {shell} callback must have been served candidates, not run a \
             command; got:\n{text}"
        );
    }
}

/// `clap_complete`'s default variable is NOT ours: `COMPLETE=bash` must leave
/// the binary completely alone.
///
/// This is the mitigation for the residual hazard, asserted rather than
/// described. A recognised shell name in the ACTIVE variable plus a `--` in argv
/// swallows a real command — see the test below and `complete.rs`'s module doc —
/// and nothing in `clap_complete`'s protocol lets that be told apart from a
/// genuine callback. What can be changed is how easily the environment reaches
/// that state, and the answer is the variable's name: `COMPLETE` is generic
/// enough that a half-run activation line, another clap-based tool's profile
/// entry, or an old export leaves it set, while `TASQX_COMPLETE` is a name
/// nothing else writes.
///
/// The spec's own PowerShell activation line is the concrete way it used to
/// happen: `$env:COMPLETE = "powershell"; tasqx | Out-String | Invoke-Expression;
/// Remove-Item Env:\COMPLETE` sets and clears in one statement, so an
/// interrupted paste — or a profile that throws between the two — left every
/// later `tasqx … -- …` silently dropped for the rest of the session.
///
/// Dropping `CompleteEnv::var` restores exactly that, so the assertion is on the
/// STORE: the write must land.
#[test]
fn the_generic_variable_is_not_ours() {
    let db = temp_db("generic-var");

    let added = bin_on(&db)
        .env("COMPLETE", "bash")
        .args(["add", "--", "a real task"])
        .output()
        .expect("run add with clap's default COMPLETE set");
    assert!(
        added.status.success(),
        "COMPLETE=bash must not stop the command, got {:?} stderr {:?}",
        added.status.code(),
        String::from_utf8_lossy(&added.stderr)
    );

    let listed = bin_on(&db)
        .arg("list")
        .output()
        .expect("list the store back");
    let text = String::from_utf8_lossy(&listed.stdout);
    assert!(
        text.contains("a real task"),
        "clap's default $COMPLETE reached `intercept` and swallowed the write; \
         `CompleteEnv::var` is what keeps it from mattering. got:\n{text}"
    );

    let _ = std::fs::remove_dir_all(db.parent().expect("fixture dir"));
}

/// The residual hazard, PINNED as observed rather than claimed absent: a
/// recognised shell name in `$TASQX_COMPLETE` plus a `--` drops a real command,
/// silently, exit 0.
///
/// This test asserts a defect on purpose, and that needs its reason attached.
/// `complete.rs`'s module doc states the behaviour as the residual hazard the
/// variable rename reduces and does not remove; a doc claim with no guard under
/// it is precisely what went wrong here before. The previous version of that
/// section called the no-`--` case "the one accepted edge" and described it as
/// LOUD, while this spelling was silent and nothing was measuring it. So the
/// claim and the code are tied together: if a future clap, or a future
/// discriminator, makes this command run, this test fails and sends whoever
/// fixed it to the paragraph that must stop saying it is broken.
///
/// The assertions are the three observable facts (nothing on stdout, nothing on
/// stderr, exit 0) plus the one that hurts (the task is absent), so the pin
/// records the full shape of what a user loses rather than just the exit code.
#[test]
fn a_recognised_shell_name_with_a_separator_still_drops_the_command() {
    let db = temp_db("residual-hazard");

    let out = bin_on(&db)
        .env(VAR, "bash")
        .env(BUDGET, GENEROUS)
        .args(["add", "--", "a real task"])
        .output()
        .expect("run add with a recognised shell in the completion variable");

    assert_eq!(out.status.code(), Some(0), "the drop is silent, exit 0");
    assert!(
        out.stdout.is_empty() && out.stderr.is_empty(),
        "the drop writes nothing at all, which is what makes it silent; got \
         stdout {:?} stderr {:?}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );

    let listed = bin_on(&db)
        .arg("list")
        .output()
        .expect("list the store back");
    assert!(
        !String::from_utf8_lossy(&listed.stdout).contains("a real task"),
        "the task was added, so the hazard `complete.rs` documents no longer \
         exists — update that section rather than deleting this test"
    );

    let _ = std::fs::remove_dir_all(db.parent().expect("fixture dir"));
}

/// `$SHELL`-shaped values resolve too: `Shells::completer_for_path` takes the
/// `file_stem`, so `/usr/bin/zsh` is `zsh`. Our discriminator must agree with it
/// exactly — a value we accepted but clap then rejected would take the late-error
/// arm and exit 0 on a real command, which is the fixed bug one layer down.
#[test]
fn a_shell_path_is_recognised_the_way_clap_recognises_it() {
    let out = Command::new(common::tasqx_exe())
        .env(VAR, "/usr/bin/bash")
        .env(BUDGET, GENEROUS)
        .env("_CLAP_COMPLETE_INDEX", "1")
        .env("_CLAP_IFS", SEP.to_string())
        .args(["--", "tasqx", "lis"])
        .output()
        .expect("run the callback with a $SHELL-shaped TASQX_COMPLETE");
    assert_eq!(out.status.code(), Some(0));
    assert!(
        candidates(&out).iter().any(|c| c == "list"),
        "a path-shaped $TASQX_COMPLETE must resolve to its shell, got {:?}",
        candidates(&out)
    );
}

/// The whole feature is a no-op without the variable, and that is a property of
/// the entry point of EVERY command — `intercept()` runs before the argv
/// pre-pass, so a mistake here breaks the tool rather than the feature.
#[test]
fn without_the_variable_the_binary_behaves_exactly_as_before() {
    let version = bin().arg("--version").output().expect("run --version");
    assert!(version.status.success());
    let text = String::from_utf8_lossy(&version.stdout);
    assert!(text.contains("tasqx"), "got {text:?}");

    // A filter command with a leading-dash token: the pre-pass still runs on the
    // ordinary path, unchanged, and `intercept()` returned without touching it.
    let db = std::env::temp_dir().join(format!("tasqx-complete-off-{}.db", std::process::id()));
    let _ = std::fs::remove_file(&db);
    let listed = bin()
        .env("TASQX_DB", &db)
        .args(["list", "-needs"])
        .output()
        .expect("run list with a tag exclusion");
    assert!(
        listed.status.success(),
        "`list -needs` must still parse, got stderr {:?}",
        String::from_utf8_lossy(&listed.stderr)
    );

    // And an ordinary parse error is still a parse error, on stderr, non-zero:
    // the silence policy belongs to the callback path and must not have leaked
    // onto the command path.
    let bad = bin()
        .env("TASQX_DB", &db)
        .args(["list", "--bogus"])
        .output()
        .expect("run list with an unknown flag");
    assert!(!bad.status.success(), "an unknown flag must still fail");
    assert!(
        !bad.stderr.is_empty(),
        "an unknown flag must still be reported on stderr"
    );

    let _ = std::fs::remove_file(&db);
}
