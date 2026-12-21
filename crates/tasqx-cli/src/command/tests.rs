use clap::error::ErrorKind;
use clap::{CommandFactory, Parser};
use tasqx_core::engine::MEMORY_SCOPES;
use tasqx_core::Priority;

use crate::command::{cli_command, Cli};
use crate::{AGENDA_MAX_DAYS, VERSION};

/// #228.1: aliases (`ls`, `d`, `rm`, `mod`, …) were only reachable through
/// a typo — `tasqx --help` never mentioned them, and the only reliable
/// way to learn one existed was to trigger clap's did-you-mean tip by
/// misspelling a command. `visible_alias` would have been the one-word
/// fix, but it changes clap's OWN completion-fallback behaviour along
/// with `--help` (`aliases_complete_when_no_canonical_name_claims_the_prefix`
/// in `tests/completion/command_tree.rs` pins the hidden-alias fallback as a real,
/// deliberate feature), so the fix here is narrower: the top-level
/// `--help`'s `after_help` now says outright that `tasqx manual` lists
/// every alias, rather than leaving a reader to discover the gap the way
/// the audit did.
#[test]
fn top_level_help_points_at_the_manual_for_aliases() {
    let mut cmd = Cli::command();
    let help = cmd.render_help().to_string();
    assert!(
        help.contains("tasqx manual") && help.to_lowercase().contains("alias"),
        "`--help` must say where the aliases actually are, got {help:?}"
    );
}

/// #228.7: `tasqx list -V` used to print `tasqx-list 0.6.0 (...)`, naming a
/// binary that does not exist — clap's `propagate_version` builds each
/// subcommand's display name by joining the parent chain with hyphens.
/// `cli_command()` flattens every subcommand's display name back to
/// `tasqx` before parsing, so every position renders identically to
/// `tasqx --version`.
#[test]
fn every_subcommand_reports_the_one_binary_name_on_dash_v() {
    // clap only manufactures a subcommand's display name during `build()`
    // (invoked internally on the first parse); `Cli::command()` alone
    // gives every subcommand an empty version string.
    let mut raw = Cli::command();
    raw.build();
    let raw_list = raw
        .get_subcommands()
        .find(|c| c.get_name() == "list")
        .expect("list is a subcommand");
    assert!(
        raw_list.render_version().starts_with("tasqx-list "),
        "clap's default joins the parent chain with hyphens; if this \
         assertion starts failing, clap's default behaviour changed and \
         `cli_command`'s flattening may no longer be doing anything, \
         got {:?}",
        raw_list.render_version()
    );

    let mut flattened = cli_command();
    flattened.build();
    for sub in flattened.get_subcommands() {
        assert!(
            sub.render_version()
                .starts_with(&format!("tasqx {VERSION}")),
            "`{}` -V must report `tasqx`, the one binary this ships as, \
             got {:?}",
            sub.get_name(),
            sub.render_version()
        );
    }
}

/// clap names the program in a usage line after `argv[0]`, so on Windows
/// every `--help` and every parse error said `Usage: tasqx.exe list`,
/// where the guide, the wiki and the captured screens all say `tasqx`.
#[test]
fn a_usage_line_names_tasqx_whatever_the_executable_file_is_called() {
    for (argv, usage) in [
        (vec!["tasqx.exe", "--help"], "Usage: tasqx [OPTIONS]"),
        (vec!["tasqx.exe", "list", "--help"], "Usage: tasqx list "),
        (
            vec!["tasqx.exe", "memory", "add", "--help"],
            "Usage: tasqx memory add ",
        ),
        (vec!["tasqx.exe", "show"], "Usage: tasqx show "),
    ] {
        let said = cli_command()
            .try_get_matches_from(&argv)
            .expect_err("help and a missing argument both stop the parse")
            .to_string();
        assert!(said.contains(usage), "{argv:?} must say {usage:?}: {said}");
    }
}

