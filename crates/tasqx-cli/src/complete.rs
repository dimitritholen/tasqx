//! Shell completion: the `$TASQX_COMPLETE` callback path.
//!
//! The shell calls back into this binary on every Tab press. [`intercept`] is
//! the first statement of [`crate::run`], ahead of the argv pre-pass, so that a
//! completion request never reaches the dispatcher, never opens the ordinary
//! read-write store, and never runs a command. Without `$TASQX_COMPLETE` set it
//! is one environment lookup and a return, which is what keeps every real
//! invocation byte-identical to a build without this module.
//!
//! # Failure policy: D33 is INVERTED here, deliberately
//!
//! On this path, **every** failure produces zero candidates, exit 0, and nothing
//! on stderr. A missing store, an unreachable daemon, a locked database, a
//! lookup that blows its time budget — all of them are silence.
//!
//! "On this path" is load-bearing and is not a figure of speech. The silence
//! applies once we know a shell is asking; deciding *that* is
//! [`names_a_shell_clap_can_complete`], and getting it wrong costs a real
//! command. An unrecognised `$TASQX_COMPLETE` is explicitly NOT in the list
//! above: it cannot be a callback, so it is an ordinary run and it executes
//! normally. What that check does *not* buy is the section below headed *The
//! residual hazard*: a silent drop this module makes improbable and cannot
//! remove. Read it before concluding that the silent-drop class is closed here.
//!
//! That is the exact opposite of the rule the rest of this codebase is built on.
//! D33 says a value that changes nothing must not answer `ok`, and the
//! silent-drop class — a command that quietly does less than it was asked and
//! reports success — is the recurring defect this project names and hunts. Nine
//! instances of it have been fixed here. So a reader arriving at this file with
//! that history in mind will read the silence as the tenth, and "fix" it.
//!
//! It is not the tenth, and the reason is the medium rather than the code.
//! This path does not run when a user asks for something; it runs when a user
//! presses Tab in the middle of typing. At that moment the terminal is drawing a
//! command line, and:
//!
//!  * **stderr corrupts it.** Anything written while the shell is composing
//!    completions lands in the middle of the line the user is looking at. The
//!    shell does not redraw it. The user is left with a mangled prompt and a
//!    half-typed command, and the "error" they were shown is that their store
//!    happens to be locked by another process.
//!  * **a non-zero exit makes the shell beep** — or unset `COMPREPLY`, or print
//!    its own diagnostic — at somebody who was only typing. The bash
//!    registration `clap_complete` emits does `if [[ $? != 0 ]]; then unset
//!    COMPREPLY; fi`, so a non-zero exit is already indistinguishable from "no
//!    candidates" to the shell; all the error achieves is the noise.
//!  * **there is nothing to report anyway.** The user did not ask a question, so
//!    there is no answer being withheld. Offering no candidates is a complete and
//!    honest response to "what could come next here": we do not know.
//!
//! So the inversion is scoped precisely to this path and to nothing else. The
//! `completions` verb, which a human runs deliberately, is an ordinary command
//! and reports its errors loudly with a non-zero exit like every other verb.
//! Everything reached through [`crate::run`]'s normal route keeps D33 intact —
//! `tests/completion/activation.rs` asserts that an unknown flag is still a stderr message
//! and a non-zero exit, so the silence cannot leak sideways unnoticed.
//!
//! # How a value ever reaches a candidate
//!
//! Everything above is structure — subcommands, flags, closed value sets — and
//! needs no store. The half that does is [`lookup`], and it is the only way any
//! provider in `complete/candidates/` may reach the user's data. It prefers a
//! reachable daemon, falls back to a strictly read-only open that cannot create
//! or migrate anything, runs the whole thing inside `LOOKUP_BUDGET`, catches
//! panics, and answers `None` for every one of those failures. `$``NO_LOOKUP_VAR`
//! turns it off entirely for anyone who does not want a shell reading a database
//! on a keystroke.
//!
//! # What was verified against `clap_complete` 4.6.7 before building on it
//!
//! Two upstream facts this module depends on, checked in the vendored source
//! rather than assumed, because the dependency is pinned against exactly the
//! kind of change that would invalidate them:
//!
//!  * `CompleteEnv::try_complete(args, current_dir)` takes CALLER-SUPPLIED args
//!    (`env/mod.rs`); only `complete()` reads `std::env::args_os()` itself. That
//!    is what makes the pre-pass fix below possible at all.
//!  * `try_complete_` removes `args[0]` as the completer path, then drains
//!    everything up to and including the first `--`, and selects the
//!    registration branch by what remains being EMPTY. So the pre-pass must be
//!    applied to the tail after `--` and nowhere else — see [`prepassed`].
//!
//! `complete()` itself is unusable here: it ends in `Error::exit`, which prints
//! a clap error to stderr and exits non-zero for, among other things, a
//! `$TASQX_COMPLETE` naming a shell it has no completer for. That is the policy
//! above violated by the convenience wrapper, so [`intercept`] uses
//! `try_complete`.
//!
//! # The residual hazard: a RECOGNISED `$TASQX_COMPLETE` and a real command
//!
//! [`names_a_shell_clap_can_complete`] closes the *unrecognised* half of this
//! and nothing more. Once the variable names a shell clap does have a completer
//! for, the process is handed to `try_complete_` and what happens next is
//! decided by `clap_complete`'s protocol rather than by anything this module
//! chooses. There are two outcomes and neither runs the command. Both were
//! measured against the built binary, not reasoned about:
//!
//!  * **No `--` anywhere — the registration script, on stdout, exit 0.**
//!    `TASQX_COMPLETE=zsh tasqx done 1` prints `#compdef tasqx` and a page of
//!    zsh instead of closing task 1. This follows from the third fact above:
//!    `try_complete_` drains argv through the first `--` and "what is left is
//!    empty" is *the* signal it uses to mean "emit the registration", so with no
//!    `--` everything drains and that branch is taken whatever the words were.
//!    It is also the activation call itself (`source <(TASQX_COMPLETE=zsh
//!    tasqx)`), so it cannot be removed without removing the feature. It is at
//!    least LOUD: a page of shell script on stdout is not mistakable for a
//!    command that ran.
//!  * **A `--` present — nothing at all, exit 0, and the command is DROPPED.**
//!    `TASQX_COMPLETE=bash tasqx add -- "a real task"` writes zero bytes to
//!    stdout, zero bytes to stderr, exits 0, and does not add the task. Here
//!    `try_complete_` takes `shell.write_complete` instead, the engine completes
//!    the word `a real task` in `add`'s title position, finds no candidates, and
//!    prints the empty list. Nothing distinguishes that from a command that
//!    succeeded quietly.
//!
//! The second one is a silent drop — the class this codebase hunts — sitting in
//! the file whose whole argument is that it is not committing one. It is named
//! here rather than argued away, because the previous version of this section
//! described only the first case, called it "the one accepted edge", and
//! justified it as "LOUD"; both claims were false of the `--` spelling, and a
//! doc asserting a property the code lacks is the same defect shape as the bug
//! it was written to explain.
//!
//! ## Why there is no stronger discriminator
//!
//! The obvious repair is to demand more evidence that a shell is really asking —
//! `_CLAP_COMPLETE_INDEX` is the natural candidate, since it carries the cursor
//! position and no human exports it. It cannot be required, because only three
//! of the five registrations set it. Measured in
//! `clap_complete-4.6.7/src/env/shells.rs`: bash (`:33`, `:46`), elvish (`:163`)
//! and zsh (`:425`, `:430`) pass it and read it back (`:79`, `:180`, `:474`),
//! while fish (`:231`) and PowerShell (`:381`) compute `index = args.len() - 1`
//! from the words themselves and never set the variable at all. Confirmed
//! against the binary: `TASQX_COMPLETE=fish tasqx -- tasqx lis` completes with
//! no `_CLAP_COMPLETE_INDEX` in the environment, and so does the PowerShell
//! spelling. Requiring it would silently kill completion in two of the five
//! shells this feature ships for — trading a rare dropped command for a
//! permanently dead feature on macOS's fish users and on Windows.
//!
//! Nor can `--` be used the other way round. It is the documented POSIX way to
//! pass a leading-dash value and tasqx tells users to reach for it; treating its
//! presence as proof of a callback is the *previous* bug, fixed in
//! [`names_a_shell_clap_can_complete`], and reinstating it here would swallow
//! `tasqx add -- "-leading dash"` for everyone rather than for the few.
//!
//! ## What the variable name buys, and what it does not
//!
//! So the mitigation is the variable, and it is a mitigation only. The
//! completion protocol is activated by `$TASQX_COMPLETE` and not by
//! `clap_complete`'s default `$COMPLETE` (see [`COMPLETE_VAR`]). `COMPLETE` is a
//! generic name that another tool, a dotfile, or a half-run activation line can
//! plausibly leave in the environment; the spec's own PowerShell activation line
//! sets it and unsets it in a single statement, so an interrupted paste or a
//! profile that errors between the two leaves it set for the rest of the
//! session. `TASQX_COMPLETE` is a name nothing else has a reason to write, which
//! makes the hazardous state improbable.
//!
//! Improbable is not impossible, and this module claims nothing more. A user who
//! sets `TASQX_COMPLETE` by hand, or whose activation line dies between its two
//! statements, still loses the next `tasqx … -- …` silently. The divergence from
//! clap's convention costs users nothing because tasqx prints its own activation
//! lines (`tasqx completions <shell>`); they paste what tasqx tells them to
//! paste and never type the variable name.

