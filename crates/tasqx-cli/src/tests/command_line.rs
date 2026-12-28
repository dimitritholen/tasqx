//! What a command line parses to.

use clap::Parser;

use crate::command::{Add, Cancel, Cli, Command, Docs, Modify};
use crate::docs::cmddoc;
use crate::introspect::parse_argv;
use crate::tests::add_of;
use crate::CLEARABLE;

#[test]
fn command_declarations_do_not_execute_or_render() {
    let mut source = std::fs::read_to_string("src/command.rs").expect("read command.rs");
    let children = std::fs::read_dir("src/command").expect("read src/command");
    let children = children.map(|e| e.expect("read a folder entry").path());
    let before = source.len();
    for path in children.filter(|p| p.is_file()) {
        source += &std::fs::read_to_string(path).expect("read a file of src/command");
    }
    assert!(
        source.len() > before,
        "the walk found no file in src/command"
    );
    for forbidden in [
        "tasqx_core::Engine",
        "tasqx_core::dispatch",
        "std::process::Command",
        "crate::render",
        "super::render",
    ] {
        assert!(
            !source.contains(forbidden),
            "command declarations must not depend on `{forbidden}`"
        );
    }
}

// ---- the reference examples parse ---------------------------------------

/// Shell-style tokenizer for the reference examples: whitespace splits,
/// quoted runs stay together, and anything from a redirection operator on
/// is dropped because a shell never hands it to the program.
///
/// Both halves matter. Without quote handling `--desc "Day job"` would
/// arrive as three arguments and clap would reject a perfectly good
/// example; without dropping the redirection, `tasqx api <<< '{…}'` would
/// look like `api` with a stray `<<<` positional, when in argv terms it is
/// simply `tasqx api` reading stdin.
fn shell_split(cmd: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut started = false;
    for c in cmd.chars() {
        match c {
            '"' | '\'' if quote.is_none() => {
                quote = Some(c);
                started = true;
            }
            c if Some(c) == quote => {
                quote = None;
                started = true;
            }
            c if c.is_whitespace() && quote.is_none() => {
                if started {
                    out.push(std::mem::take(&mut cur));
                    started = false;
                }
            }
            c => {
                cur.push(c);
                started = true;
            }
        }
    }
    if started {
        out.push(cur);
    }
    if let Some(i) = out
        .iter()
        .position(|t| t.starts_with('<') || t.starts_with('>'))
    {
        out.truncate(i);
    }
    out
}

/// Every documented example must at least be a command this binary accepts.
///
/// The executable guard in `tests/help.rs` only runs the `RunKind::Safe`
/// half; the `NoRun` half — the mutating and long-running examples, more
/// than twenty of them — had never been validated beyond "the string starts
/// with `tasqx `". A typo'd flag or a renamed option in one of those would
/// have shipped straight into `-h`, the manual and the HTML docs. Running
/// them through clap is free and catches exactly that class of rot.
#[test]
fn every_documented_example_parses() {
    let mut checked = 0usize;
    for d in cmddoc::COMMAND_REF {
        for e in d.examples {
            // Two examples are shell pipelines rather than a single argv
            // (`tasqx init home && tasqx use home`, `tasqx export | tasqx
            // import -`). Each half is a real invocation, so parse both
            // rather than skipping the example: skipping would leave the
            // very examples that chain verbs — the ones most likely to go
            // stale — unchecked.
            for part in e.cmd.split("&&").flat_map(|p| p.split('|')) {
                let argv = shell_split(part);
                assert_eq!(
                    argv.first().map(String::as_str),
                    Some("tasqx"),
                    "{}: example segment {part:?} must start with `tasqx`",
                    d.verb
                );
                // Through the binary's own pre-pass: `note <id> promote`
                // only parses once it has put the subverb first.
                parse_argv(&argv).unwrap_or_else(|err| {
                    panic!("{}: example {:?} does not parse:\n{err}", d.verb, e.cmd)
                });
                checked += 1;
            }
        }
    }
    // Both halves of COMMAND_REF are in scope; a filter or iteration bug
    // that checked nothing would otherwise pass silently.
    // 82 segments at the time `undo` was written, 85 with its three. The
    // floor said 78 against a real 82, so four segments could already have
    // been deleted with nothing going red — corrected here from the count
    // this guard itself reports, which is the only number worth trusting.
    //
    // Re-derive this whenever a row is added to COMMAND_REF — from the
    // count this guard itself reports, not by adding the number of examples
    // you just wrote. It said 52/54 for long enough that twenty examples
    // could have been deleted without the floor noticing, which is the
    // failure mode a floor exists to prevent: it kept reporting green while
    // guarding a quarter of what it claimed to.
    assert!(
        checked >= 85,
        "expected every example, only checked {checked}"
    );
}