/// Chart windows are fed straight into `jiff`'s `ToSpan::days`, which PANICS
/// outside ±7,304,484, and long before that a `weeks * 7` window is a
/// multi-gigabyte allocation that never returns. The window therefore has to
/// be a parse-time constraint, not a runtime clamp: a silent clamp would
/// print a 520-week chart labelled as if `--weeks 100000` had been honoured.
#[test]
fn chart_windows_outside_the_supported_range_are_usage_errors() {
    for argv in [
        // Reproduced as aborts against the real binary: the jiff panic names
        // neither tasqx nor the flag.
        &["tasqx", "chart", "heatmap", "--weeks", "2000000"][..],
        &["tasqx", "chart", "burndown", "--days", "99999999"][..],
        // Reproduced as an 8s timeout: one `WeekBucket` allocated per week.
        &["tasqx", "chart", "throughput", "--weeks", "100000000"][..],
        // The low end matters too: a zero-wide window is a chart of nothing,
        // and `weeks.max(1)` merely hid the request instead of refusing it.
        &["tasqx", "chart", "heatmap", "--weeks", "0"][..],
        &["tasqx", "chart", "throughput", "--weeks", "0"][..],
        &["tasqx", "chart", "burndown", "--days", "0"][..],
    ] {
        let err = Cli::try_parse_from(argv)
            .err()
            .unwrap_or_else(|| panic!("{argv:?} must be rejected"));
        assert_eq!(
            err.kind(),
            ErrorKind::ValueValidation,
            "{argv:?} must fail as a usage error, not a panic or a hang"
        );
        // The whole point of the clap route over a clamp: the message names
        // the flag the user mistyped.
        let msg = err.to_string();
        assert!(
            msg.contains("--weeks") || msg.contains("--days"),
            "{argv:?}: the error must name the flag, got {msg:?}"
        );
    }
}

/// Finding #16 (audit-2026-09): `memory search "x" --limit 0` reported
/// "0 hit(s) · every term was required" — the exact wording a genuine
/// zero-hit query gets — blaming the query instead of the limit. `--limit`
/// must be a usage error at zero, same as `--days`/`--weeks` (D-note at
/// DESIGN.md:1427: "the floor of 1 refuses the zero-wide window").
#[test]
fn memory_search_limit_zero_is_a_usage_error_not_a_silent_zero_hit_query() {
    let err = Cli::try_parse_from(["tasqx", "memory", "search", "x", "--limit", "0"])
        .err()
        .unwrap_or_else(|| panic!("--limit 0 must be rejected"));
    assert_eq!(err.kind(), ErrorKind::ValueValidation);
    assert!(
        err.to_string().contains("--limit"),
        "the error must name the flag: {}",
        err
    );
}

/// The bound must not eat the documented windows: DESIGN.md §8 promises the
/// 12-week default and `--year` (52), and a decade is still a sane ask.
#[test]
fn chart_windows_inside_the_supported_range_still_parse() {
    for argv in [
        &["tasqx", "chart", "heatmap", "--weeks", "1"][..],
        &["tasqx", "chart", "heatmap", "--weeks", "52"][..],
        &["tasqx", "chart", "throughput", "--weeks", "520"][..],
        &["tasqx", "chart", "burndown", "--days", "30"][..],
        &["tasqx", "chart", "burndown", "--days", "3650"][..],
    ] {
        assert!(
            Cli::try_parse_from(argv).is_ok(),
            "{argv:?} is a supported window"
        );
    }
}