pub(crate) mod activation;
mod asking_shell;
pub(crate) mod candidates;
mod escaped_word;
mod guarded;
mod store_lookup;
#[cfg(test)]
mod tests;

use std::ffi::OsString;

use clap::CommandFactory;
use clap_complete::CompleteEnv;

use crate::Cli;

use asking_shell::{canonical_shell_name, names_a_shell_clap_can_complete, ASKING_SHELL};
use escaped_word::prepassed;
#[cfg(test)]
use escaped_word::restores_the_escaped_dash;

pub(crate) use asking_shell::shell_is_powershell;
pub(crate) use escaped_word::{escaped_word_completer, escaped_word_completer_at};
pub(crate) use store_lookup::lookup;

/// The environment variable that turns this path on.
///
/// Named here and handed to `CompleteEnv::var` rather than relying on its
/// default, so the cheap guard at the top of [`intercept`] and the machinery it
/// guards can never disagree about which variable they are reading.
///
/// **Deliberately not `clap_complete`'s default `COMPLETE`.** That default is
/// what makes the residual hazard in this module's documentation reachable: any
/// `tasqx … -- …` run with a recognised shell name in the variable is swallowed,
/// silently, exit 0. `COMPLETE` is generic enough that a stale export is a real
/// scenario — the PowerShell activation line sets it and removes it in one
/// statement, so an interrupted paste leaves it set for the session, and any
/// other clap-based tool activated in the same profile writes the same name.
/// `TASQX_COMPLETE` is a name nothing else has cause to set, which is the whole
/// of the mitigation: it makes the hazardous state improbable, not impossible.
///
/// The divergence from clap's documented convention is free here because tasqx
/// generates its own activation lines rather than asking users to remember one.
/// Nothing a user types contains this string.
const COMPLETE_VAR: &str = "TASQX_COMPLETE";