/// Regression: clap reads a leading `-` as a flag, so `--remind -1h` parsed
/// as an unknown `-1` and the command was rejected — breaking the single most
/// common reminder form. Guarded by `allow_hyphen_values` on the arg.
#[test]
fn remind_flag_accepts_a_leading_hyphen_offset() {
    for (argv, want) in [
        (vec!["tasqx", "add", "Ship it", "--remind", "-1h"], "-1h"),
        (vec!["tasqx", "add", "Ship it", "--remind", "-30m"], "-30m"),
        (vec!["tasqx", "add", "Ship it", "--remind", "-2d"], "-2d"),
        // An absolute value must keep working through the same flag.
        (
            vec!["tasqx", "add", "Ship it", "--remind", "friday 9am"],
            "friday 9am",
        ),
    ] {
        match add_of(&argv) {
            Command::Add(Add { remind, .. }) => {
                assert_eq!(remind.as_deref(), Some(want), "argv: {argv:?}")
            }
            _ => panic!("expected an add command"),
        }
    }
}

/// Quiet by default (§9): the flag is optional and absent means no reminder.
#[test]
fn remind_flag_is_optional() {
    match add_of(&["tasqx", "add", "Ship it", "--due", "friday"]) {
        Command::Add(Add { remind, .. }) => assert_eq!(remind, None),
        _ => panic!("expected an add command"),
    }
}

// ---- modify (DESIGN.md §5, §12-D13) -------------------------------------

/// THE trap, re-armed for the new verb: clap treats a leading `-` value as a
/// flag, so `--remind -30m` / `--due -1d` parse as unknown `-3` / `-1` flags
/// unless the arg opts into `allow_hyphen_values`. This shipped broken once
/// on `add` because only the inline `remind:-1h` form was tested — every
/// hyphen-taking flag on `modify` is asserted through the FLAG form here.
#[test]
fn modify_flags_accept_leading_hyphen_values() {
    for (argv, want_due, want_sched, want_wait, want_remind) in [
        (
            vec!["tasqx", "modify", "42", "--remind", "-30m"],
            None,
            None,
            None,
            Some("-30m"),
        ),
        (
            vec!["tasqx", "modify", "42", "--due", "-1d"],
            Some("-1d"),
            None,
            None,
            None,
        ),
        (
            vec!["tasqx", "modify", "42", "--due", "-2w"],
            Some("-2w"),
            None,
            None,
            None,
        ),
        (
            vec!["tasqx", "modify", "42", "--scheduled", "-1d"],
            None,
            Some("-1d"),
            None,
            None,
        ),
        (
            vec!["tasqx", "modify", "42", "--wait", "-3d"],
            None,
            None,
            Some("-3d"),
            None,
        ),
        // Combined, and still with a non-hyphen value in the mix.
        (
            vec!["tasqx", "modify", "42", "--due", "-1d", "--remind", "-1h"],
            Some("-1d"),
            None,
            None,
            Some("-1h"),
        ),
        (
            vec!["tasqx", "modify", "42", "--remind", "friday 9am"],
            None,
            None,
            None,
            Some("friday 9am"),
        ),
    ] {
        match add_of(&argv) {
            Command::Modify(Modify {
                due,
                scheduled,
                wait,
                remind,
                ..
            }) => {
                assert_eq!(due.as_deref(), want_due, "due — argv: {argv:?}");
                assert_eq!(
                    scheduled.as_deref(),
                    want_sched,
                    "scheduled — argv: {argv:?}"
                );
                assert_eq!(wait.as_deref(), want_wait, "wait — argv: {argv:?}");
                assert_eq!(remind.as_deref(), want_remind, "remind — argv: {argv:?}");
            }
            _ => panic!("expected a modify command for {argv:?}"),
        }
    }
}

/// `add` takes hyphen dates through its flags too — `--due -1d` was never
/// guarded there, only `--remind`.
#[test]
fn add_date_flags_accept_leading_hyphen_values() {
    match add_of(&[
        "tasqx",
        "add",
        "Late thing",
        "--due",
        "-1d",
        "--scheduled",
        "-2d",
    ]) {
        Command::Add(Add { due, scheduled, .. }) => {
            assert_eq!(due.as_deref(), Some("-1d"));
            assert_eq!(scheduled.as_deref(), Some("-2d"));
        }
        _ => panic!("expected an add command"),
    }
}