/// The `--days` ceiling has ONE source, and everything that quotes it reads
/// that source.
///
/// `Agenda::omissions` recommends a `--days` that reaches a row the horizon
/// cut. When the parser's bound and the renderer's idea of it were separate
/// literals, the footer printed `tasqx agenda --days 12204` for a task due
/// in 2060 and pasting it exited 2. The constant moved to the crate root,
/// this parser reads it, and this test pins the boundary AND the help prose
/// to it — a hand-typed range in a doc comment is the same drift one surface
/// over.
#[test]
fn the_agenda_days_bound_is_the_one_the_renderer_reads() {
    let max = AGENDA_MAX_DAYS;
    assert!(
        Cli::try_parse_from(["tasqx", "agenda", "--days", &max.to_string()]).is_ok(),
        "the ceiling itself must be accepted, or the renderer can recommend \
         a value this parser refuses"
    );
    let err = Cli::try_parse_from(["tasqx", "agenda", "--days", &(max + 1).to_string()])
        .err()
        .expect("one past the ceiling is a usage error");
    assert_eq!(err.kind(), ErrorKind::ValueValidation);

    let cmd = Cli::command();
    let help = cmd
        .get_subcommands()
        .find(|c| c.get_name() == "agenda")
        .expect("agenda is a subcommand")
        .get_arguments()
        .find(|a| a.get_id() == "days")
        .expect("agenda takes --days")
        .get_help()
        .expect("--days is documented")
        .to_string();
    assert!(
        help.contains(&format!("1-{max}")),
        "the `--days` help must name the range this parser enforces, got {help:?}"
    );
    assert!(
        help.contains(&format!("default {}", crate::AGENDA_DEFAULT_DAYS)),
        "the `--days` help must name the default the renderer applies, got {help:?}"
    );
}

/// #228.3: `tasqx agenda --days -3` used to fail with clap's generic
/// "unexpected argument '-3'" and a tip (`use '-- -3'`) that itself fails
/// against a flag value (`--days -- -3` errors "a value is required").
/// The only spelling that actually reaches `window_parser` is
/// `--days=-3`, which clap never suggests. `allow_hyphen_values` lets the
/// space-separated form reach the value parser directly, so the FIRST
/// error the user sees is the useful one: "invalid digit found in
/// string", not a fake path through two dead ends.
#[test]
fn agenda_days_with_a_leading_hyphen_reaches_the_value_parser() {
    let err = Cli::try_parse_from(["tasqx", "agenda", "--days", "-3"])
        .err()
        .expect("a negative day count is not a valid window");
    assert_eq!(
        err.kind(),
        ErrorKind::ValueValidation,
        "the space-separated form must reach window_parser's own error, \
         not clap's unrecognized-argument tip; got {err}"
    );
}

/// `--out` is read on the `--html` branch of `execute` only; the terminal
/// table branch destructures it away with `..`. `tasqx report --out r.html`
/// therefore printed the table, wrote no file, and exited 0 — a CI step that
/// redirects stdout sees success and a missing report. Same silent-omission
/// class as `--all` next door, and it must fail at parse time for the same
/// reason.
#[test]
fn report_out_without_html_is_rejected() {
    let err = Cli::try_parse_from(["tasqx", "report", "--out", "r.html"])
        .err()
        .expect("--out with no --html writes nothing");
    assert_eq!(err.kind(), ErrorKind::MissingRequiredArgument);
    assert!(
        err.to_string().contains("--html"),
        "the error must name the flag that makes --out mean something"
    );
    // The documented spelling (DESIGN.md §8) keeps working.
    assert!(Cli::try_parse_from(["tasqx", "report", "--html", "--out", "review.html"]).is_ok());
    assert!(Cli::try_parse_from(["tasqx", "report", "--html"]).is_ok());
}

/// `run_docs` returns on `to_stdout` before it ever looks at `out`, so
/// `--out X --stdout` wrote no file either. Two contradictory output sinks
/// are a usage error, which is what the manual's `[--out PATH | --no-open |
/// --stdout]` already promised without clap enforcing it.
#[test]
fn docs_out_with_stdout_is_rejected() {
    let err = Cli::try_parse_from(["tasqx", "docs", "--out", "g.html", "--stdout"])
        .err()
        .expect("--out and --stdout are two different destinations");
    assert_eq!(err.kind(), ErrorKind::ArgumentConflict);
    // Each sink on its own is untouched.
    assert!(Cli::try_parse_from(["tasqx", "docs", "--out", "g.html"]).is_ok());
    assert!(Cli::try_parse_from(["tasqx", "docs", "--stdout"]).is_ok());
    assert!(Cli::try_parse_from(["tasqx", "docs", "--no-open"]).is_ok());
}

