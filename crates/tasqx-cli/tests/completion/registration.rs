//! The script a shell is given to register the completer, and the `completions`
//! verb that prints the line which loads it.

use super::support::{BUDGET, GENEROUS, SHELLS, VAR};
use crate::common;
use crate::common::bin_isolated as bin;
use std::process::Command;

/// `TASQX_COMPLETE=<shell> tasqx` with no further words must print a
/// registration
/// script naming the binary — that script is the entire integration, and if it
/// comes back empty or errors, completion is dead in that shell with no other
/// symptom.
#[test]
fn every_supported_shell_emits_a_registration_naming_the_binary() {
    for shell in SHELLS {
        let out = Command::new(common::tasqx_exe())
            .env(VAR, shell)
            .env(BUDGET, GENEROUS)
            .output()
            .unwrap_or_else(|e| panic!("run the binary with TASQX_COMPLETE={shell}: {e}"));

        assert!(
            out.status.success(),
            "TASQX_COMPLETE={shell} must exit 0, got {:?} with stderr {:?}",
            out.status.code(),
            String::from_utf8_lossy(&out.stderr)
        );
        let script = String::from_utf8_lossy(&out.stdout);
        assert!(
            !script.trim().is_empty(),
            "TASQX_COMPLETE={shell} produced no registration script"
        );
        assert!(
            script.contains("tasqx"),
            "the {shell} registration must name the binary it completes, got:\n{script}"
        );
        // The registration exists to make the shell call BACK into the binary
        // with the variable set; a script that never mentions it is a script
        // that registers nothing.
        assert!(
            script.contains(VAR),
            "the {shell} registration must set ${VAR} on the callback, got:\n{script}"
        );
        // The callback path is silent by policy (see `complete.rs`), and that
        // includes the registration branch: anything on stderr here lands in
        // the user's shell startup output.
        assert!(
            out.stderr.is_empty(),
            "TASQX_COMPLETE={shell} wrote to stderr: {:?}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

// ---- the `completions` verb, through the real binary -----------------------
//
// Everything below drives `crates/tasqx-cli/src/complete/activation.rs` as a
// user would: the exact bytes on stdout and the exit code a script branches on.

/// `tasqx completions <args…>`, run through the real binary.
fn completions(args: &[&str]) -> std::process::Output {
    let mut cmd = bin();
    cmd.arg("completions");
    cmd.args(args);
    cmd.output().expect("run tasqx completions")
}

/// The default mode: one line on stdout, exit 0, nothing on stderr — the shape
/// `tasqx completions bash >> ~/.bashrc` depends on.
///
/// The line is asserted to name `$TASQX_COMPLETE` rather than clap's generic
/// `COMPLETE`, because a line carrying the wrong variable looks correct, is what
/// every clap tutorial shows, and activates nothing at all: `intercept` reads
/// `TASQX_COMPLETE` and returns immediately for anything else. The user would
/// paste it, restart their shell, press Tab, and get nothing, with no error
/// anywhere.
#[test]
fn printing_an_activation_line_is_one_line_on_stdout_at_exit_zero() {
    for shell in SHELLS {
        let out = completions(&[shell]);
        assert!(
            out.status.success(),
            "`completions {shell}` must exit 0, got {:?} stderr {:?}",
            out.status.code(),
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            out.stderr.is_empty(),
            "`completions {shell}` wrote to stderr: {:?}",
            String::from_utf8_lossy(&out.stderr)
        );
        let text = String::from_utf8_lossy(&out.stdout);
        assert_eq!(
            text.lines().count(),
            1,
            "the printed form is redirected into a startup file, so it must be \
             the activation line and nothing else; got {text:?}"
        );
        assert!(
            text.contains(VAR) && text.contains("tasqx") && text.contains(shell),
            "the {shell} line must set ${VAR}, run tasqx, and name its own \
             shell; got {text:?}"
        );
    }
}

/// A shell tasqx cannot complete exits 2, writes nothing to stdout — where a
/// `>> ~/.bashrc` would carry it into a startup file — and names the shells
/// that would have worked.
#[test]
fn an_unsupported_shell_exits_two_and_names_the_supported_set() {
    for spelling in ["cmd", "cmd.exe", "ksh"] {
        let out = completions(&[spelling]);
        assert_eq!(
            out.status.code(),
            Some(2),
            "`completions {spelling}` must be a usage error"
        );
        assert!(
            out.stdout.is_empty(),
            "nothing may reach stdout on a refusal: {:?}",
            String::from_utf8_lossy(&out.stdout)
        );
        let err = String::from_utf8_lossy(&out.stderr);
        for shell in SHELLS {
            assert!(
                err.contains(shell),
                "the refusal must name {shell}; got {err:?}"
            );
        }
    }
}
