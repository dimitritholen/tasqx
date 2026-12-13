//! The `--json` contract, enforced end-to-end.
//!
//! DESIGN.md line 19 promises "Every command speaks human-readable text *and*
//! `--json`". That promise was false for five commands, because `cli.json` was
//! consulted once — on the outcome of the big `match cli.command` — and every
//! command dispatched by an early `return` above that point never saw the flag.
//! `tasqx --json report` emitted JSON while `tasqx --json report --html` printed
//! prose; `tasqx --json theme set X` printed prose while its exact alias
//! `tasqx --json config set theme.name X` printed JSON.
//!
//! The structural fix is `Exit`: every path out of `execute` returns either a
//! result (which the single terminal renders per `--json`) or a declared
//! carve-out. This file is the other half — the list of commands comes from
//! clap, not from a hand-kept copy (D30), so a new subcommand cannot join the
//! CLI without joining this guard.
//!
//! It runs the real binary because that is the only place the bug lived: every
//! one of these commands built a correct value internally and then printed the
//! wrong shape of it.

use std::path::PathBuf;
use std::process::Command;

/// A fresh, isolated config dir + store for one test.
fn scratch(tag: &str) -> (PathBuf, PathBuf) {
    let mut cfg = std::env::temp_dir();
    cfg.push(format!("tasqx-json-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cfg);
    std::fs::create_dir_all(&cfg).expect("create config dir");
    let mut db = std::env::temp_dir();
    db.push(format!("tasqx-json-{tag}-{}.db", std::process::id()));
    let _ = std::fs::remove_file(&db);
    (cfg, db)
}

fn bin(cfg: &std::path::Path, db: &std::path::Path) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_tasqx"));
    // `--no-daemon` keeps every case one-shot and in-process: a developer with a
    // daemon running on the default socket must not change what this guard sees.
    c.env("TASQX_CONFIG_DIR", cfg)
        .env("TASQX_DB", db)
        .arg("--no-daemon");
    c
}

/// One command invocation the guard drives, with the args that make it succeed.
///
/// Only the *arguments* are hand-written. The set of command NAMES this table
/// must cover is derived from clap below, so a new subcommand fails this file
/// rather than quietly inheriting whatever `--json` behaviour it happens to have.
struct Case {
    /// The clap subcommand name this case covers.
    verb: &'static str,
    args: &'static [&'static str],
    /// Run against a private, empty store rather than the shared one. Only
    /// `import` needs it: importing a document into a store that already holds
    /// tasks collides on `short_id`, which is a separate question from whether
    /// the command honours `--json`.
    fresh_store: bool,
    /// The exit code this command is EXPECTED to fail with here, for the one
    /// shape of command that cannot succeed under a test harness at all.
    ///
    /// `pick` is a full-screen chooser: it refuses unless stdin and stdout are
    /// both terminals (D26), and `Command::output()` gives it neither. There is
    /// no argument list that makes it succeed, so the alternatives were to
    /// declare it a `--json` carve-out — which would be false, it returns an
    /// ordinary result through the same `Exit::Out` terminal every other verb
    /// uses — or to state what it does do here and check that. The refusal is
    /// worth checking on its own: it is what a script hits, and it is the half
    /// of this verb a test CAN reach.
    ///
    /// Coverage counts either way, so this does not weaken
    /// `every_command_is_either_covered_or_a_declared_carve_out`.
    refuses_with: Option<i32>,
}