/// `--screen` opens nothing, so `--no-open` beside it would suppress a
/// browser that was never going to launch — a flag pair that reads as if
/// one of them mattered. Its two real destinations are unaffected.
#[test]
fn docs_screen_refuses_no_open_and_takes_both_destinations() {
    let err = Cli::try_parse_from(["tasqx", "docs", "--screen", "list", "--no-open"])
        .err()
        .expect("--screen never opens a browser, so --no-open says nothing");
    assert_eq!(err.kind(), ErrorKind::ArgumentConflict);
    assert!(Cli::try_parse_from(["tasqx", "docs", "--screen", "list"]).is_ok());
    assert!(Cli::try_parse_from(["tasqx", "docs", "--screen", "list", "--out", "s.html"]).is_ok());
}

/// A closed vocabulary that clap does not know about is invisible twice
/// over: no shell can complete it, and the rejection arrives from the engine
/// as `invalid priority: "bogus"` — a message that names the mistake and not
/// the way out. Declared, the same typo fails at parse time listing what
/// would have worked.
#[test]
fn a_bad_priority_is_refused_at_parse_time_naming_the_accepted_values() {
    for argv in [
        &["tasqx", "add", "x", "--priority", "bogus"][..],
        &["tasqx", "modify", "4", "--priority", "urgent"][..],
    ] {
        let err = Cli::try_parse_from(argv)
            .err()
            .unwrap_or_else(|| panic!("{argv:?} must be rejected"));
        assert_eq!(err.kind(), ErrorKind::InvalidValue, "{argv:?}");
        let msg = err.to_string();
        for want in ["H", "M", "L"] {
            assert!(
                msg.contains(want),
                "{argv:?}: the error must name {want:?}, got {msg:?}"
            );
        }
    }
}

/// The other half, and the one a `value_parser` can silently break: every
/// spelling the engine accepts must still reach it. Derived from
/// `Priority::SPELLINGS` rather than typed out, so a spelling added to the
/// engine and not to clap fails here instead of becoming a documented form
/// the CLI rejects.
///
/// The padded forms are here because this guard once tested only the
/// untrimmed spellings and therefore missed a real narrowing: `Priority::parse`
/// opens with `s.trim()`, so `--priority " H"` and `--priority "high "` parsed
/// before the `value_parser` landed and were rejected after it, while the
/// change was described as purely additive. A guard that only feeds a parser
/// the inputs it obviously handles cannot notice the edge being cut off, so
/// every spelling is now asserted in every shape the ENGINE accepts — the
/// engine being the definition of "accepted", since the JSON API and MCP reach
/// it without passing through clap.
#[test]
fn every_engine_priority_spelling_still_parses_through_clap() {
    for (spelling, _) in Priority::SPELLINGS {
        for cased in [
            spelling.to_string(),
            spelling.to_ascii_uppercase(),
            spelling.to_ascii_lowercase(),
        ] {
            for form in [
                cased.clone(),
                format!(" {cased}"),
                format!("{cased} "),
                format!("  {cased}\t"),
            ] {
                // The engine is the authority: assert it accepts the form
                // first, so this can never demand more of clap than the tool
                // actually supports.
                assert!(
                    Priority::parse(&form).is_some(),
                    "precondition: the engine accepts --priority {form:?}"
                );
                assert!(
                    Cli::try_parse_from(["tasqx", "add", "x", "--priority", &form]).is_ok(),
                    "--priority {form:?} parses in the engine and must parse here \
                     (is `ignore_case` still set, and is the parser still `Trimmed`?)"
                );
            }
        }
    }
}