/// Serve a completion request and exit, or return so the ordinary run proceeds.
///
/// Must stay the FIRST statement of [`crate::run`]. Two reasons, and only the
/// second is obvious: `clap_complete` warns that stdout must not be written to
/// before it runs, and — the one that matters more here — this has to happen
/// before [`crate::argv::prepass`] so the completion words get their own
/// pre-pass rather than the command line's.
pub(crate) fn intercept() {
    // The whole cost of this feature on every ordinary `tasqx` invocation. It
    // is not merely an optimisation: returning here means argv is never even
    // collected on the command path, so "behaves exactly as before without
    // $TASQX_COMPLETE" is a property of the control flow rather than of the code
    // downstream being careful.
    let Some(shell) = std::env::var_os(COMPLETE_VAR) else {
        return;
    };

    // An unrecognised value is not a completion request, and this is the whole
    // discriminator. See [`names_a_shell_clap_can_complete`] for why that
    // implication holds; the consequence is that we return and the ordinary
    // command RUNS, exactly as it would with the variable unset.
    if !names_a_shell_clap_can_complete(&shell) {
        return;
    }

    // Recorded HERE, and it cannot be done later: `try_complete_` unsets the
    // variable before it runs the engine, so a provider asking for it finds
    // nothing. See [`shell_is_powershell`], the one candidate decision that
    // depends on which shell is asking.
    if let Some(canonical) = canonical_shell_name(&shell) {
        let _ = ASKING_SHELL.set(canonical);
    }

    let raw: Vec<OsString> = std::env::args_os().collect();
    let cwd = std::env::current_dir().ok();
    let (words, on_note_subverb) = prepassed(raw);
    // On a note's subverb slot `--project` is hidden: no subverb takes it.
    let factory = move || {
        let cmd = Cli::command();
        match on_note_subverb {
            true => cmd.mut_subcommand("note", |n| n.mut_arg("project", |a| a.hide(true))),
            false => cmd,
        }
    };
    let result = CompleteEnv::with_factory(factory)
        .var(COMPLETE_VAR)
        // Explicit rather than left to `get_bin_name().or(get_name())`. Both
        // fallbacks happen to yield "tasqx" today, but which one fires depends
        // on whether clap has run its bin-name pass, and the string this
        // produces is what the shell registers `complete -F ... <bin>` against.
        // A registration bound to the wrong name completes nothing, silently.
        .bin("tasqx")
        .try_complete(words, cwd.as_deref());

    match result {
        // Candidates (or a registration script) were written. Exiting here is
        // what keeps the completion path from ever reaching the dispatcher.
        Ok(true) => std::process::exit(0),
        // `$TASQX_COMPLETE` unset, empty, or "0". Unreachable in practice: the guard
        // above already returned for all three (none of them names a shell), so
        // this arm agrees with it rather than second-guessing it.
        Ok(false) => {}
        // The shell IS one clap completes, so this is a genuine completion run
        // that failed late — `try_complete_` has passed its shell lookup and the
        // only remaining faults are I/O errors writing the candidates or the
        // registration to stdout. The failure policy above applies in full:
        // nothing on stderr, exit 0. Falling through instead would hand the
        // dispatcher a completion argv (`tasqx -- tasqx list -ne`) and run it as
        // a command, which is the worse of the two failures by a distance.
        Err(_) => std::process::exit(0),
    }
}