#[test]
fn modify_aliases_all_resolve() {
    for verb in ["modify", "mod", "m", "edit"] {
        match add_of(&["tasqx", verb, "42", "--priority", "H"]) {
            Command::Modify(Modify {
                r#ref, priority, ..
            }) => {
                assert_eq!(r#ref, "42");
                assert_eq!(priority.as_deref(), Some("H"), "verb: {verb}");
            }
            _ => panic!("expected a modify command for {verb}"),
        }
    }
}

/// `tasqx delete 3` is what a human reaches for, and it exited with
/// "unrecognized subcommand" while suggesting `complete`, `l` and `d` —
/// three verbs, none of them the right one. tasqx has no hard delete by
/// design (DESIGN.md §7, "No hidden bulk delete": cancellation is
/// reversible and logged), so the fix is to make the word people actually
/// type land on that verb.
#[test]
fn delete_aliases_resolve_to_cancel() {
    for verb in ["cancel", "delete", "del", "rm"] {
        match add_of(&["tasqx", verb, "42"]) {
            Command::Cancel(Cancel { r#ref, .. }) => assert_eq!(r#ref, ["42"], "verb: {verb}"),
            _ => panic!("expected a cancel command for {verb}"),
        }
    }
}

#[test]
fn modify_collects_clear_fields_and_sugar() {
    match add_of(&[
        "tasqx",
        "modify",
        "42",
        "New",
        "title",
        "due:friday",
        "--clear",
        "remind",
        "--clear",
        "recurrence",
    ]) {
        Command::Modify(Modify {
            r#ref, rest, clear, ..
        }) => {
            assert_eq!(r#ref, "42");
            assert_eq!(rest, vec!["New", "title", "due:friday"]);
            assert_eq!(clear, vec!["remind".to_string(), "recurrence".to_string()]);
        }
        _ => panic!("expected a modify command"),
    }
}

/// `--clear` is a closed set. A typo names the real options rather than
/// silently clearing nothing, and `title` is rejected by construction —
/// a task without a title is not a task.
#[test]
fn modify_clear_rejects_unknown_and_unclearable_fields() {
    for bad in ["title", "status", "tags", "dew", "id"] {
        let e = Cli::try_parse_from(["tasqx", "modify", "42", "--clear", bad]);
        assert!(e.is_err(), "--clear {bad} must be rejected");
    }
    for good in CLEARABLE {
        assert!(
            Cli::try_parse_from(["tasqx", "modify", "42", "--clear", good]).is_ok(),
            "--clear {good} must be accepted"
        );
    }
}

#[test]
fn modify_takes_expected_rev_for_optimistic_concurrency() {
    match add_of(&[
        "tasqx",
        "modify",
        "42",
        "--priority",
        "L",
        "--expected-rev",
        "7",
    ]) {
        Command::Modify(Modify { expected_rev, .. }) => assert_eq!(expected_rev, Some(7)),
        _ => panic!("expected a modify command"),
    }
}

/// `--out` and `--no-open` are the two headless doors, `--stdout` the pipe,
/// and `--screen` picks one captured screen instead of the guide.
#[test]
fn docs_flags_parse() {
    match add_of(&["tasqx", "docs", "--out", "guide.html"]) {
        Command::Docs(Docs {
            out,
            no_open,
            stdout,
            screen,
        }) => {
            assert_eq!(out.as_deref(), Some("guide.html"));
            assert!(
                !no_open,
                "--out implies no-open at the behaviour level, not the flag"
            );
            assert!(!stdout);
            assert!(screen.is_none());
        }
        _ => panic!("expected a docs command"),
    }
    match add_of(&["tasqx", "docs", "--no-open"]) {
        Command::Docs(Docs { no_open, .. }) => assert!(no_open),
        _ => panic!("expected a docs command"),
    }
    match add_of(&["tasqx", "docs", "--stdout"]) {
        Command::Docs(Docs { stdout, .. }) => assert!(stdout),
        _ => panic!("expected a docs command"),
    }
    // `--screen` takes a name, and combines with `--out`: the picture the
    // README ships is written to a file, not piped.
    match add_of(&["tasqx", "docs", "--screen", "list", "--out", "s.html"]) {
        Command::Docs(Docs { screen, out, .. }) => {
            assert_eq!(screen.as_deref(), Some("list"));
            assert_eq!(out.as_deref(), Some("s.html"));
        }
        _ => panic!("expected a docs command"),
    }
    // Bare `docs` is the browser path.
    match add_of(&["tasqx", "docs"]) {
        Command::Docs(Docs {
            out,
            no_open,
            stdout,
            screen,
        }) => {
            assert!(out.is_none() && !no_open && !stdout && screen.is_none());
        }
        _ => panic!("expected a docs command"),
    }
}