/// Trimming must not become "accept anything with a real value inside it".
/// `Priority::parse` trims and nothing more, so the CLI must too — otherwise
/// the pair drifts again, in the other direction this time.
#[test]
fn trimming_does_not_widen_the_priority_vocabulary() {
    for bogus in ["h i g h", "h-", "-H", "H,M", ""] {
        assert!(
            Priority::parse(bogus).is_none(),
            "precondition: the engine rejects --priority {bogus:?}"
        );
        assert!(
            Cli::try_parse_from(["tasqx", "add", "x", "--priority", bogus]).is_err(),
            "--priority {bogus:?} is refused by the engine and must be refused here"
        );
    }
}

/// Same shape for `memory search --scope`, whose vocabulary lives in
/// `MEMORY_SCOPES` and is enforced by the engine for API and MCP callers who
/// never touch clap.
#[test]
fn memory_search_scope_is_a_closed_set_matching_the_engines() {
    for scope in MEMORY_SCOPES {
        assert!(
            Cli::try_parse_from(["tasqx", "memory", "search", "x", "--scope", scope]).is_ok(),
            "{scope} is an engine scope and must parse"
        );
    }
    let err = Cli::try_parse_from(["tasqx", "memory", "search", "x", "--scope", "bogus"])
        .err()
        .expect("an unknown scope must be refused");
    assert_eq!(err.kind(), ErrorKind::InvalidValue);
}

/// Drift guard: an arg whose value name announces a filesystem path must
/// declare how to complete one.
///
/// Without a `ValueHint`, clap's completion engine takes the
/// `ValueHint::Unknown` arm and offers nothing at all — so `tasqx docs --out
/// <TAB>` was silent where every other tool on the system offers files. That
/// is a per-arg omission with no symptom, which is exactly the shape this
/// repo keeps getting bitten by, so it is read out of clap's own arg table
/// rather than kept as a list here. Same technique as
/// `argv::no_declared_short_flag_is_ever_escaped`, and for the same reason:
/// an arg declared tomorrow is covered the day it is declared.
///
/// The rule is a naming convention, and it is enforced in the direction that
/// matters — it cannot know that some arg is secretly a path, but it can
/// insist that one *announcing* itself as PATH/FILE/DIR says what to do with
/// it. `--socket` is deliberately outside it: on unix its value is a socket
/// path, on Windows a named pipe, and its value name says SOCKET rather than
/// pretending the two are the same thing.
#[test]
fn every_path_shaped_arg_declares_how_to_complete_it() {
    const PATH_VALUE_NAMES: [&str; 3] = ["PATH", "FILE", "DIR"];

    fn walk(cmd: &clap::Command, trail: &str, missing: &mut Vec<String>) {
        for arg in cmd.get_arguments() {
            let name = arg
                .get_value_names()
                .and_then(|n| n.first().map(|s| s.as_str().to_string()))
                .unwrap_or_else(|| arg.get_id().as_str().to_ascii_uppercase());
            if !PATH_VALUE_NAMES.contains(&name.as_str()) {
                continue;
            }
            if arg.get_value_hint() == clap::ValueHint::Unknown {
                missing.push(format!("{trail} {} <{name}>", arg.get_id()));
            }
        }
        for sub in cmd.get_subcommands() {
            walk(sub, &format!("{trail} {}", sub.get_name()), missing);
        }
    }

    let mut cmd = Cli::command();
    cmd.build();
    let mut missing = Vec::new();
    walk(&cmd, "tasqx", &mut missing);
    assert!(
        missing.is_empty(),
        "these args name a filesystem path but declare no ValueHint, so no \
         shell will complete them: {missing:#?}"
    );

    // The guard is only worth anything if it is looking at something. If a
    // refactor renamed every value away from the convention this would pass
    // vacuously and protect nothing.
    let mut seen = 0usize;
    fn count(cmd: &clap::Command, seen: &mut usize) {
        *seen += cmd
            .get_arguments()
            .filter(|a| a.get_value_hint() != clap::ValueHint::Unknown)
            .count();
        for sub in cmd.get_subcommands() {
            count(sub, seen);
        }
    }
    count(&cmd, &mut seen);
    assert!(
        seen >= 6,
        "expected the path-taking args to still carry hints, found {seen}"
    );
}

