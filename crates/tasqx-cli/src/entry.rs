//! The start of the binary: read argv, run the command, and write its one result.

use std::process::exit;

use clap::error::{ContextKind, ContextValue, ErrorKind};
use serde_json::json;
use tasqx_core::ApiError;

use crate::command::{cli_command, from_matches, Cli, Command};
use crate::dispatch::execute;
use crate::exit::Exit;
use crate::output::{emit, json_line, json_pretty, take_notes, EXIT_AFTER};
use crate::render::{not_kept, san, san_multiline};
use crate::{argv, clock, code_str, complete};

/// Report a clap parse failure and exit.
///
/// `--help` and `--version` arrive here as "errors" and must print normally, so
/// everything falls through to clap unless it is the one case worth taking
/// over: an unknown flag on a filter-taking command. Clap calls that an
/// "unexpected argument" and tips the reader to pass it as a value with `--` —
/// advice that turns a typo into filter text, which is the silent widening of
/// the result set this CLI refuses. `filter/error.rs` already has the right words
/// (name the flag, say a tag exclusion takes one dash, list the tokens that
/// work), so they are borrowed rather than copied and left to drift.
fn exit_on_parse_error(e: &clap::Error, filter_command: bool) -> ! {
    if filter_command && e.kind() == ErrorKind::UnknownArgument {
        if let Some(ContextValue::String(offender)) = e.get(ContextKind::InvalidArg) {
            // #130: `--output` one edit away from `--out` fell straight to the
            // filter-DSL explanation below ("a tag exclusion takes one dash…"),
            // which is correct grammar but the wrong story — the token is not
            // a mistyped filter token, it is a mistyped FLAG NAME. clap has
            // already found the nearest flag this subcommand declares (its
            // `suggestions` feature, the "tip: a similar argument exists");
            // anything with no near flag still falls through.
            if let Some(ContextValue::String(hint)) = e.get(ContextKind::SuggestedArg) {
                let err = ApiError::bad_request(format!(
                    "unknown flag {offender:?} — did you mean \"{hint}\"?"
                ));
                eprintln!("error [{}]: {}", code_str(&err), err.message);
                exit(err.exit_code());
            }
            if let Some(msg) = argv::filter_flag_error(offender) {
                let err = ApiError::bad_request(msg);
                eprintln!("error [{}]: {}", code_str(&err), err.message);
                exit(err.exit_code());
            }
        }
    }
    e.exit()
}