const fn c(verb: &'static str, args: &'static [&'static str]) -> Case {
    Case {
        verb,
        args,
        fresh_store: false,
        refuses_with: None,
    }
}

const fn c_fresh(verb: &'static str, args: &'static [&'static str]) -> Case {
    Case {
        verb,
        args,
        fresh_store: true,
        refuses_with: None,
    }
}

/// A command with no non-interactive success path: driven for its refusal.
const fn c_refuses(verb: &'static str, args: &'static [&'static str], code: i32) -> Case {
    Case {
        verb,
        args,
        fresh_store: false,
        refuses_with: Some(code),
    }
}

/// Ordered so each case's precondition is met by the ones before it: the tasks
/// exist before `done` closes one, and `reopen` follows `cancel`.
fn cases(tmp: &str) -> Vec<(Case, Vec<String>)> {
    let raw = vec![
        c("init", &["init", "guardproj"]),
        c("add", &["add", "first thing"]),
        // A second task so `dep`/`undep` have something to point at. Two cases
        // may share a verb; the coverage check only asks that the verb appears.
        c("add", &["add", "second thing"]),
        c("list", &["list"]),
        // `agenda` is the one read whose `--json` body is NOT the `task.list`
        // answer it called: the horizon and the undated rows are applied here,
        // so the flag prints the agenda's own object (`render::agenda_json`).
        // That is exactly why it has to be driven — a hand-built value is the
        // easiest place to emit something that is not JSON at all.
        c("agenda", &["agenda"]),
        c("show", &["show", "1"]),
        c("brief", &["brief", "1"]),
        c("check", &["check", "add", "1", "a", "criterion"]),
        c("modify", &["modify", "1", "--priority", "high"]),
        c("annotate", &["annotate", "1", "a note"]),
        // `unannotate` needs a real annotation id, which is a UUID minted at
        // runtime — no static arg list can name one for a success case. Driven
        // for its refusal instead, the same choice `pick` makes above: the
        // refusal is an ordinary result through the same `Exit::Out` terminal,
        // so it still proves `--json` on the path this table CAN reach.
        c_refuses(
            "unannotate",
            &["unannotate", "1", "not-a-real-annotation-id"],
            4,
        ),
        // Add before search so the search case has a doc to find; the shared
        // store carries both forward.
        c(
            "memory",
            &["memory", "add", "Guard doc", "the guard needle body"],
        ),
        c("memory", &["memory", "search", "needle"]),
        // Every `note` form prints the API result under `--json` (D241).
        c("note", &["note", "read https://example.com later"]),
        c("note", &["note", "a second note"]),
        c("note", &["note", "1"]),
        c(
            "note",
            &["note", "1", "edit", "read https://example.com today"],
        ),
        c("note", &["note", "1", "archive"]),
        c("note", &["note", "1", "unarchive"]),
        c("note", &["note", "1", "promote", "memory"]),
        c("note", &["note", "2", "rm"]),
        c("notes", &["notes", "--all"]),
        // The shell claims as `user`, so the `start` after it is the holder's
        // own; released again so no later case meets a claim (D236).
        c("claim", &["claim", "1"]),
        c("release", &["release", "1"]),
        c("start", &["start", "1"]),
        c("stop", &["stop", "1"]),
        c(
            "adjust",
            &["adjust", "1", "+30m", "--reason", "forgot to start"],
        ),
        // `untag` follows `tag` and names the tag `tag` just wrote: removing a
        // tag the task does not have is exit 4 by design, and this guard needs a
        // successful run to have any output to judge.
        c("tag", &["tag", "1", "guardtag"]),
        c("untag", &["untag", "1", "guardtag"]),
        // Directly after `untag`, and that placement is the case: `undo` takes
        // no arguments and reverses whatever the newest event happens to be, so
        // the only way to drive it deterministically is to run it where the
        // preceding case has just written something undoable. It puts
        // `guardtag` back, which no later case reads.
        c("undo", &["undo"]),
        c("history", &["history", "1"]),
        c("dep", &["dep", "1", "2"]),
        c("undep", &["undep", "1", "2"]),
        c("why", &["why", "1"]),
        c("next", &["next"]),
        // Driven as an ordinary case, NOT a `c_refuses` like `pick` below, and
        // that difference is the verb's whole point: `--json dashboard` opens
        // no screen, so a piped stdout is not an obstacle to it. This guard is
        // therefore the one thing that exercises the dashboard's entire data
        // layer — every mapper, the projects join, the burndown — end to end
        // without a terminal.
        c("dashboard", &["dashboard"]),
        // The one command in the table that cannot succeed here — see
        // `Case::refuses_with`. Exit 2 is `bad_request`, the same code
        // `config edit` gives a piped stdout.
        c_refuses("pick", &["pick"], 2),
        c("projects", &["projects"]),
        c("use", &["use", "guardproj"]),
        // `archive` needs a project of its own: archiving `guardproj` would
        // clear the default this store's later cases run against, and the
        // question here is only whether the verb honours `--json`.
        c("init", &["init", "guardretired"]),
        c("archive", &["archive", "guardretired"]),
        c("unarchive", &["unarchive", "guardretired"]),
        c("done", &["done", "1"]),
        c("cancel", &["cancel", "2"]),
        c("reopen", &["reopen", "2"]),
        // D238: three proposals (3, 4, 5), the inbox, and each way out of it.
        c("add", &["add", "proposal one", "--triage"]),
        c("add", &["add", "proposal two", "--triage"]),
        c(
            "add",
            &[
                "add",
                "proposal three",
                "--triage",
                "--discovered-from",
                "1",
            ],
        ),
        c("triage", &["triage"]),
        c("accept", &["accept", "3"]),
        c("decline", &["decline", "4", "--reason", "not now"]),
        c("duplicate", &["duplicate", "5", "--of", "1"]),
        c("report", &["report"]),
        // Dry-run by design: this guard only judges the --json shape, and the
        // shared store carries no log-parse measurement to repair anyway.
        c("tokens", &["tokens", "recompute"]),
        c("export", &["export"]),
        c("config", &["config", "list"]),
        c("theme", &["theme", "list"]),
        c("chart", &["chart", "throughput"]),
        c("docs", &["docs", "--no-open", "--stdout"]),
        c("completions", &["completions", "bash"]),
        // `--list` only reads, and `--home` keeps it off the developer's own
        // `~/.claude`; installing is `tests/setup.rs`'s business.
        c("setup", &["setup", "--list", "--home", "SETUP_HOME"]),
        // `closed` only adds a note, so no later case sees a status it moved.
        c("git", &["git", "event", "closed", "--branch", "task/1-x"]),
        c_fresh("import", &["import", "IMPORT_FILE"]),
        // `--status` only reads: no connector is set up in this store's
        // config, so it answers `set_up: false` without running one. Syncing
        // for real is `tests/sync.rs`'s business.
        c("sync", &["sync", "--status"]),
    ];
    raw.into_iter()
        .map(|case| {
            let args = case
                .args
                .iter()
                .map(|a| match *a {
                    "IMPORT_FILE" => format!("{tmp}/roundtrip.json"),
                    "SETUP_HOME" => format!("{tmp}/home"),
                    other => other.to_string(),
                })
                .collect();
            (case, args)
        })
        .collect()
}

/// The list of commands this file must cover comes from clap itself.
#[test]
fn every_command_is_either_covered_or_a_declared_carve_out() {
    let covered: Vec<&str> = cases("x").into_iter().map(|(c, _)| c.verb).collect();
    let carved: Vec<&str> = tasqx_cli::JSON_CARVE_OUTS.iter().map(|(n, _)| *n).collect();

    for name in tasqx_cli::subcommand_names() {
        assert!(
            covered.contains(&name.as_str()) || carved.contains(&name.as_str()),
            "new subcommand `{name}` is neither driven by this guard nor on the \
             declared --json carve-out list (tasqx_cli::JSON_CARVE_OUTS). Either \
             give it a case here or record why it may ignore --json."
        );
    }
    // And the carve-out list may not name a command that no longer exists.
    let real = tasqx_cli::subcommand_names();
    for (name, _) in tasqx_cli::JSON_CARVE_OUTS {
        assert!(
            real.contains(&name.to_string()),
            "carve-out `{name}` is not a real subcommand"
        );
    }
}

/// The guard proper: `--json <cmd>` must put JSON on stdout, for every command
/// that is not a declared carve-out.
#[test]
fn every_non_carved_command_emits_json() {
    // BOTH orders, each against its OWN store: most of these cases mutate, so a
    // second pass over one store would hit `already exists` / `already done` and
    // the guard would be judging error text instead of the flag.
    for (tag, flag_first) in [("emits-front", true), ("emits-back", false)] {
        let (cfg, db) = scratch(tag);
        let tmp = cfg.to_string_lossy().replace('\\', "/");
        // The import fixture is exported from a SEPARATE store, so importing it
        // is a clean insert rather than a re-import of ids already present.
        let (dcfg, ddb) = scratch(&format!("{tag}-donor"));
        bin(&dcfg, &ddb)
            .args(["init", "donorproj"])
            .output()
            .expect("donor init");
        bin(&dcfg, &ddb)
            .args(["add", "donated thing"])
            .output()
            .expect("donor add");
        let donated = bin(&dcfg, &ddb)
            .args(["export"])
            .output()
            .expect("donor export");
        std::fs::write(format!("{tmp}/roundtrip.json"), &donated.stdout).expect("write fixture");

        for (i, (case, args)) in cases(&tmp).into_iter().enumerate() {
            let mut own = db.clone();
            if case.fresh_store {
                // The pid keeps concurrent test processes off one another's store.
                own.set_file_name(format!(
                    "tasqx-json-{tag}-case{i}-{}.db",
                    std::process::id()
                ));
                let _ = std::fs::remove_file(&own);
            }
            let mut cmd = bin(&cfg, &own);
            // `--json` is a global flag; a guard that only ever puts it in front
            // would miss a command that only looks at one position.
            if flag_first {
                cmd.arg("--json");
            }
            cmd.args(&args);
            if !flag_first {
                cmd.arg("--json");
            }
            let out = cmd.output().unwrap_or_else(|e| panic!("run {args:?}: {e}"));
            let stdout = String::from_utf8_lossy(&out.stdout);
            if let Some(code) = case.refuses_with {
                // Not "it failed somehow": the exact code, plus a stdout that
                // carries nothing but the `{"ok":false,...}` envelope (#194) —
                // never raw escape bytes. A TUI that starts anyway writes
                // `\x1b[?1049h` into the captured pipe and then blocks on a
                // key that never comes, which looks like a hang rather than a
                // refusal, so the escape check still catches that failure
                // mode even though a refusal is no longer silent on stdout.
                assert_eq!(
                    out.status.code(),
                    Some(code),
                    "`tasqx --json {}` must refuse with exit {code}: {}",
                    args.join(" "),
                    String::from_utf8_lossy(&out.stderr)
                );
                assert!(
                    !stdout.contains('\u{1b}'),
                    "a refused command wrote raw terminal escapes to a piped stdout: {stdout:?}"
                );
                let v: serde_json::Value = serde_json::from_str(&stdout).unwrap_or_else(|e| {
                    panic!(
                        "`tasqx --json {}` refused but did not emit the error envelope on \
                         stdout ({e}): {stdout:?}",
                        args.join(" ")
                    )
                });
                assert_eq!(
                    v["ok"],
                    false,
                    "`tasqx --json {}` refusal envelope: {v}",
                    args.join(" ")
                );
                continue;
            }
            assert!(
                out.status.success(),
                "`tasqx --json {}` must succeed for the guard to judge its output: {}",
                args.join(" "),
                String::from_utf8_lossy(&out.stderr)
            );
            serde_json::from_str::<serde_json::Value>(&stdout).unwrap_or_else(|e| {
                panic!(
                    "`{}` ({}) ignored --json (DESIGN.md line 19). stdout was not JSON ({e}): {}",
                    args.join(" "),
                    case.verb,
                    stdout.chars().take(200).collect::<String>()
                )
            });
        }
    }
}

/// The sharpest single case from the report: one command, two output modes, two
/// different answers to the same flag.
#[test]
fn report_honours_json_in_both_of_its_output_modes() {
    let (cfg, db) = scratch("report-modes");
    bin(&cfg, &db).args(["init", "p"]).output().expect("init");
    bin(&cfg, &db).args(["add", "t"]).output().expect("add");
    let html = cfg.join("r.html");

    let text = bin(&cfg, &db)
        .args(["--json", "report"])
        .output()
        .expect("report");
    let doc = bin(&cfg, &db)
        .args(["--json", "report", "--html", "--out"])
        .arg(&html)
        .output()
        .expect("report --html");

    for (label, out) in [("report", &text), ("report --html", &doc)] {
        serde_json::from_slice::<serde_json::Value>(&out.stdout).unwrap_or_else(|e| {
            panic!(
                "`{label}` ignored --json ({e}): {}",
                String::from_utf8_lossy(&out.stdout)
            )
        });
    }
    // The HTML mode's machine-relevant fact is where the file landed.
    let v: serde_json::Value = serde_json::from_slice(&doc.stdout).expect("json");
    assert_eq!(
        v["path"].as_str().map(|p| p.replace('\\', "/")),
        Some(html.to_string_lossy().replace('\\', "/")),
        "the JSON must name the path the report was written to: {v}"
    );
}

/// Two spellings of one write must return one shape. `theme set X` and
/// `config set theme.name X` are the same operation; before the fix one printed
/// prose and the other printed JSON.
#[test]
fn theme_set_and_config_set_agree_under_json() {
    let (cfg, db) = scratch("alias");
    let a = bin(&cfg, &db)
        .args(["--json", "theme", "set", "dracula"])
        .output()
        .expect("theme set");
    let b = bin(&cfg, &db)
        .args(["--json", "config", "set", "theme.name", "dracula"])
        .output()
        .expect("config set");

    let ja: serde_json::Value = serde_json::from_slice(&a.stdout).unwrap_or_else(|e| {
        panic!(
            "`theme set` ignored --json ({e}): {}",
            String::from_utf8_lossy(&a.stdout)
        )
    });
    let jb: serde_json::Value = serde_json::from_slice(&b.stdout).expect("config set json");
    assert_eq!(ja, jb, "one write, two spellings, one JSON shape");
}

/// A carve-out must be a deliberate, documented decision — not the absence of
/// one. Every listed command carries a reason, and the reason is what a future
/// reader will weigh when they wonder why the contract has a hole in it.
///
/// The reason is also what `--json` prints on stderr when it reaches a
/// carve-out, so each one is driven through the binary and its note checked
/// word for word. `daemon` is the one left out: it serves until interrupted.
/// The rest end on their own here — EOF on stdin, or `watch` and `board`
/// refusing `--no-daemon`. None of them can reach the real store, daemon or config:
/// `TASQX_DB` and `TASQX_CONFIG_DIR` point at scratch, `watch` refuses before
/// it resolves a socket, and an ambient `TASQX_SOCK` is removed so `api` and
/// `mcp serve` never probe a developer's daemon for their mismatch note.
#[test]
fn every_carve_out_states_its_reason() {
    for (name, why) in tasqx_cli::JSON_CARVE_OUTS {
        assert!(
            why.len() > 20,
            "carve-out `{name}` needs a real reason, got {why:?}"
        );
    }

    let driven: &[(&str, &[&str])] = &[
        ("about", &["about"]),
        ("api", &["api"]),
        ("mcp", &["mcp", "serve"]),
        ("watch", &["watch"]),
        ("board", &["board"]),
        ("manual", &["manual"]),
        // Words where a ref belongs are refused before any agent or store.
        ("work", &["work", "not a ref"]),
        // Outside a work session it reads nothing and exits at once.
        ("hook", &["hook", "claude"]),
    ];
    let mut names: Vec<&str> = driven.iter().map(|(n, _)| *n).chain(["daemon"]).collect();
    let mut carved: Vec<&str> = tasqx_cli::JSON_CARVE_OUTS.iter().map(|(n, _)| *n).collect();
    names.sort_unstable();
    carved.sort_unstable();
    assert_eq!(names, carved, "drive every new carve-out here too");

    let (cfg, db) = scratch("carve-out-notes");
    for (name, args) in driven {
        let why = tasqx_cli::JSON_CARVE_OUTS
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, why)| *why)
            .unwrap();
        let out = bin(&cfg, &db)
            .env_remove("TASQX_SOCK")
            .arg("--json")
            .args(*args)
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap_or_else(|e| panic!("run `tasqx --json {name}`: {e}"));
        let err = String::from_utf8_lossy(&out.stderr);
        let note = format!("note: `{name}` does not honour --json — {why}");
        assert!(
            err.lines().any(|l| l == note),
            "`tasqx --json {name}` must print {note:?} on stderr, got:\n{err}"
        );
    }
}