/// #154: `core.capabilities` has always listed `task.list`'s params as
/// `["filter","sort","limit","offset","fields"]`, and the CLI verb for
/// that method had a door for exactly one of them. `--sort -due` in
/// particular exercises `allow_hyphen_values`: without it clap reads the
/// descending marker as another flag and rejects the whole command.
#[test]
fn list_takes_sort_limit_offset_and_fields() {
    assert!(
        Cli::try_parse_from(["tasqx", "list", "--sort", "-due", "--limit", "5"]).is_ok(),
        "--sort (with a descending key) and --limit must parse"
    );
    assert!(
        Cli::try_parse_from(["tasqx", "list", "--offset", "10"]).is_ok(),
        "--offset must parse"
    );
    assert!(
        Cli::try_parse_from([
            "tasqx",
            "list",
            "--fields",
            "short_id,title,due",
            "project:work",
        ])
        .is_ok(),
        "--fields must parse alongside the filter positional"
    );
}

/// tasqx audit 2026-09 #226.3: `import --help` described the argument as
/// "a canonical JSON file (array of tasks)", but `run_import` (D37) has
/// always also accepted the full export shape — an object carrying
/// `tasks`, `projects`, `default_project` and `docs` — and that object
/// form is the ONLY way to restore an archived project's flag, since
/// `store.import` is the one write an archived project can still take.
/// A reader who only saw "array of tasks" would never learn the
/// unarchive route exists.
#[test]
fn import_help_names_the_object_form_and_the_bare_array() {
    let cmd = Cli::command();
    let help = cmd
        .get_subcommands()
        .find(|c| c.get_name() == "import")
        .expect("import is a subcommand")
        .get_arguments()
        .find(|a| a.get_id() == "file")
        .expect("import takes a file argument")
        .get_help()
        .expect("the file argument is documented")
        .to_string();
    assert!(
        help.contains("tasks") && help.contains("projects"),
        "`import --help` must name the object form (`tasks`, `projects`, …) \
         `tasqx export` writes, not only a bare array: {help:?}"
    );
    assert!(
        help.to_lowercase().contains("array"),
        "`import --help` must still say a bare array of tasks works too: {help:?}"
    );
}

/// tasqx audit 2026-09 #226.5: `--help`'s long form for `list`'s FILTER
/// positional read clap internals to the user — `allow_hyphen_values`,
/// `List::filter`, the `argv` pre-pass — none of which a reader can act
/// on, ahead of ever being told what a filter is. The rationale belongs
/// beside the field as a `//` comment (clap does not render those), the
/// way `Modify`'s `ref` field and `Import`'s `file` field already do it.
#[test]
fn filter_arg_long_help_stays_free_of_implementation_rationale() {
    let cmd = Cli::command();
    let leaky = [
        "allow_hyphen_values",
        "List::filter",
        "pre-pass",
        "run_docs",
    ];
    // (subcommand, arg id) pairs whose doc comment carried the same
    // "why this clap setting" rationale as `list`'s.
    let sites: [(&str, &str); 9] = [
        ("list", "filter"),
        ("agenda", "filter"),
        ("report", "args"),
        ("export", "filter"),
        ("watch", "filter"),
        ("docs", "out"),
        ("add", "due"),
        ("add", "remind"),
        ("modify", "remind"),
    ];
    for (verb, arg_id) in sites {
        let sub = cmd
            .get_subcommands()
            .find(|c| c.get_name() == verb)
            .unwrap_or_else(|| panic!("{verb} is a subcommand"));
        let arg = sub
            .get_arguments()
            .find(|a| a.get_id() == arg_id)
            .unwrap_or_else(|| panic!("{verb} takes {arg_id}"));
        let long = arg
            .get_long_help()
            .map(|h| h.to_string())
            .unwrap_or_default();
        for tell in leaky {
            assert!(
                !long.contains(tell),
                "`{verb} --help`'s `{arg_id}` long help names the Rust \
                 internal {tell:?} — move the rationale to a `//` comment: \
                 {long:?}"
            );
        }
    }
}
