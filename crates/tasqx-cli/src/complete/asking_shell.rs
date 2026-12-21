//! Which shell is asking, if one is: what `$TASQX_COMPLETE` names, resolved
//! through clap's own registry.

use std::ffi::OsStr;

use clap_complete::env::Shells;

/// Is the shell asking for candidates PowerShell?
///
/// The one place this module lets a shell's identity change WHAT is offered
/// rather than only how it is written out, and it exists because PowerShell
/// alone among the five mangles a candidate this feature must emit.
///
/// # The measurement
///
/// PowerShell's splatting operator claims a leading `@`, and it claims it even
/// in an argument to a native executable. An unquoted `@word` does not arrive
/// mangled — it VANISHES, and the command runs without it:
///
/// ```text
///   PS> tasqx list @nonsensetoken     -> every task, exit 0
///   PS> tasqx list '@nonsensetoken'   -> unknown filter token, exit 2
/// ```
///
/// So Tab-completing `@blocked` and pressing Enter listed EVERY task at exit 0
/// — the silent-drop class, delivered by the menu. The candidate is emitted in
/// its quoted spelling there instead; `filter_grammar::token_shapes` owns its own
/// prefix filter, so it can match on the bare word and write the quoted one,
/// which an `ArgValueCandidates` could not have done.
///
/// A `@nonsensetoken` probe is the only honest one: the earlier claim that
/// `@working` "reaches the binary intact" was made with `@working` itself, which
/// selects pending|active and therefore returns the same rows on an ordinary
/// store whether the token survives or is dropped. A probe that cannot fail is
/// not a measurement.
///
/// # Why the name is remembered instead of read
///
/// The obvious implementation reads `$COMPLETE_VAR` here, since a candidate
/// provider is a `Fn` clap calls with no context of ours. It returns false every
/// time, and the reason is upstream: `CompleteEnv::try_complete_` calls
/// `std::env::remove_var(self.var)` (`clap_complete-4.6.7/src/env/mod.rs:227`)
/// before it runs the engine, so by the time any provider is invoked the
/// variable is GONE. That was measured, not deduced — the quoting silently did
/// not apply and the menu looked exactly as it had before the fix.
///
/// So `intercept` records the name in [`ASKING_SHELL`] while it still exists,
/// which is also the only place that knows it is a real completion request.
///
/// # Why the comparison is against clap's CANONICAL name
///
/// PowerShell answers to three spellings — `EnvCompleter::is` for it accepts
/// `pwsh`, `powershell` and `powershell_ise`
/// (`clap_complete-4.6.7/src/env/shells.rs:316`) — and `pwsh` is the usual one
/// outside Windows. Comparing the raw value against the string `"powershell"`
/// would therefore have left `pwsh` users with the defect this exists to fix,
/// which is the hand-kept-list shape D30 rules against, in a list of one.
///
/// `intercept` stores what `Shells::builtins()` resolves the value to, so the
/// alias set is clap's and grows with it.
pub(crate) fn shell_is_powershell() -> bool {
    ASKING_SHELL.get().is_some_and(|name| *name == "powershell")
}

/// The shell that asked, as `clap_complete` canonically names it, remembered by
/// `intercept` before `clap_complete` unsets the variable it came from. Unset
/// outside a completion callback.
pub(super) static ASKING_SHELL: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();

/// Does `$TASQX_COMPLETE`'s value name a shell `clap_complete` has a completer
/// for?
///
/// This is the discriminator between "a shell is asking for candidates" and "a
/// human is running a command with a stale variable in the environment", and it
/// replaces an earlier test that asked whether argv contained `--`.
///
/// It is a PARTIAL discriminator and the doc of `complete.rs` says where it stops: a
/// recognised shell name plus a `--` still swallows a real command. This
/// function closes the half that can be closed for free.
///
/// **Why recognisability decides it.** A completion callback is only ever
/// launched by a registration script, and the only thing that emits a
/// registration script is `clap_complete` itself — for a shell it has an
/// `EnvCompleter` for. `TASQX_COMPLETE=nushell tasqx` does not print a script,
/// it errors, so no `nushell` registration has ever existed anywhere and nothing
/// can have invoked us on its behalf. An unrecognised value therefore cannot
/// possibly be a callback. It can only have been exported by hand, left behind
/// by an experiment, or typed by a user trying the shell this project documents
/// as a known gap. Every one of those is somebody running a real command, and a
/// real command must RUN.
///
/// **Why the `--` test it replaces was wrong.** `--` is not a completion marker.
/// It is the documented, POSIX way to pass a value that begins with a dash, and
/// tasqx tells users to reach for it: `tasqx add -- "-leading dash title"`. So
/// the old check classified an ordinary command as a callback and the error arm
/// swallowed it — measured, with a real store: `COMPLETE=nushell tasqx add --
/// "a real task"` printed nothing, exited 0, and never added the task. That is
/// precisely the silent-drop class this codebase hunts, committed by the code
/// whose comment claimed to be preventing it.
///
/// Read out of `Shells::builtins()` — clap's own registry, the same one
/// `CompleteEnv` consults, since `intercept` never calls `.shells()` to
/// override the default. A hand-kept list of shell names here would be the drift
/// shape this repository keeps paying for, and it would drift the day upstream
/// adds a shell.
///
/// `file_stem` mirrors `Shells::completer_for_path`, which strips a directory so
/// that a `$TASQX_COMPLETE` copied from `$SHELL` (`/usr/bin/zsh`) still
/// resolves. The
/// two must agree: a value this function accepted but `try_complete` then
/// rejected would take `intercept`'s late-error arm and exit 0 on a real command —
/// the very bug being fixed, reintroduced one layer down.
pub(super) fn names_a_shell_clap_can_complete(value: &OsStr) -> bool {
    canonical_shell_name(value).is_some()
}

/// What `clap_complete` canonically calls the shell `$TASQX_COMPLETE` names, or
/// `None` if it names none.
///
/// One resolution, two callers, and they must not diverge: this decides whether
/// the process is serving a callback at all
/// ([`names_a_shell_clap_can_complete`]) AND which shell is asking
/// ([`shell_is_powershell`]). A second, hand-written normalisation for the
/// latter is what would let `pwsh` pass the first test and fail the second.
///
/// `file_stem` mirrors `Shells::completer_for_path`, so a value copied from
/// `$SHELL` (`/usr/bin/zsh`) resolves; the alias set beyond that is clap's own
/// (`EnvCompleter::is`), which is why the name is asked of the resolved
/// completer rather than derived from the string.
pub(super) fn canonical_shell_name(value: &OsStr) -> Option<&'static str> {
    let stem = std::path::Path::new(value)
        .file_stem()
        .unwrap_or(value)
        .to_string_lossy()
        .into_owned();
    Shells::builtins().completer(&stem).map(|c| c.name())
}