/// Restore the dashes [`argv::prepass`] hid, on whichever positional tail this
/// command spells its filter in.
///
/// A named function and not three lines inside [`run`], for one reason: this is
/// the un-escape half of a PAIR, and the escape half (`argv::FILTER_COMMANDS`)
/// has a guard while this half, inline, had none. `pick` shipped in
/// `FILTER_COMMANDS` and not in the match, so `tasqx pick -api` built the
/// filter string `"\u{1}api"` and the whole suite stayed green. Now
/// `every_filter_command_gets_its_dashes_back` calls THIS function — not a copy
/// of its body — for every name in `FILTER_COMMANDS`.
fn unescape_filter_tail(cli: &mut Cli) {
    if let Some(Command::Modify(modify)) = &mut cli.command {
        // Its first word is an argument of its own, and can be `-tag` too.
        argv::unescape(std::slice::from_mut(&mut modify.r#ref));
    }
    if let Some(tail) = cli.command.as_mut().and_then(Command::filter_tail_mut) {
        argv::unescape(tail);
    }
}

pub fn run() {
    // FIRST, before anything reads argv or writes a byte of stdout. Unless
    // `$TASQX_COMPLETE` is set this is one environment lookup and a return; when it is
    // set, the process serves the shell's Tab press and exits without ever
    // reaching the parse below, the backend, or the dispatcher. The completion
    // words get their own `argv::prepass` inside — see `complete::prepassed` for
    // why it cannot simply reuse the one on the next line.
    complete::intercept();

    // SECOND, and still before argv is parsed or any store is opened: a
    // `TASQX_NOW` nobody can read is fatal for every command, not only for the
    // ones that ask what time it is. `add` used to write its row — the ENGINE
    // stamps and commits it — and exit 2 afterwards while rendering, and
    // `about`, `docs`, `completions` and `daemon` never noticed the broken
    // environment at all.
    clock::validate();

    // Not `Cli::parse()`: filter tokens like `-needs` must reach the grammar,
    // and the only way to keep that from disarming clap's flag handling is to
    // hide the dash before clap looks. See `argv`.
    // Not `Cli::try_parse_from`: that builds straight off `Cli::command()`,
    // whose subcommands still carry clap's hyphen-joined `-V` display names
    // (#228.7). `cli_command()` is the same command tree with those flattened
    // to `tasqx` first. The pre-pass reads a clone of it: constructing the
    // tree is the dearer half of clap's start-up, and cloning it is not (D274).
    let command = cli_command();
    let pre = argv::prepass_with(command.clone(), std::env::args_os());
    let mut cli = match command
        .try_get_matches_from(pre.argv)
        .and_then(|m| from_matches(&m))
    {
        Ok(cli) => cli,
        Err(e) => exit_on_parse_error(&e, pre.filter_command),
    };
    // Put the dashes back, in ONE place, before any filter value is read.
    unescape_filter_tail(&mut cli);

    // Read before `cli` is moved into `execute`, which consumes it by value.
    let json = cli.json;
    let clean = cleaner(&cli);

    // THE terminal. Every command reaches exactly this point, whether it was
    // dispatched early or fell through to the bottom match, which is what makes
    // "honours --json unless declared otherwise" a property of the code shape
    // rather than a promise five call sites have to keep independently.
    match execute(cli) {
        Exit::SelfFramed => {
            let code = EXIT_AFTER.with(std::cell::Cell::get);
            if code != 0 {
                exit(code);
            }
        }
        Exit::Out(Ok((result, render))) => {
            if json {
                emit(&format!("{}\n", json_pretty(&result)));
            } else {
                emit(&render);
            }
            let notes = take_notes();
            if !json {
                for note in notes {
                    eprintln!("{note}");
                }
            }
            let code = EXIT_AFTER.with(std::cell::Cell::get);
            if code != 0 {
                exit(code);
            }
        }
        Exit::Out(Err(e)) => {
            tell(&e, json, clean);
            exit(e.exit_code());
        }
    }
}

/// How the message of a failed command is cleaned for a person. A refusal of
/// `undo` or `redo` is one line that quotes names and titles, so a line break in it is
/// never ours. Other errors have lines on purpose.
fn cleaner(cli: &Cli) -> fn(&str) -> String {
    match &cli.command {
        Some(Command::Undo(_) | Command::Redo) => san,
        _ => san_multiline,
    }
}

fn tell(e: &ApiError, json: bool, clean: fn(&str) -> String) {
    // `--json` was honoured on the success arm only (#194): every
    // other command's error path printed English to stderr and left
    // stdout empty, so `tasqx --json show 999 | jq` failed with a jq
    // parse error instead of a diagnosable object, and the structured
    // `data` block naming the offending argument — present on the
    // identical failure through `tasqx api` — was unreachable from
    // the CLI at all. This mirrors that same envelope shape on
    // stdout, keeps the human line on stderr only when `--json` is
    // absent (a JSON body under a JSON body would be the API's
    // problem restated), and leaves the exit code exactly as before.
    if json {
        let body = tasqx_core::error::ErrorBody::from(e);
        let answer = json!({ "ok": false, "error": body });
        emit(&format!("{}\n", json_line(&answer)));
    } else {
        complain_as(e, clean);
    }
}

/// An error for a person: its words, and any rows that go under them. Both can
/// hold a title or a name from the store, so an escape in one stops here.
pub(crate) fn complain(e: &ApiError) {
    complain_as(e, san_multiline);
}

fn complain_as(e: &ApiError, clean: fn(&str) -> String) {
    let said = format!("{}{}", e.message, not_kept(e));
    eprintln!("error [{}]: {}", code_str(e), clean(&said));
}

#[cfg(test)]
mod tests;
