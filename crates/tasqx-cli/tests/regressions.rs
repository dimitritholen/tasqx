//! End-to-end guards for bugs found by using the tool, not by reading it.
//!
//! The first three reproduced as real sessions: a typo'd theme name that was
//! answered with a theme the user did not ask for, a wrong-typed config value
//! that `config` refused to mention, and a saved theme with nothing pointing at
//! the one command that makes it visible. The file has long since grown past
//! them — argv escaping and quoting, filter spellings, date bounds, table
//! alignment when a title is not ASCII — and anything else found by using the
//! tool belongs here too; this is not a theme-and-config file.
//!
//! They all run the real binary because every one of them is about what reaches
//! a terminal — exit code, stdout, stderr — which is the surface a unit test
//! cannot see. For the argv cases the binary is load-bearing twice over: a
//! hand-built `Vec` of arguments in a unit test would encode the very splitting
//! the test exists to check.

mod common;

#[cfg(unix)]
use common::StubDaemon;
use std::path::PathBuf;
use std::process::Command;

fn fresh_config_dir(tag: &str) -> PathBuf {
    let p = common::scratch(&format!("reg-{tag}"));
    let _ = std::fs::remove_file(db_path(tag));
    p
}

fn bin(tag: &str, dir: &std::path::Path) -> Command {
    common::bin(dir, &db_path(tag))
}

fn db_path(tag: &str) -> PathBuf {
    let mut db = std::env::temp_dir();
    db.push(format!("tasqx-reg-{tag}-{}.db", std::process::id()));
    db
}

/// `bin()` must be daemon-proof, or most of this file is a lottery.
///
/// The config dir and `TASQX_DB` above only isolate the IN-PROCESS engine.
/// `open_backend` prefers a reachable daemon, and the remote path never looks
/// at `TASQX_DB` — so with a daemon on the default socket (the tool's own
/// recommended mode) every `init`, `add` and `import` in this file wrote into
/// the developer's live store, and the assertions afterwards judged that store
/// instead of the fixture's. `json_contract.rs` and `required_strings.rs`
/// already pass `--no-daemon` for exactly this reason; this file did not.
///
/// Asserted as an observable outcome rather than by inspecting the argv, so it
/// keeps biting whatever spelling the isolation is eventually written in.
#[cfg(unix)]
#[test]
fn the_fixture_ignores_a_reachable_daemon() {
    let dir = fresh_config_dir("stub-daemon");
    let db = db_path("stub-daemon");
    let _ = std::fs::remove_file(&db);
    let stub = StubDaemon::start("stub-daemon");

    let out = bin("stub-daemon", &dir)
        .env("TASQX_SOCK", &stub.addr)
        .args(["init", "Kelder"])
        .output()
        .expect("run init");

    assert!(
        out.status.success(),
        "`init` must not route to the daemon: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        db.exists(),
        "the project went somewhere other than the fixture's own store at {}",
        db.display()
    );
}

/// `tasqx theme show <unknown>` printed the DEFAULT theme and exited 0.
///
/// `theme::load` falls back to the default for an unknown name, which is right
/// on the render path — a bad theme must never fail a task capture — but wrong
/// for the one command whose entire job is showing you the theme you named. A
/// user who typed `gruvbux` was shown nord, told nothing, and had no way to
/// tell the difference from a theme that simply looks like nord.
#[test]
fn theme_show_rejects_an_unknown_name() {
    let dir = fresh_config_dir("show-unknown");
    let out = bin("show-unknown", &dir)
        .args(["theme", "show", "geen-thema-xyz"])
        .output()
        .expect("run theme show");

    assert_eq!(
        out.status.code(),
        Some(2),
        "an unknown theme must be bad_request, like `theme set`"
    );
    assert!(
        out.stdout.is_empty(),
        "a rejected name must not print a theme the user did not ask for: {}",
        String::from_utf8_lossy(&out.stdout)
    );
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("geen-thema-xyz"),
        "the message must name the typo: {err}"
    );
    assert!(
        err.contains("tasqx theme list"),
        "and the way to find the real names: {err}"
    );
}

/// The valid case must keep working — a guard that rejects everything would
/// pass the assertions above while breaking the command outright.
#[test]
fn theme_show_still_renders_a_known_name() {
    let dir = fresh_config_dir("show-known");
    let out = bin("show-known", &dir)
        .args(["theme", "show", "gruvbox"])
        .output()
        .expect("run theme show");

    assert!(out.status.success(), "a real theme must still render");
    let s = String::from_utf8_lossy(&out.stdout);
    assert!(s.contains("Theme: gruvbox"), "{s}");
    assert!(
        s.contains("urgency.ramp"),
        "the full role list must still print: {s}"
    );
}

/// `theme show` with no argument shows the ACTIVE theme and must not be
/// validated into failing. It takes a different branch, and a validator hoisted
/// above the match would reject the empty name and break the command's most
/// common form.
#[test]
fn theme_show_without_a_name_still_works() {
    let dir = fresh_config_dir("show-bare");
    let out = bin("show-bare", &dir)
        .args(["theme", "show"])
        .output()
        .expect("run theme show");

    assert!(out.status.success(), "the bare form must keep working");
    assert!(String::from_utf8_lossy(&out.stdout).contains("Theme: slate"));
}

/// A value of the wrong TYPE in `config.toml` was silently ignored.
///
/// D25 made `config` loud about a MALFORMED file, but `name = 42` parses fine —
/// it is only the declared kind that disagrees — so `config get theme.name`
/// answered `nord` with no word about the line the user had just edited. That
/// is the same confusion D25 set out to kill, one layer down: the user is told
/// they never set the value while the file plainly says they did.
///
/// A warning, not an error: the file parses and every other key in it is still
/// usable, so failing the command would break `config list` — the command you
/// run to diagnose exactly this — over one bad line, and would take a
/// scriptable stdout with it.
#[test]
fn config_get_warns_about_a_wrong_typed_value() {
    let dir = fresh_config_dir("wrong-type");
    std::fs::write(dir.join("config.toml"), "[theme]\nname = 42\n").unwrap();

    let out = bin("wrong-type", &dir)
        .args(["config", "get", "theme.name"])
        .output()
        .expect("run config get");

    assert!(
        out.status.success(),
        "a wrong-typed value must not fail the command"
    );
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).trim(),
        "slate",
        "stdout stays the usable default, so `$(tasqx config get ...)` still works"
    );
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("theme.name"),
        "the warning must name the key: {err}"
    );
    assert!(err.contains("string"), "and the declared type: {err}");
    assert!(
        err.contains("integer"),
        "and what was actually found: {err}"
    );
}

/// `config list` must survive the same file. Reporting the mismatch as an error
/// would abort the one command that shows every key at once — the command you
/// reach for to find which line is wrong.
#[test]
fn config_list_still_reports_every_setting_despite_a_bad_line() {
    let dir = fresh_config_dir("wrong-type-list");
    std::fs::write(dir.join("config.toml"), "[theme]\nname = 42\n").unwrap();

    let out = bin("wrong-type-list", &dir)
        .args(["config", "list"])
        .output()
        .expect("run config list");

    assert!(
        out.status.success(),
        "one bad line must not abort the whole listing"
    );
    let s = String::from_utf8_lossy(&out.stdout);
    assert!(s.contains("theme.name"), "{s}");
    assert!(
        s.contains("tokens.enabled"),
        "the other keys are still readable: {s}"
    );
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("expected string"),
        "and still warned about"
    );
}

/// The same value read by every OTHER command must stay silent.
///
/// The fallback in `toml_value` is on the path of every task capture; a
/// warning there would put this text in front of someone typing `tasqx add`,
/// which is precisely the noise the silent path exists to avoid.
#[test]
fn a_wrong_typed_value_stays_silent_outside_config() {
    let dir = fresh_config_dir("wrong-type-quiet");
    std::fs::write(dir.join("config.toml"), "[theme]\nname = 42\n").unwrap();

    let out = bin("wrong-type-quiet", &dir)
        .args(["theme", "list"])
        .output()
        .expect("run theme list");

    assert!(out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        !err.contains("theme.name"),
        "the render path must not warn; only `tasqx config` asks about the file: {err}"
    );
}

/// A well-typed value must not be warned about — a mismatch check that fired on
/// every read would pass the assertions above and make `config` unusable.
#[test]
fn config_get_is_silent_about_a_well_typed_value() {
    let dir = fresh_config_dir("right-type");
    std::fs::write(dir.join("config.toml"), "[theme]\nname = \"gruvbox\"\n").unwrap();

    let out = bin("right-type", &dir)
        .args(["config", "get", "theme.name"])
        .output()
        .expect("run config get");

    assert!(out.status.success());
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "gruvbox");
    assert!(
        String::from_utf8_lossy(&out.stderr).is_empty(),
        "a value of the declared type is not a problem and must print nothing"
    );
}

/// #197 — a mistyped `--theme`/`$TASQX_THEME` fell straight to the built-in
/// default, skipping the `config.toml` layer entirely. D9's own chain is
/// `--flag` -> `$TASQX_*` -> `config.toml` -> default; a layer that misses
/// must fall through to the NEXT layer, not to the bottom.
#[test]
fn a_rejected_theme_flag_falls_through_to_config_toml_not_the_default() {
    let dir = fresh_config_dir("theme-fallthrough");
    std::fs::write(dir.join("config.toml"), "[theme]\nname = \"gruvbox\"\n").unwrap();

    let out = bin("theme-fallthrough", &dir)
        .args(["--theme", "gruvbx", "config", "get", "theme.name"])
        .output()
        .expect("run config get");
    assert!(out.status.success());
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).trim(),
        "gruvbox",
        "a rejected --theme must fall through to config.toml, not to the default"
    );
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("gruvbx"),
        "the warning must still fire, naming the typo"
    );

    let out = bin("theme-fallthrough", &dir)
        .args(["--theme", "gruvbx", "config", "list"])
        .output()
        .expect("run config list");
    let s = String::from_utf8_lossy(&out.stdout);
    assert!(
        s.lines().any(|l| l.contains("theme.name")
            && l.contains("gruvbox")
            && l.contains("config.toml")),
        "SOURCE must credit config.toml, not default: {s}"
    );

    // Same fall-through for $TASQX_THEME.
    let out = bin("theme-fallthrough", &dir)
        .env("TASQX_THEME", "gruvbx")
        .args(["config", "get", "theme.name"])
        .output()
        .expect("run config get");
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).trim(),
        "gruvbox",
        "the same fall-through applies to $TASQX_THEME"
    );
}

/// #192 — an unparseable `config.toml` was silent on every command except
/// `config get`/`config list`, which read the file strictly for their own
/// reasons (`file_value`). `list`, `add` and every other verb exited 0 with
/// EMPTY stderr while the theme, dashboard panels, notify/otlp settings and
/// idle timeout all quietly reverted to their defaults.
#[test]
fn a_broken_config_toml_warns_on_every_command() {
    let dir = fresh_config_dir("broken-cfg");
    // An unclosed table: not valid TOML at all.
    std::fs::write(dir.join("config.toml"), "[theme\nname = \"nord\"\n").unwrap();

    for args in [["list"].as_slice(), ["add", "cfgtest"].as_slice()] {
        let out = bin("broken-cfg", &dir)
            .args(args)
            .output()
            .expect("run tasqx");
        assert!(
            out.status.success(),
            "{args:?}: a broken config must not block a task capture: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(
            err.contains("config.toml") && err.contains("not valid TOML"),
            "{args:?}: must warn about the broken file, same as `config get` already does: {err}"
        );
    }
}

/// #192 — a MISSPELLED key (parse-clean TOML, but a key no setting owns) was
/// silent absolutely everywhere, including `config list` — the one command
/// whose whole job is showing what tasqx thinks the settings are. Coercion
/// only rejects a wrong-TYPED value (already warned, see the tests above); an
/// unknown key is never read in the first place, so nothing noticed it.
#[test]
fn a_misspelled_config_key_warns_from_config_list() {
    let dir = fresh_config_dir("misspelled-key");
    std::fs::write(
        dir.join("config.toml"),
        "[theme]\nnmae = \"nord\"\n[dashboard]\nwindw = \"month\"\n",
    )
    .unwrap();

    let out = bin("misspelled-key", &dir)
        .args(["config", "list"])
        .output()
        .expect("run config list");

    assert!(
        out.status.success(),
        "one bad key must not abort the listing"
    );
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("theme.nmae"),
        "must name the misspelled key: {err}"
    );
    assert!(
        err.contains("dashboard.windw"),
        "and the other one, independently: {err}"
    );
}

/// #193 — a malformed user theme file was listed as available, silently
/// ignored by `--theme`/`$TASQX_THEME` (unlike an outright unknown NAME,
/// which already warns), and `theme show broken` answered with a DIFFERENT
/// theme's data printed under the requested name — the worst of the three,
/// since it reports success while showing the user a theme they did not ask
/// for. Completes D46 ("A malformed user theme file produces a diagnostic
/// instead of a silent fall-back, and `theme show` treats it as fatal"),
/// whose `theme::FileOutcome`/`load_reporting` were built but never wired to
/// a caller.
#[test]
fn a_broken_user_theme_file_is_marked_and_never_silently_substituted() {
    let dir = fresh_config_dir("broken-theme");
    std::fs::create_dir_all(dir.join("themes")).unwrap();
    std::fs::write(
        dir.join("themes").join("broken.toml"),
        "name = \"broken\"\n[roles\n",
    )
    .unwrap();

    // `theme list` must mark the file as unusable, not offer it plain.
    let out = bin("broken-theme", &dir)
        .args(["theme", "list"])
        .output()
        .expect("run theme list");
    let s = String::from_utf8_lossy(&out.stdout);
    assert!(
        s.contains("broken") && s.contains("parse error"),
        "an unloadable file must be marked broken in the listing: {s}"
    );

    // `theme show broken` must refuse outright — never print another theme's
    // data under the name the user asked for.
    let out = bin("broken-theme", &dir)
        .args(["theme", "show", "broken"])
        .output()
        .expect("run theme show");
    assert_eq!(
        out.status.code(),
        Some(2),
        "a broken theme file must be a bad_request, like an unknown name"
    );
    assert!(
        out.stdout.is_empty(),
        "must not print a theme the user did not ask for: {}",
        String::from_utf8_lossy(&out.stdout)
    );
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("broken"), "{err}");

    // Nor can it be chosen: it was saved, and every later command drew
    // another theme under its name (D323).
    for set in [
        &["config", "set", "theme.name", "broken"][..],
        &["theme", "set", "broken"],
    ] {
        let out = bin("broken-theme", &dir).args(set).output().expect("set");
        let err = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(2), "{set:?}: {err}");
        assert!(err.contains("cannot be used"), "{set:?}: {err}");
        let kept = std::fs::read_to_string(dir.join("config.toml")).unwrap_or_default();
        assert!(!kept.contains("broken"), "{set:?} saved it: {kept}");
    }

    // `--theme broken` (the render path) must warn on stderr, the way an
    // unknown NAME already does — but must still run the command; a broken
    // theme must never block a task capture.
    let out = bin("broken-theme", &dir)
        .args(["--theme", "broken", "list"])
        .output()
        .expect("run list");
    assert!(
        out.status.success(),
        "a broken theme must not fail an ordinary command"
    );
    assert!(
        !String::from_utf8_lossy(&out.stderr).is_empty(),
        "the render path must warn about a broken theme file, matching --theme <unknown>"
    );
}

/// #236.2: `daemon.idle_timeout` is stored and read in minutes, but nothing in
/// `config` says so — `config get`/`config set`/`config list` all show the
/// bare number, and the unit is discoverable only by reading the daemon's own
/// startup banner. `tasqx config describe <key>` is the answer: it prints the
/// registry's own description (which already spells out the unit in prose)
/// without touching `config get`'s stdout contract (scripts run
/// `$(tasqx config get daemon.idle_timeout)` and must keep getting a bare
/// value back).
#[test]
fn config_describe_names_the_unit_of_a_minutes_setting() {
    let dir = fresh_config_dir("describe-idle");

    let out = bin("describe-idle", &dir)
        .args(["config", "describe", "daemon.idle_timeout"])
        .output()
        .expect("run config describe");

    assert!(
        out.status.success(),
        "config describe: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("daemon.idle_timeout"),
        "must name the key: {stdout}"
    );
    assert!(
        stdout.to_lowercase().contains("minutes"),
        "must name the unit a bare `0`/`5` gives no hint of: {stdout}"
    );
    assert!(
        stdout.contains("0"),
        "must show the default a reader would otherwise have to look up: {stdout}"
    );

    // `config get` itself must be completely unaffected — its stdout is a
    // script's `$(...)` value, not a place for prose.
    let get = bin("describe-idle", &dir)
        .args(["config", "get", "daemon.idle_timeout"])
        .output()
        .expect("run config get");
    assert_eq!(String::from_utf8_lossy(&get.stdout).trim(), "0");
}

/// Saving a theme said nothing about where to see it.
///
/// The user picked gruvbox in `config edit`, it wrote correctly, and they came
/// back asking where they were supposed to notice. tasqx's normal output
/// carries only a few coloured accents, so `tasqx list` barely changes; the
/// command that DOES show the difference is `tasqx theme show`, and nothing
/// pointed at it. Asserted on both non-interactive write paths — `config edit`
/// is a TUI and is covered by a unit test on the same shared helper — because a
/// pointer on one path and not the others is how these three drifted before.
#[test]
fn saving_a_theme_points_at_theme_show() {
    let dir = fresh_config_dir("pointer");

    let set = bin("pointer", &dir)
        .args(["theme", "set", "gruvbox"])
        .output()
        .expect("run theme set");
    assert!(set.status.success());
    let s = String::from_utf8_lossy(&set.stdout);
    assert!(
        s.contains("theme.name = gruvbox"),
        "the confirmation must still name the write: {s}"
    );
    assert!(
        s.contains("tasqx theme show"),
        "`theme set` must point at the preview: {s}"
    );

    let cfg = bin("pointer", &dir)
        .args(["config", "set", "theme.name", "dracula"])
        .output()
        .expect("run config set");
    assert!(cfg.status.success());
    let c = String::from_utf8_lossy(&cfg.stdout);
    assert!(c.contains("theme.name = dracula"), "{c}");
    assert!(
        c.contains("tasqx theme show"),
        "`config set theme.name` must point at it too: {c}"
    );
}

/// The pointer is for themes only. A non-theme setting that grew a "see it with
/// `tasqx theme show`" line would be actively wrong, and a helper that appended
/// unconditionally would satisfy the test above.
#[test]
fn saving_a_non_theme_setting_says_nothing_about_theme_show() {
    let dir = fresh_config_dir("pointer-other");
    let out = bin("pointer-other", &dir)
        .args(["config", "set", "tokens.enabled", "true"])
        .output()
        .expect("run config set");

    assert!(out.status.success());
    let s = String::from_utf8_lossy(&out.stdout);
    assert!(s.contains("tokens.enabled = true"), "{s}");
    assert!(
        !s.contains("theme show"),
        "tokens.enabled has nothing to do with themes: {s}"
    );
}

/// `--json` consumers must not receive the pointer. It is guidance for a human
/// reading a terminal; a script parsing `{"key":..., "value":...}` would choke
/// on a trailing line of prose.
#[test]
fn the_pointer_stays_out_of_json_output() {
    let dir = fresh_config_dir("pointer-json");
    let out = bin("pointer-json", &dir)
        .args(["--json", "config", "set", "theme.name", "gruvbox"])
        .output()
        .expect("run config set --json");

    assert!(out.status.success());
    let s = String::from_utf8_lossy(&out.stdout);
    let v: serde_json::Value = serde_json::from_str(&s).expect("valid JSON");
    assert_eq!(v["value"], "gruvbox");
    assert!(!s.contains("theme show"), "the hint is human-only: {s}");
}

/// `tasqx --version` printed `0.1.0` from a binary six bug-fixes behind HEAD.
///
/// Found by using the tool: an installed `~/.cargo/bin/tasqx` was two commits
/// stale, and `--version` reported the same string as a build from HEAD because
/// nothing bumps `CARGO_PKG_VERSION` between releases. Only the file's mtime
/// gave it away. `build.rs` now stamps the commit in, so the question is
/// answerable from the binary alone.
///
/// The assertion compares against the real repository rather than against
/// another constant in this crate — a version string checked against a version
/// string would prove only that two copies agree. The `-dirty` suffix is
/// deliberately NOT asserted: cargo re-runs `build.rs` when `.git` moves, not
/// when an unstaged edit appears, so the suffix can legitimately lag. The
/// commit id cannot, and it is the half that answers the staleness question.
#[test]
fn version_names_the_commit_it_was_built_from() {
    let out = common::bin_isolated()
        .arg("--version")
        .output()
        .expect("run --version");
    assert!(out.status.success());
    let s = String::from_utf8_lossy(&out.stdout);

    assert!(
        s.contains(env!("CARGO_PKG_VERSION")),
        "the crate version must survive: {s}"
    );
    assert!(
        s.trim() != format!("tasqx {}", env!("CARGO_PKG_VERSION")),
        "a bare crate version is the bug: {s}"
    );

    match Command::new("git")
        .args(["rev-parse", "--short=12", "HEAD"])
        .output()
    {
        Ok(g) if g.status.success() => {
            let sha = String::from_utf8_lossy(&g.stdout).trim().to_string();
            assert!(
                s.contains(&sha),
                "must name the actual HEAD commit {sha}: {s}"
            );
        }
        // No git, no checkout: `unknown` is the honest answer and the build
        // must still have produced a binary rather than failing outright.
        _ => assert!(
            s.contains("unknown"),
            "without git the id must be `unknown`: {s}"
        ),
    }
}

/// `tasqx import` on a wrong-shaped JSON file said `Imported 0 task(s)` and
/// exited 0.
///
/// The verb accepts two shapes — a bare array (what `export` writes) and
/// `{"tasks":[...]}` — and everything else fell through a `_ =>` arm that
/// substituted an empty array. The engine then imported nothing, successfully.
/// So the one command whose whole job is moving a store between machines
/// answered a truncated, renamed, or half-written document with success, and a
/// restore script had no signal at all that the data never arrived.
///
/// Not-JSON and an empty file already reported `invalid JSON` at exit 2; they
/// are pinned here too because the fix rewrites the arm right next to them.
#[test]
fn import_refuses_a_wrong_shaped_document() {
    let dir = fresh_config_dir("import-shape");
    let mut scratch = std::env::temp_dir();
    scratch.push(format!("tasqx-import-shape-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch).expect("create scratch dir");

    // (contents, the substring the message must name)
    let cases = [
        (r#"{"nope":1}"#, "tasks"),
        (r#""just a string""#, "string"),
        ("42", "number"),
        ("", "invalid JSON"),
        ("not json", "invalid JSON"),
    ];
    for (i, (body, needle)) in cases.iter().enumerate() {
        let path = scratch.join(format!("case{i}.json"));
        std::fs::write(&path, body).expect("write case file");
        let out = bin("import-shape", &dir)
            .arg("import")
            .arg(&path)
            .output()
            .expect("run import");

        assert_eq!(
            out.status.code(),
            Some(2),
            "`{body}` must be a bad_request, not a silent success"
        );
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(
            !stdout.contains("Imported"),
            "`{body}` must not report an import: {stdout}"
        );
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(
            err.starts_with("error [bad_request]: "),
            "must use the shared error format: {err}"
        );
        assert!(
            err.contains(needle),
            "`{body}` must be explained by naming `{needle}`: {err}"
        );
    }
}

/// A task parked behind a future `wait` never came back.
///
/// `tasqx add x wait:2027-01-01` files the task in `backlog`, out of the default
/// view — correct. But moving the wait into the *past* left it in `backlog` and
/// still absent from `list`: the transition DESIGN specifies
/// (`backlog --> pending: wait/schedule reached`) existed nowhere, and `modify`
/// cannot set a status, so nothing the user could type released it. This runs
/// the real binary because "absent from `tasqx list`" is the whole bug.
#[test]
fn a_wait_that_has_passed_brings_the_task_back_into_list() {
    let dir = fresh_config_dir("wait-release");
    let add = bin("wait-release", &dir)
        .args(["add", "waiter", "wait:2999-01-01"])
        .output()
        .expect("run add");
    assert!(
        add.status.success(),
        "add failed: {}",
        String::from_utf8_lossy(&add.stderr)
    );
    assert!(
        String::from_utf8_lossy(&add.stdout).contains("backlog"),
        "a future wait must still park the task in the backlog"
    );

    let listed = bin("wait-release", &dir)
        .arg("list")
        .output()
        .expect("run list");
    assert!(
        String::from_utf8_lossy(&listed.stdout).contains("No tasks match"),
        "while the wait is ahead the task stays out of the default view"
    );

    let modified = bin("wait-release", &dir)
        .args(["modify", "1", "wait:2020-01-01"])
        .output()
        .expect("run modify");
    assert!(
        modified.status.success(),
        "modify failed: {}",
        String::from_utf8_lossy(&modified.stderr)
    );

    let listed = bin("wait-release", &dir)
        .arg("list")
        .output()
        .expect("run list");
    let stdout = String::from_utf8_lossy(&listed.stdout);
    assert!(
        stdout.contains("waiter"),
        "a passed wait must return the task to `list`: {stdout}"
    );

    let shown = bin("wait-release", &dir)
        .args(["show", "1"])
        .output()
        .expect("run show");
    let shown = String::from_utf8_lossy(&shown.stdout);
    assert!(
        shown.contains("pending"),
        "`show` must agree with `list`: {shown}"
    );
}

/// C2 — `+"a tag"` was split at the space on the WRITE path, and the leftover
/// fragment was absorbed by the title.
///
/// `tasqx add "painting job" +"needs paint"` stored the tag `needs` and RENAMED
/// the task to `painting job paint`, exit 0, no warning. `modify` was worse:
/// `modify 1 +"big job"` set the title to `job`, destroying it.
///
/// This is D13's bug one token later — sugar re-splitting an argv element the
/// shell had already delimited — so it is D13's fix, extended to `+tag`. Only
/// the real binary reproduces it: the mangling happens between argv and the
/// parser, so a hand-built `Vec` in a unit test can be written to hide it.
///
/// D172 then ruled a tag may not contain whitespace at all, so the whole argv
/// element now reaches the core as ONE tag and is refused there, naming it —
/// and a fragment of it still never reaches the title, because nothing is
/// written.
#[test]
fn a_shell_quoted_tag_survives_add_and_modify_whole() {
    let dir = fresh_config_dir("spaced-tag");
    let run = |tag: &str, args: &[&str]| bin(tag, &dir).args(args).output().expect("run tasqx");
    let json = |tag: &str, args: &[&str]| -> String {
        let out = run(tag, args);
        assert!(
            out.status.success(),
            "{args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).to_string()
    };
    let refused = |args: &[&str], tag: &str| {
        let out = run("spaced-tag", args);
        let err = String::from_utf8_lossy(&out.stderr);
        assert_eq!(
            out.status.code(),
            Some(2),
            "{args:?} must be bad_request: {err}"
        );
        assert!(
            err.contains(&format!("{tag:?}")),
            "the refusal names the WHOLE argv element as the tag: {err}"
        );
    };

    json("spaced-tag", &["init", "work"]);
    refused(&["add", "painting job", "+needs paint"], "needs paint");
    json("spaced-tag", &["add", "painting job"]);

    // `modify` routes `+tag` to a follow-up `tag.add` (D13) through the same
    // parser, so it carried the identical bug — and there it ate the title whole.
    refused(&["modify", "1", "+big job"], "big job");
    let shown = json("spaced-tag", &["--json", "show", "1"]);
    assert!(
        shown.contains(r#""title": "painting job""#),
        "a refused sugar-only modify must not touch the title: {shown}"
    );

    // The literal-quote form (quotes reaching argv unstripped) must agree with
    // the shell-stripped form — the same equivalence C1 relies on when reading.
    refused(&["add", "second", r#"+"needs paint""#], "needs paint");
}

/// C3 — `-tag` exclusion, core filter grammar, was never typable from a shell.
///
/// `filter.rs` documents `"-" WORD  # exclude tag`, the guide and the manual
/// both advertise it, and every filter positional was declared without
/// `allow_hyphen_values` — so clap rejected `tasqx list -needs` as an unknown
/// `-n` flag before tasqx saw a single token. A documented feature that has
/// never once run.
///
/// This is the `--due -1d` / `--remind -1h` trap (D13's neighbours, which carry
/// the opt-in with a comment calling it "required, not cosmetic") re-armed on
/// the POSITIONAL side, where it was simply missed.
///
/// The first fix reached for `allow_hyphen_values` and cost a regression;
/// `cli/argv.rs` explains why and what replaced it, and C3r below pins the
/// half this test does not. Only the real binary reproduces any of it: the bug
/// lives in argv parsing, above the point a unit test can reach.
#[test]
fn a_leading_hyphen_tag_exclusion_reaches_the_filter_parser() {
    let dir = fresh_config_dir("hyphen-filter");
    let run = |args: &[&str]| {
        bin("hyphen-filter", &dir)
            .args(args)
            .output()
            .expect("run tasqx")
    };
    let ok = |args: &[&str]| -> String {
        let out = run(args);
        assert!(
            out.status.success(),
            "{args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).to_string()
    };

    ok(&["add", "paint the shed", "+needs", "+home"]);
    ok(&["add", "other thing", "+home"]);

    // `list`: the excluded task is gone, the other one stays.
    let listed = ok(&["list", "-needs"]);
    assert!(
        !listed.contains("paint the shed"),
        "-needs must exclude the tagged task: {listed}"
    );
    assert!(
        listed.contains("other thing"),
        "-needs must not exclude everything else: {listed}"
    );

    // Every other filter-taking argument carries the same grammar and so must
    // accept the same token — `report` takes group_by first, `export` and
    // `watch` take a bare filter.
    let exported = ok(&["export", "-needs"]);
    assert!(
        !exported.contains("paint the shed"),
        "export must honour -tag too: {exported}"
    );
    assert!(
        exported.contains("other thing"),
        "export must still return the rest: {exported}"
    );
    assert!(
        run(&["report", "project", "-needs"]).status.success(),
        "report must accept -tag"
    );

    // Making `-tag` typable must not cost the flags: `--json` before the
    // filter still switches the output format instead of reaching the parser
    // as filter text. (After the filter is C3r's job.)
    let json = ok(&["list", "--json", "+home"]);
    assert!(
        json.trim_start().starts_with('{'),
        "--json must stay a flag, not become filter text: {json}"
    );

    // And an unknown flag must still be rejected, not silently treated as a
    // filter token — `--bogus` briefly parsed as "exclude the tag `-bogus`",
    // excluded nothing, and listed EVERY task with exit 0. The message must
    // name what was typed, since that is the whole recovery.
    let bogus = run(&["list", "--bogus"]);
    assert!(
        !bogus.status.success(),
        "an unknown flag must stay an error, not become filter text"
    );
    let err = String::from_utf8_lossy(&bogus.stderr);
    assert!(
        err.contains("--bogus"),
        "the error must name the offending flag: {err}"
    );
    assert!(
        err.contains("-tag"),
        "and point at the shape that does work: {err}"
    );
}

/// #130 — a mistyped FLAG on a filter-taking command fell straight to the
/// filter-DSL explanation ("a tag exclusion takes one dash…"), which is
/// correct grammar but the wrong story: `--output` is not a mistyped filter
/// token, it is one edit away from the real flag, `--out`. Close enough
/// (edit distance <= 2) gets named directly; anything not close to a real
/// flag still falls back to the C3 message pinned above.
#[test]
fn an_unrecognized_flag_close_to_a_real_one_is_named() {
    let dir = fresh_config_dir("flag-typo-hint");
    let run = |args: &[&str]| {
        bin("flag-typo-hint", &dir)
            .args(args)
            .output()
            .expect("run tasqx")
    };

    let out = run(&["report", "--html", "--output", "/tmp/flag-typo-hint.html"]);
    assert!(
        !out.status.success(),
        "an unrecognized flag must still be refused"
    );
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("--output") && err.contains("did you mean \"--out\"?"),
        "close typo must be named directly, not buried in the filter-DSL message: {err}"
    );
    assert!(
        !err.contains("a tag exclusion takes one dash"),
        "the near-flag hint must preempt the generic filter-DSL fallback: {err}"
    );

    // A token with nothing close among the subcommand's flags keeps the C3
    // fallback — the near-flag check must not swallow every unknown flag.
    let far = run(&["report", "--bogus"]);
    let far_err = String::from_utf8_lossy(&far.stderr);
    assert!(
        far_err.contains("a tag exclusion takes one dash"),
        "an unrelated flag must still fall back to the filter-DSL explanation: {far_err}"
    );
}

/// C3r — the fix for C3 broke the ordinary case: a flag typed AFTER the filter.
///
/// `allow_hyphen_values` on a multi-value positional does not mean "let a
/// leading hyphen through when it is not a flag" — it means "once this
/// positional starts consuming, every remaining hyphen token is one of its
/// values", and clap does not exempt its own declared flags. So `tasqx list
/// -needs` began working and `tasqx list @working --json` stopped: `--json`
/// reached the filter grammar as text and was rejected as a mistyped flag.
///
/// The C3 guard above missed it because it only ever wrote the flag FIRST
/// (`list --json +home`), the one order the setting does not affect. Both
/// orders are pinned here, on both filter-taking commands that have flags.
///
/// Only the real binary reproduces this. A unit test that hand-builds the
/// argv Vec chooses the split it is testing and so agrees with whatever the
/// code does — the bug IS the split.
#[test]
fn a_flag_after_a_filter_positional_is_still_a_flag() {
    let dir = fresh_config_dir("hyphen-filter-order");
    let run = |args: &[&str]| {
        bin("hyphen-filter-order", &dir)
            .args(args)
            .output()
            .expect("run tasqx")
    };
    let ok = |args: &[&str]| -> String {
        let out = run(args);
        assert!(
            out.status.success(),
            "{args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).to_string()
    };

    ok(&["add", "paint the shed", "+needs", "+home"]);
    ok(&["add", "other thing", "+home"]);

    // (b) a real flag is a flag in EVERY position, not only before the filter.
    for args in [
        vec!["list", "--json", "+home"],
        vec!["list", "+home", "--json"],
        vec!["list", "@working", "--json"],
        vec!["list", "-needs", "--json"],
    ] {
        let out = ok(&args);
        assert!(
            out.trim_start().starts_with('{'),
            "{args:?} must emit JSON, not a table: {out}"
        );
    }
    for args in [
        vec!["report", "project", "--html"],
        vec!["report", "project", "+home", "--html"],
    ] {
        let out = ok(&args);
        assert!(
            out.contains("<html"),
            "{args:?} must emit HTML, not a table: {out}"
        );
    }

    // (a) a leading-hyphen FILTER token still reaches the grammar, in every
    // position — including after a flag, and including the quoted form the
    // shell hands over as one token with a space in it.
    let after_flag = ok(&["list", "--json", "-needs"]);
    assert!(
        !after_flag.contains("paint the shed"),
        "-needs after a flag must still exclude: {after_flag}"
    );
    assert!(
        after_flag.contains("other thing"),
        "-needs must not exclude everything: {after_flag}"
    );
    let before_flag = ok(&["list", "-needs", "--json"]);
    assert!(
        !before_flag.contains("paint the shed"),
        "-needs before a flag must still exclude: {before_flag}"
    );
    let mixed = ok(&["list", "+home", "-needs"]);
    assert!(
        !mixed.contains("paint the shed"),
        "-needs beside another token must exclude: {mixed}"
    );
    // The quoted form, as a shell hands it over: one token, inner quotes intact
    // (`tasqx list '-"needs(paint)"'`). It survives the join-and-retokenize trip.
    // A paren, not a space: D172 refuses a tag containing whitespace.
    ok(&["add", "fence job", "+needs(paint)"]);
    let quoted = ok(&["list", "-\"needs(paint)\""]);
    assert!(
        !quoted.contains("fence job"),
        "a quoted tag exclusion must exclude: {quoted}"
    );
    assert!(
        quoted.contains("other thing"),
        "and must not exclude everything: {quoted}"
    );

    // (b) an unknown flag stays an ERROR wherever it appears — never silent
    // filter text that widens the result set, and never a bare clap usage dump:
    // the message names what was typed and the shape that would have worked.
    for args in [
        vec!["list", "--nosuchflag"],
        vec!["list", "+home", "--nosuchflag"],
    ] {
        let out = run(&args);
        assert!(
            !out.status.success(),
            "{args:?}: an unknown flag must stay an error"
        );
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(
            err.contains("--nosuchflag"),
            "{args:?}: name the offending flag: {err}"
        );
        assert!(
            err.contains("-tag"),
            "{args:?}: point at the shape that works: {err}"
        );
    }
}

/// C5 — the READ side joined argv with spaces, so C2's quoting was unreachable.
///
/// C2 taught the WRITE side that the shell's argument boundaries are
/// information: `tasqx add "painted" +"needs paint"` stores the tag whole. The
/// read side then took the same argv, joined it with spaces and handed the flat
/// string to the filter tokenizer, which re-split it at the space the shell had
/// already consumed — so `tasqx list +"needs paint"` failed with `unknown
/// filter token "paint"`. A tag you could create in the natural shell form
/// could not be filtered for in the natural shell form, and the two sides
/// disagreed about what the shell had already decided.
///
/// D172 later refused a tag containing a space, so the tag below carries a
/// paren instead — the other character only quoting carries through.
///
/// Both spellings must converge on the same filter, exactly as C2 made the two
/// write-side spellings converge, and an ordinary multi-element filter
/// (`+api status:done`) must still parse as several tokens — the failure mode a
/// blanket "quote every element" fix would introduce.
///
/// All four read commands that take a filter tail are pinned: they each had
/// their own `join(" ")` and would drift apart one at a time otherwise. Only
/// the real binary reproduces any of it — the bug is the argv split, so a unit
/// test that hand-builds the Vec encodes the buggy split as its own input.
#[test]
fn a_shell_quoted_filter_value_reaches_the_parser_whole() {
    let dir = fresh_config_dir("read-quoting");
    let run = |args: &[&str]| -> std::process::Output {
        bin("read-quoting", &dir)
            .args(args)
            .output()
            .expect("run tasqx")
    };
    let ok = |args: &[&str]| -> String {
        let out = run(args);
        assert!(
            out.status.success(),
            "{args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).to_string()
    };

    ok(&["init", "Home Renovation"]);
    ok(&["add", "painted", "+needs(paint)"]);
    ok(&["add", "unrelated", "+api"]);

    // `list`: the literal-quote form is what the tool teaches and must work.
    let s = ok(&["list", r#"+"needs(paint)""#]);
    assert!(
        s.contains("painted"),
        "the literal form must select the quoted tag: {s}"
    );
    assert!(
        !s.contains("unrelated"),
        "and must not widen to every task: {s}"
    );
    // A value key with a space behaves the same; `Home Renovation` is the
    // project `add` accepted whole one command earlier.
    let s = ok(&["list", r#"project:"Home Renovation""#]);
    assert!(
        s.contains("painted") && s.contains("unrelated"),
        "the literal form names the project: {s}"
    );

    // N1a: the shell-STRIPPED form is still not guessed back into one value. The
    // re-quoting heuristic could not tell a spaced value from a whole expression
    // passed as one argument. Since D210 the stray word is a title term, so the
    // stripped form is answered as the first word AND a title term: no row here
    // is tagged `needs`, so it selects nothing.
    let out = run(&["list", "+needs paint"]);
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert!(
        !String::from_utf8_lossy(&out.stdout).contains("painted"),
        "`+needs paint` must not select the spaced tag"
    );
    assert!(
        String::from_utf8_lossy(&out.stderr).contains(r#"+"needs paint""#),
        "an empty `+needs paint` must hint the quoted spelling on stderr: {out:?}"
    );
    // The project form is still refused: `Home` is no project.
    let out = run(&["list", "project:Home Renovation"]);
    assert_eq!(out.status.code(), Some(4), "{out:?}");
    // And the reading the heuristic used to lose now works, which is the point:
    // an element that opens with a prefix and continues into an EXPRESSION was
    // read as one tag literally named `api or +nosuch`, and answered "No tasks."
    let s = ok(&["list", "+api or +nosuch"]);
    assert!(
        s.contains("unrelated") && !s.contains("painted"),
        "an expression in one argv element: {s}"
    );

    // Several argv elements must still be several tokens: this filter matches
    // nothing precisely because both predicates are read and ANDed.
    let s = ok(&["list", "+api", "status:done"]);
    assert!(
        // Finding #4 (audit-2026-09): the empty-result line now quotes the
        // filter back (D55's rule, extended from `pick` to `list`), so the
        // needle is the message's own opening rather than the whole sentence.
        s.contains("No tasks match"),
        "a multi-element filter must stay multi-token: {s}"
    );
    let s = ok(&["list", "+api", "status:pending"]);
    assert!(
        s.contains("unrelated") && !s.contains("painted"),
        "and still select: {s}"
    );

    // `export`, `report` and `watch` each carried their own join.
    let s = ok(&["export", r#"+"needs(paint)""#]);
    assert!(
        s.contains("painted") && !s.contains("unrelated"),
        "export takes a filter too: {s}"
    );
    let s = ok(&["report", "project", r#"+"needs(paint)""#]);
    assert!(
        s.contains("Home Renovation"),
        "report's tail after group_by is a filter: {s}"
    );
    // `watch` blocks on a daemon, so only its argument handling is reachable:
    // the filter must at least not be rejected as unparseable before connecting.
    let out = run(&["watch", r#"+"needs(paint)""#, "--json"]);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        !err.contains("unknown filter token"),
        "watch must not mis-split its filter: {err}"
    );
}

/// C6: `tasqx add "urgent thing" '!urgent'` exited 0 with priority `null` and a
/// title that did not contain the word either — the token evaporated.
///
/// `normalize_prio` returned `None` for anything outside h/m/l while the `!`
/// branch consumed the token unconditionally, so a typo'd priority was neither
/// applied, nor reported, nor even left in the title to notice later. The same
/// value spelled `--priority urgent` was already a `bad_request` (the core
/// validates it per D28), so one field had two answers depending on how it was
/// typed — the D13 rule that a token means one thing, broken across spellings.
///
/// Through the real binary because the exit code and stderr are the contract; a
/// unit test can only pin the parser, not what reaches the terminal.
#[test]
fn an_invalid_priority_sugar_token_is_refused_not_dropped() {
    let dir = fresh_config_dir("bad-prio");
    let run = |args: &[&str]| -> std::process::Output {
        bin("bad-prio", &dir)
            .args(args)
            .output()
            .expect("run tasqx")
    };

    let out = run(&["add", "urgent thing", "!urgent"]);
    assert_eq!(
        out.status.code(),
        Some(2),
        "an invalid priority must be bad_request, like --priority"
    );
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("urgent"),
        "the error must name the offending value: {err}"
    );
    assert!(
        err.contains("!high") && err.contains("!low"),
        "and list the way out: {err}"
    );

    // Refused at the door means nothing was written — not a task named after
    // the typo, and not one silently missing the priority that was asked for.
    // A fresh config dir has never held a task, so `list` answers with the
    // onboarding hint (#233) rather than the bare "No tasks." a filter that
    // matched nothing would get — either way, the assertion is that nothing
    // from the refused `add` shows up.
    let s = String::from_utf8_lossy(&run(&["list"]).stdout).to_string();
    assert!(
        s.contains("No tasks") && !s.contains("urgent thing"),
        "a refused add must store nothing: {s}"
    );

    // `modify` shares the parser, so it must share the answer (D13).
    assert!(run(&["add", "real task"]).status.success());
    let out = run(&["modify", "1", "!urgent"]);
    assert_eq!(
        out.status.code(),
        Some(2),
        "modify must refuse the same token"
    );

    // The valid spellings, both short and long, still work on both verbs.
    assert!(run(&["add", "high one", "!h"]).status.success());
    assert!(run(&["modify", "1", "!medium"]).status.success());
    let s = String::from_utf8_lossy(&run(&["list", "--json"]).stdout).to_string();
    assert!(
        s.contains("\"priority\": \"H\""),
        "!h must still set H: {s}"
    );
    assert!(
        s.contains("\"priority\": \"M\""),
        "!medium must still set M: {s}"
    );
}

/// C7: the argv pre-pass sentinel leaked into flag VALUES.
///
/// `prepass` escaped every single-dash token after a filter subcommand, but
/// `unescape` only ever runs on the filter tail — so a single-dash token that
/// clap consumed as a flag's value kept its raw U+0001 and was used, and
/// printed, as-is: `tasqx list --theme -nord` answered
/// `unknown theme "\u{1}nord"` and then rendered the default. Before the
/// pre-pass existed the same line failed cleanly with `unexpected argument`.
///
/// The assertion is deliberately not "this one command errors" but "no output
/// on any path contains the sentinel": the bug is structural, so the guard is
/// the property, not the symptom. Both argument ORDERS and both quoting
/// SPELLINGS (`--theme -nord` and `--theme=-nord`) are exercised, because the
/// two previous bugs in this cluster both hid in the order that was not tested.
/// Through the real binary: the escape decision IS the argv split, and a unit
/// test that builds the Vec itself would encode the buggy split as its input.
#[test]
fn the_argv_sentinel_never_reaches_a_flag_value() {
    let dir = fresh_config_dir("sentinel-leak");
    // TASQX_FORCE_COLOR because the theme is only RESOLVED on the tty path, and
    // a test harness is not a tty: without it `--theme` is never read and the
    // leak this test exists for is invisible.
    let run = |args: &[&str]| {
        bin("sentinel-leak", &dir)
            .env("TASQX_FORCE_COLOR", "1")
            .args(args)
            .output()
            .expect("run tasqx")
    };

    assert!(run(&["add", "paint the shed", "+needs"]).status.success());

    for args in [
        vec!["list", "--theme", "-nord"],
        vec!["list", "-needs", "--theme", "-nord"],
        vec!["list", "--theme", "-nord", "-needs"],
        vec!["list", "--theme=-nord"],
        vec!["list", "--socket", "-x"],
        vec!["export", "--theme", "-nord"],
        vec!["watch", "--socket", "-x"],
        vec!["report", "project", "--out", "-x"],
        vec!["report", "project", "-needs", "--out", "-x"],
    ] {
        let out = run(&args);
        let seen = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        // Both spellings of the leak: raw, as a Display message prints it, and
        // `\u{1}` as a Debug-formatted one does. The theme warning quotes the
        // name with `{:?}`, so the raw-byte check alone silently passed it.
        assert!(
            !seen.contains('\u{1}') && !seen.contains("\\u{1}"),
            "{args:?} leaked the argv escape sentinel into a value: {seen:?}"
        );
    }

    // And the value itself must arrive intact, not merely sentinel-free: a
    // leading-dash theme name is a name the resolver should reject BY NAME.
    let out = run(&["list", "--theme=-nord"]);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("-nord"),
        "the warning must name the value the user typed: {err}"
    );
}

/// C8: the write-side sugar tokenizer and the read-side filter grammar
/// disagreed about the SAME quoting syntax.
///
/// `filter.rs`'s GRAMMAR documents `QUOTED := a run between double quotes;
/// backslash escapes a quote or a backslash`, and the read side implements it.
/// The write side had its own second tokenizer that treated `"` as a pure
/// delimiter with no escapes at all, so:
///   * `add wall '+say"hi'` stored the tag `sayhi`, exit 0 — the quote silently
///     swallowed, and the documented escape unmatchable for tags because no
///     write path could mint a value containing a quote;
///   * `add t 'project:My "Big" Project'` split at the embedded quote and then
///     blamed the user for a project (`My`) that exists and is reachable both
///     via `--project` and via the read-side filter;
///   * `add t 'project:"My \"Big\" Project"'` stored the mangled literal
///     `My \Big\ Project`, because `\` was ordinary text on the write side.
///
/// The fix is ONE rule, not a third tokenizer: the write side now splits with
/// `tasqx_core::filter::split_words`, the same scanner the read side's
/// `tokenize` is built on. This test is the guard that they cannot drift apart
/// again — it pins the ROUND TRIP, creating each value through sugar and then
/// naming that exact value in a filter.
///
/// Through the real binary, and in BOTH argument orders and BOTH quoting
/// spellings: the bug is the argv split, so a unit test that hand-builds the
/// Vec encodes the buggy split as its own input, and the previous fix in this
/// cluster passed against a broken tree by testing only one order.
#[test]
fn one_quoting_rule_spans_the_write_and_read_sides() {
    let dir = fresh_config_dir("one-quoting-rule");
    let run = |args: &[&str]| -> std::process::Output {
        bin("one-quoting-rule", &dir)
            .args(args)
            .output()
            .expect("run tasqx")
    };
    let ok = |args: &[&str]| -> String {
        let out = run(args);
        assert!(
            out.status.success(),
            "{args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).to_string()
    };

    // Every character the grammar has to survive at once: a space, a double
    // quote, a backslash and a paren — the last three being exactly the ones
    // the read side calls out as special.
    let project = r#"a "b" \c (d)"#;
    // The literal-quote spelling of each, i.e. what `filter::quote` emits.
    let project_lit = r#"project:"a \"b\" \\c (d)""#;
    let tag_lit = r#"+"say\"hi""#;

    ok(&["init", project]);

    // Sugar must be able to NAME the value, in either token order.
    ok(&["add", "before", project_lit, tag_lit]);
    ok(&["add", "after", tag_lit, project_lit]);
    // …and the value must arrive whole, not with its escapes eaten.
    let s = ok(&["list", "--json"]);
    assert_eq!(
        s.matches(r#""a \"b\" \\c (d)""#).count(),
        2,
        "sugar must store the project verbatim, both orders: {s}"
    );
    assert_eq!(
        s.matches(r#""say\"hi""#).count(),
        2,
        "and the tag verbatim: {s}"
    );

    // The round trip closes: the read side names what the write side created.
    let s = ok(&["list", project_lit]);
    assert!(
        s.contains("before") && s.contains("after"),
        "filter must name the project: {s}"
    );
    let s = ok(&["list", tag_lit]);
    assert!(
        s.contains("before") && s.contains("after"),
        "filter must name the tag: {s}"
    );

    // The two spellings converge, as they already do on the read side: a value
    // whose only special character is a space needs no quotes once the shell
    // has drawn the argument boundary.
    // The WRITE side still honours the argv boundary the shell drew — sugar
    // gets one element and has no expression grammar to be ambiguous against —
    // so both spellings create the same project. The READ side is where the
    // ambiguity lives, and since N1a it teaches the literal form rather than
    // guessing (see `a_shell_quoted_filter_value_reaches_the_parser_whole`).
    ok(&["init", "Home Renovation"]);
    ok(&["add", "stripped", "project:Home Renovation"]);
    ok(&["add", "literal", r#"project:"Home Renovation""#]);
    let s = ok(&["list", r#"project:"Home Renovation""#]);
    assert!(
        s.contains("stripped") && s.contains("literal"),
        "both write spellings converge: {s}"
    );

    // A lone quote is now a refusal, not a silent swallow. `+say"hi` opens a
    // quoted run that never closes; guessing where it ended is how the tag
    // `sayhi` — a value the user never typed — used to get stored.
    let out = run(&["add", "wall", r#"+say"hi"#]);
    assert_eq!(
        out.status.code(),
        Some(2),
        "an unterminated quote must be a bad_request"
    );
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("unterminated"), "and must say so: {err}");
    assert!(
        err.contains('\\'),
        "and name the escape that is the way out: {err}"
    );
    let s = ok(&["list", "--json"]);
    assert!(
        !s.contains("sayhi"),
        "nothing may be stored from a refused line: {s}"
    );

    // A whole-element value is NOT truncated — the shell drew that boundary —
    // so an unknown name there stays the plain typo message it should be.
    let out = run(&["add", "t", "project:No Such Project"]);
    assert_eq!(
        out.status.code(),
        Some(4),
        "an unknown project is still not_found"
    );
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("No Such Project"),
        "the whole name is named: {err}"
    );
    assert!(
        !err.contains("before the first space"),
        "nothing was cut, so say nothing: {err}"
    );

    // But a `project:` token that really WAS cut at a space must not present the
    // fragment as though the user typed it. `project:My "Big" Project` splits
    // into three tokens on both sides — the read side rejects the strays, and
    // the write side used to answer `no project named My (create it with
    // `tasqx init My`)` about a project that existed and was reachable both via
    // `--project` and via the filter. Only the sugar path could not name it.
    ok(&["init", r#"My "Big" Project"#]);
    let out = run(&["add", "t", r#"project:My "Big" Project"#]);
    assert_eq!(out.status.code(), Some(4), "still a not_found");
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("before the first space") && err.contains(r#"project:"My"#),
        "the message must own the cut and show the spelling that names a whole one: {err}"
    );

    // And the spelling it advises must actually work.
    ok(&["add", "t2", r#"project:"My \"Big\" Project""#]);
    let s = ok(&["list", r#"project:"My \"Big\" Project""#]);
    assert!(
        s.contains("t2"),
        "the advised spelling must round trip: {s}"
    );

    // A whole `project:` token that names an unknown project with embedded
    // quotes and spaces gets the plain (non-cut) not_found message — but the
    // `tasqx init …` hint inside it used to interpolate the name raw, so
    // pasting it verbatim handed clap `My "Big" Project` as three arguments
    // instead of one and failed with an unrelated usage error. The hint must
    // be shell-quoted the way the cut-name branch above already is.
    let out = run(&["add", "quoted", r#"project:"My \"Small\" Project""#]);
    assert_eq!(out.status.code(), Some(4), "still a not_found");
    let err = String::from_utf8_lossy(&out.stderr).to_string();
    assert!(
        err.contains(r#"tasqx init 'My "Small" Project'"#),
        "the hint must be a single shell-safe argument: {err}"
    );
}

/// `tasqx report <filter> --html` IGNORED its filter entirely.
///
/// `run_html_report` never received `args`, and `html::generate` built its own
/// three queries from scratch — so the two output modes of ONE command answered
/// two different questions. A filter naming a project that does not exist
/// produced a byte-identical page to no filter at all, while the terminal path
/// correctly printed nothing. This runs the real binary because the drop
/// happened in the `main` dispatch match, which no unit test on
/// `report_params` can see: the params were right and simply never asked for.
///
/// Both argument orders, because the tail is hyphen-tolerant filter DSL routed
/// through the `argv` pre-pass — `--html` after the filter is the spelling that
/// pre-pass could most easily swallow.
#[test]
fn report_html_honours_its_filter_in_both_argument_orders() {
    let dir = fresh_config_dir("report-html-filter");
    let run = |args: &[&str]| {
        bin("report-html-filter", &dir)
            .args(args)
            .output()
            .expect("run tasqx")
    };
    let ok = |args: &[&str]| -> String {
        let out = run(args);
        assert!(
            out.status.success(),
            "{args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).to_string()
    };

    // `--no-daemon` is on `bin` now; repeating it here is a clap error, not a
    // harmless duplicate.
    ok(&["init", "Alpha"]);
    ok(&["init", "Beta"]);
    // A third, LIVE project with no tasks in it — D109 made `project:` in a
    // filter refuse a name the projects table has never heard of, so
    // "matches nothing" has to be demonstrated with a real, empty project
    // rather than a typo from here on.
    ok(&["init", "Gamma"]);
    ok(&["add", "alpha work", "project:Alpha"]);
    ok(&["add", "beta work", "project:Beta"]);

    let out_path = |name: &str| dir.join(name).to_string_lossy().to_string();
    let html = |name: &str, args: &[&str]| -> String {
        let p = out_path(name);
        let mut full = vec!["report"];
        full.extend_from_slice(args);
        full.extend_from_slice(&["--out", &p]);
        ok(&full);
        std::fs::read_to_string(&p).expect("the report was written")
    };

    let all = html("all.html", &["--html"]);
    assert!(
        all.contains("alpha work") && all.contains("beta work") && all.contains("Beta"),
        "the unfiltered page must still show everything"
    );

    // The empty filter is the sharpest case: a live project with no tasks in
    // it can only produce an empty page, so any Beta/Alpha content proves the
    // filter was dropped rather than merely mis-scoped.
    for (name, args) in [
        ("none-a.html", vec!["project:Gamma", "--html"]),
        ("none-b.html", vec!["--html", "project:Gamma"]),
    ] {
        let page = html(name, &args);
        // Compared as a bool, not `assert_ne!`: both sides are whole HTML
        // documents and the failure message would be two screenfuls of CSS.
        assert!(
            page != all,
            "{args:?}: the filtered page is byte-identical to the unfiltered one"
        );
        for leak in ["alpha work", "beta work"] {
            assert!(
                !page.contains(leak),
                "{args:?}: {leak:?} survived a filter that matches nothing"
            );
        }
    }

    // And a filter that DOES match must scope rather than empty the page — a fix
    // that simply dropped all data would pass every assertion above.
    for args in [
        vec!["project:Alpha", "--html"],
        vec!["--html", "project:Alpha"],
    ] {
        let page = html("alpha.html", &args);
        assert!(
            page.contains("alpha work"),
            "{args:?}: the matching task vanished"
        );
        assert!(
            !page.contains("beta work"),
            "{args:?}: an out-of-scope task survived"
        );
    }
}

/// The CLI's `report` asked for a hard-typed list of metrics standing right
/// next to `engine::SUMMARY_METRICS`, the constant whose entire job is to stop
/// exactly that. Adding a fifth metric to the engine would have left `tasqx
/// report` silently requesting four — the API and the MCP schema would offer it
/// and the CLI would never show it.
///
/// Deliberately NOT `assert_eq!(report_params()["metrics"], SUMMARY_METRICS)`:
/// once the CLI derives its list from the constant, both sides of that
/// comparison come from one place and it proves nothing. This drives the real
/// binary end to end and asserts the ENGINE ANSWERED with every metric the
/// constant publishes — so the CLI's request and the engine's output have to
/// agree, and neither is the test's own input.
#[test]
fn report_requests_every_metric_the_engine_publishes() {
    let dir = fresh_config_dir("report-metrics");
    // A task with an estimate and a closed timer, so no metric is structurally
    // absent for want of data to aggregate.
    let mk = |args: &[&str]| {
        let out = bin("report-metrics", &dir)
            .args(args)
            .output()
            .expect("run tasqx");
        assert!(
            out.status.success(),
            "{args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        out
    };
    mk(&["add", "measured", "--estimate", "2h"]);
    mk(&["start", "1"]);
    mk(&["stop", "1"]);

    let out = mk(&["--json", "report"]);
    let v: serde_json::Value =
        serde_json::from_slice(&out.stdout).expect("report --json must emit JSON");
    let groups = v["groups"].as_array().expect("report must have groups");
    assert!(
        !groups.is_empty(),
        "the fixture task produced no group: {v}"
    );

    for m in tasqx_core::engine::SUMMARY_METRICS {
        for g in groups {
            assert!(
                g.get(m).is_some(),
                "`tasqx report` did not ask for the published metric {m:?}; group was {g}"
            );
        }
    }

    // The default grouping is the constant's first entry, not a second copy of
    // the word "project" typed into the CLI.
    let axis = tasqx_core::engine::SUMMARY_GROUP_BY[0];
    for g in groups {
        assert!(
            g.get(axis).is_some(),
            "report defaulted to an axis other than {axis:?}: {g}"
        );
    }
}

/// `tasqx list --sort` does not exist, so the silent drop this guards reaches
/// users through the JSON API (`tasqx api`), the daemon, and MCP — every
/// machine-facing surface. An unknown key came back `ok: true` with rows in an
/// order nobody asked for.
#[test]
fn the_api_refuses_an_unknown_sort_key() {
    use std::io::Write;
    let dir = fresh_config_dir("sort-api");
    let mut child = bin("sort-api", &dir)
        .arg("api")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("spawn tasqx api");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(br#"{"tasqx":"1","id":"s","method":"task.list","params":{"sort":["bogus"]}}"#)
        .expect("write envelope");
    let out = child.wait_with_output().expect("wait");
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).expect("one JSON response");

    assert_eq!(v["ok"], false, "an unknown sort key came back ok: {v}");
    assert_eq!(v["error"]["code"], "bad_request", "{v}");
    assert_eq!(out.status.code(), Some(2), "bad_request exits 2: {v}");
    let msg = v["error"]["message"].as_str().unwrap_or_default();
    assert!(
        msg.contains("bogus"),
        "the error must name the offending key: {msg}"
    );
    assert!(
        msg.contains(tasqx_core::engine::SORT_KEYS[0]),
        "the error must list the valid keys: {msg}"
    );
}

/// The truncation hedge fired when truncation was IMPOSSIBLE.
///
/// `tasqx add task project:Zzz` has nothing after the `project:` token, so the
/// tokenizer cut nothing off — `Zzz` is exactly what the user typed. Answering
/// it with "that is only the part before the first space, so a name with spaces
/// must be quoted" describes a cut that did not happen, and sends the user
/// hunting for a longer project name that never existed. The hedge is right
/// only when a following word could have been swallowed.
///
/// Driven through the real binary and in BOTH argument orders, because the
/// distinguishing fact is a token's POSITION in argv, which is precisely what a
/// hand-built Vec in a unit test would encode rather than test.
#[test]
fn the_truncation_hedge_only_fires_when_a_word_could_have_been_cut() {
    let dir = fresh_config_dir("cut-hedge");
    let hedge = "must be quoted";

    // Nothing follows the token: no cut was possible, so no hedge.
    let out = bin("cut-hedge", &dir)
        .args(["add", "task", "project:Zzz"])
        .output()
        .expect("run");
    let err = String::from_utf8_lossy(&out.stderr).to_string();
    assert!(
        err.contains("no project named"),
        "expected the not-found error, got: {err}"
    );
    assert!(
        !err.contains(hedge),
        "nothing followed `project:Zzz`, so nothing could have been cut: {err}"
    );
    assert!(
        err.contains("tasqx init"),
        "the create-it advice is the whole point of the message: {err}"
    );

    // A word DOES follow: the tokenizer may well have eaten it, so hedge.
    let out = bin("cut-hedge", &dir)
        .args(["add", "project:Zzz", "more"])
        .output()
        .expect("run");
    let err = String::from_utf8_lossy(&out.stderr).to_string();
    assert!(
        err.contains(hedge),
        "`more` could have been the rest of the name, so the hedge must stay: {err}"
    );

    // Same shape, other order: the trailing word is the title, not a fragment
    // candidate only when it precedes. `project:` first must still hedge.
    let out = bin("cut-hedge", &dir)
        .args(["add", "project:Zzz", "big", "job"])
        .output()
        .expect("run");
    let err = String::from_utf8_lossy(&out.stderr).to_string();
    assert!(
        err.contains(hedge),
        "two following words, still a possible cut: {err}"
    );

    // Quoted whole: no hedge regardless of what follows.
    let out = bin("cut-hedge", &dir)
        .args(["add", "project:\"Zzz\"", "more"])
        .output()
        .expect("run");
    let err = String::from_utf8_lossy(&out.stderr).to_string();
    assert!(
        !err.contains(hedge),
        "a quoted name is whole by construction: {err}"
    );
}

/// The same refusal, through the real binary and the JSON envelope.
///
/// `fields` has no CLI flag — the API is the only way to send it, and the API
/// is exactly the surface a script binds to. An unknown key came back
/// `ok: true` with the column missing, so a typo and an empty value were
/// indistinguishable to the only consumer that cannot squint at the output.
#[test]
fn the_api_refuses_an_unknown_fields_key() {
    use std::io::Write;
    let dir = fresh_config_dir("fields-api");
    let mut child = bin("fields-api", &dir)
        .arg("api")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("spawn tasqx api");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(
            br#"{"tasqx":"1","id":"f","method":"task.list","params":{"fields":["short_id","titel"]}}"#,
        )
        .expect("write envelope");
    let out = child.wait_with_output().expect("wait");
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).expect("one JSON response");

    assert_eq!(v["ok"], false, "an unknown field came back ok: {v}");
    assert_eq!(v["error"]["code"], "bad_request", "{v}");
    assert_eq!(out.status.code(), Some(2), "bad_request exits 2: {v}");
    let msg = v["error"]["message"].as_str().unwrap_or_default();
    assert!(
        msg.contains("titel"),
        "the error must name the offending key: {msg}"
    );
    assert!(
        msg.contains("title"),
        "the error must list the valid fields: {msg}"
    );
}

/// #169 — `tasqx manual json-api` promises "Exit codes mirror the error
/// model: 0 ok, 2 bad_request, 4 not_found, 5 conflict", but `run_api` printed
/// the envelope and fell off the end of the function, so the process's own
/// exit code stayed 0 no matter what the envelope said. A `set -e` wrapper, or
/// `tasqx api ... || rollback`, therefore saw every refused write as success —
/// while the plain CLI verb beside it, same conflict, exits 5.
///
/// Driven through the real binary for all three documented non-zero codes,
/// each against the same kind of failure the manual itself measures against:
/// a write to a project that does not exist (not_found), completing an
/// already-done task (conflict), and a request that is not JSON at all
/// (bad_request).
#[test]
fn api_exit_code_mirrors_the_error_model_the_manual_promises() {
    use std::io::Write;
    let dir = fresh_config_dir("api-exit-codes");
    assert!(bin("api-exit-codes", &dir)
        .args(["add", "seed"])
        .output()
        .expect("seed")
        .status
        .success());

    let send = |body: &[u8]| -> i32 {
        let mut child = bin("api-exit-codes", &dir)
            .arg("api")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .expect("spawn tasqx api");
        child
            .stdin
            .take()
            .expect("stdin")
            .write_all(body)
            .expect("write envelope");
        child
            .wait_with_output()
            .expect("wait")
            .status
            .code()
            .unwrap_or(-1)
    };

    // not_found: writing a task into a project that was never created.
    assert_eq!(
        send(br#"{"tasqx":"1","id":"1","method":"task.add","params":{"title":"x","project":"no-such-project"}}"#),
        4,
        "a not_found envelope must exit 4, per the manual"
    );

    // conflict: completing a task that is already done.
    assert!(bin("api-exit-codes", &dir)
        .args(["done", "1"])
        .output()
        .expect("done")
        .status
        .success());
    assert_eq!(
        send(br#"{"tasqx":"1","id":"1","method":"task.done","params":{"ref":1}}"#),
        5,
        "a conflict envelope must exit 5, per the manual"
    );

    // bad_request: the request is not JSON at all.
    assert_eq!(
        send(b"not json"),
        2,
        "a malformed request must exit 2, per the manual"
    );

    // The control: a genuinely successful call still exits 0.
    assert_eq!(
        send(br#"{"tasqx":"1","id":"1","method":"task.get","params":{"ref":1}}"#),
        0,
        "a successful envelope must still exit 0"
    );
}

/// #194 — `--json` was honoured on the success arm of `execute` only. On the
/// error arm the CLI printed an English sentence to stderr and left stdout
/// empty, so `tasqx --json show 999 | jq` failed with a jq parse error rather
/// than a diagnosable object, and the structured `data` block naming which
/// argument was bad (present on the exact same failure through `tasqx api`)
/// was unreachable from the CLI at all.
///
/// Driven for both a not_found and a bad_request, because the fix sits in the
/// one shared terminal both codes pass through — a fix that only handled one
/// code would leave the guard blind to the other.
#[test]
fn json_flag_emits_the_error_envelope_on_the_error_path_too() {
    let dir = fresh_config_dir("json-error-envelope");

    // not_found: showing a task that was never created.
    let out = bin("json-error-envelope", &dir)
        .args(["--json", "show", "999"])
        .output()
        .expect("run");
    assert_eq!(out.status.code(), Some(4), "show 999 must still exit 4");
    assert!(
        String::from_utf8_lossy(&out.stderr).is_empty(),
        "the human line must move off stderr once --json is set: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap_or_else(|e| {
        panic!(
            "`--json show 999` did not emit an envelope on stdout ({e}): stdout={:?}",
            String::from_utf8_lossy(&out.stdout)
        )
    });
    assert_eq!(v["ok"], false, "{v}");
    assert_eq!(v["error"]["code"], "not_found", "{v}");
    assert_eq!(
        v["error"]["data"]["short_id"], 999,
        "the structured data block naming the offending ref must survive: {v}"
    );

    // bad_request: an unparseable ref.
    let out = bin("json-error-envelope", &dir)
        .args(["--json", "show", "abc"])
        .output()
        .expect("run");
    assert_eq!(out.status.code(), Some(2), "show abc must still exit 2");
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap_or_else(|e| {
        panic!(
            "`--json show abc` did not emit an envelope on stdout ({e}): stdout={:?}",
            String::from_utf8_lossy(&out.stdout)
        )
    });
    assert_eq!(v["ok"], false, "{v}");
    assert_eq!(v["error"]["code"], "bad_request", "{v}");
}

/// J1 — `due.before:`/`due.after:` took ONLY strict RFC3339, so five of the six
/// date spellings tasqx's own error message advertises matched zero rows.
///
/// `tasqx add "x" due:tomorrow` followed by `tasqx list due.before:friday`
/// printed `No tasks.` at exit 0 with the task sitting in the store — the
/// primary query of a task manager returning a wrong answer indistinguishable
/// from a right one. The one spelling that worked
/// (`2030-01-01T00:00:00Z`) is the one a human is least likely to type.
///
/// Only the real binary proves the whole path: the spelling has to survive
/// argv, sugar, the filter tokenizer and the engine before it reaches a date
/// parser, and a hand-built filter string in a unit test can be written to skip
/// three of those four.
#[test]
fn a_due_bound_takes_the_dates_the_tool_advertises_and_refuses_the_rest() {
    let dir = fresh_config_dir("due-bound");
    let add = bin("due-bound", &dir)
        .args(["add", "ship it", "due:tomorrow"])
        .output()
        .expect("run add");
    assert!(
        add.status.success(),
        "add failed: {}",
        String::from_utf8_lossy(&add.stderr)
    );
    // A task due tomorrow is NOT inside every advertised bound on every
    // calendar day: on the last day of a month, tomorrow is next month and
    // `due.before:eom` correctly matches nothing (observed 2026-07-31). Seed a
    // second task whose due — the first of the current month, in the UTC
    // calendar the date grammar resolves against — is strictly before `eom`,
    // `"in 2 weeks"`, and every fixed future spelling, whatever day the suite
    // runs, so a bound failing to FIND it can only mean the bound was
    // mis-parsed, never that the calendar disagreed.
    let first_of_month = tasqx_core::clock::now()
        .to_zoned(jiff::tz::TimeZone::UTC)
        .date()
        .first_of_month()
        .to_string();
    let add = bin("due-bound", &dir)
        .args(["add", "close the books", &format!("due:{first_of_month}")])
        .output()
        .expect("run add");
    assert!(
        add.status.success(),
        "add failed: {}",
        String::from_utf8_lossy(&add.stderr)
    );

    // Every spelling the date-error message recommends, in the widest form so
    // the answer cannot depend on which day the suite runs.
    // A spelling containing a space takes the literal-quote form, which is what
    // the tool teaches everywhere since N1a removed the argv re-quoting guess.
    for bound in [
        r#""in 2 weeks""#,
        "eom",
        "2099-12-31",
        "2099-12-31T17:00",
        "+1y",
    ] {
        let out = bin("due-bound", &dir)
            .args(["list", &format!("due.before:{bound}")])
            .output()
            .expect("run list");
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(
            out.status.success(),
            "`due.before:{bound}` must be accepted: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            stdout.contains("close the books"),
            "`due.before:{bound}` must find a task due on the first of this month, got: {stdout}"
        );
    }

    // And the other half: an unreadable bound is refused by name rather than
    // answered with the same empty list a genuine no-match produces.
    let out = bin("due-bound", &dir)
        .args(["list", "due.before:tomorow"])
        .output()
        .expect("run list");
    assert!(
        !out.status.success(),
        "a misspelled date bound must not exit 0"
    );
    let msg = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        msg.contains("tomorow"),
        "the error must name the offending value: {msg}"
    );
    assert!(
        !msg.contains("No tasks"),
        "a typo must never be answered with an empty result set: {msg}"
    );
}

/// N1c — THE INVARIANT THE WHOLE CLUSTER WAS MISSING: three spellings of one
/// filter must select the same rows.
///
/// Every regression in this area came from a test that covered one spelling and
/// not its sibling. `from_argv` was fixed against argv given as separate words
/// and broke the single quoted argument; the argv pre-pass was fixed against
/// filter tokens and broke `-h`; the two shell spellings of a spaced value were
/// asserted against each other in a unit test that built the split itself. One
/// example per behaviour is not a guard, so this is a corpus crossed with every
/// spelling, and the crossing is the test:
///
///   (i)   the filter as ONE argv element   — `tasqx list "(+api or +web)"`
///   (ii)  the same as SEVERAL argv words   — `tasqx list ( +api or +web )`
///   (iii) the same string to `task.list`   — the JSON API, no clap in front
///
/// (i) and (iii) send byte-identical filter strings and so pin the CLI plumbing
/// between them: `from_argv`, the dash pre-pass and `unescape`. (ii) pins the
/// join. All three run the REAL BINARY, because every bug here lived in argv
/// handling and a unit test that hand-builds the token list encodes the buggy
/// split as its own input.
///
/// Cases that are expected to FAIL are asserted as failures rather than left
/// out — the shell-stripped `project:Home Renovation` is refused since N1a, and
/// omitting it would let a future re-introduction of the guessing heuristic
/// pass this test.
#[test]
fn one_filter_selects_one_set_of_rows_in_every_spelling() {
    use std::io::Write;
    let dir = fresh_config_dir("spelling-invariant");
    let run = |args: &[&str]| -> std::process::Output {
        bin("spelling-invariant", &dir)
            .args(args)
            .output()
            .expect("run tasqx")
    };
    let ok = |args: &[&str]| {
        let out = run(args);
        assert!(
            out.status.success(),
            "{args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    };

    // The store. Titles are the identity this test compares on, so they are
    // distinct words that cannot appear in each other.
    ok(&["init", "Home Renovation"]);
    ok(&["init", "Work"]);
    ok(&["add", "alpha", "--project", "Work", "+api", "due:tomorrow"]);
    ok(&["add", "bravo", "--project", "Work", "+api", "+web"]);
    ok(&["add", "charlie", "--project", "Work", "+web"]);
    ok(&[
        "add",
        "delta",
        "--project",
        "Home Renovation",
        r#"+"needs(paint)""#,
    ]);
    ok(&["add", "echo", "--project", "Work", "+api"]);
    ok(&["done", "5"]);

    // Titles of the rows a `list --json` payload selected, sorted so the
    // comparison is about membership and not about ordering — which is a
    // separate contract with its own tests.
    let titles = |stdout: &[u8]| -> Vec<String> {
        let v: serde_json::Value =
            serde_json::from_slice(stdout).expect("list --json emits one object");
        let mut t: Vec<String> = v["tasks"]
            .as_array()
            .expect("a tasks array")
            .iter()
            .map(|r| r["title"].as_str().expect("a title").to_string())
            .collect();
        t.sort();
        t
    };

    // (iii) the same filter string with no clap in front of it at all.
    let via_api = |filter: &str| -> serde_json::Value {
        let mut child = bin("spelling-invariant", &dir)
            .arg("api")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .expect("spawn tasqx api");
        let env = serde_json::json!({
            "tasqx": "1", "id": "n1c", "method": "task.list",
            "params": {"filter": filter},
        });
        child
            .stdin
            .take()
            .expect("stdin")
            .write_all(env.to_string().as_bytes())
            .expect("write envelope");
        let out = child.wait_with_output().expect("wait");
        serde_json::from_slice(&out.stdout).expect("one JSON response")
    };

    // Each case is the MULTI-WORD spelling; the single-argument spelling is its
    // join. A word may itself carry literal quotes — that is the spelling the
    // tool teaches for a value containing a space, and it is the one thing the
    // shell hands through unchanged.
    let corpus: [&[&str]; 9] = [
        &["+api"],                         // a bare tag
        &["+api", "+web"],                 // two tags, implicit AND
        &["(", "+api", "or", "+web", ")"], // grouping with parens and `or`
        &["(+api", "or", "+web)"],         // parens glued to their operands
        &["status:done"],                  // a status predicate
        &["due.before:+1y"],               // a date bound (widest, so the day cannot matter)
        &[r#"project:"Home Renovation""#], // a project name containing a space
        &[r#"+"needs(paint)""#],           // a tag containing a paren (D172: never a space)
        &["-api"],                         // an exclusion, the one-dash grammar
    ];

    for words in corpus {
        let joined = words.join(" ");

        // (ii) several bare argv words.
        let mut argv = vec!["list", "--json"];
        argv.extend_from_slice(words);
        let many = run(&argv);
        assert!(
            many.status.success(),
            "{words:?} as words failed: {}",
            String::from_utf8_lossy(&many.stderr)
        );
        let many = titles(&many.stdout);

        // (i) one argv element.
        let one = run(&["list", "--json", &joined]);
        assert!(
            one.status.success(),
            "{joined:?} as one arg failed: {}",
            String::from_utf8_lossy(&one.stderr)
        );
        let one = titles(&one.stdout);

        // (iii) the JSON API.
        let api = via_api(&joined);
        assert_eq!(
            api["ok"], true,
            "{joined:?} must be accepted by the API too: {api}"
        );
        let mut api: Vec<String> = api["result"]["tasks"]
            .as_array()
            .expect("a tasks array")
            .iter()
            .map(|r| r["title"].as_str().expect("a title").to_string())
            .collect();
        api.sort();

        assert_eq!(
            one, many,
            "{words:?}: one argv element and several must select the same rows"
        );
        assert_eq!(
            one, api,
            "{joined:?}: the CLI and the API must select the same rows"
        );
        // A filter that selects nothing everywhere would satisfy the three
        // equalities while proving nothing, which is how a broken tokenizer
        // could hide here.
        assert!(
            !one.is_empty(),
            "{words:?} must select at least one row, got nothing"
        );
    }

    // The stripped spelling is not guessed back into one value, in any spelling
    // (N1a: the guess was also a valid reading of a whole expression). Since
    // D210 the stray word is a title term, so `project:Home Renovation` is the
    // project `Home` AND a title term, and `Home` is no project: the existing
    // unknown-project refusal (exit 4) is what stops it, on every door.
    for words in [&["project:Home", "Renovation"][..]] {
        let joined = words.join(" ");
        let mut argv = vec!["list"];
        argv.extend_from_slice(words);
        for out in [run(&argv), run(&["list", &joined])] {
            assert_eq!(
                out.status.code(),
                Some(4),
                "{joined:?} must be refused, not answered"
            );
            let err = String::from_utf8_lossy(&out.stderr);
            assert!(
                err.contains("no project named Home"),
                "{joined:?} must name the project it could not find: {err}"
            );
        }
        let api = via_api(&joined);
        assert_eq!(
            api["ok"], false,
            "{joined:?} must be refused on the API too: {api}"
        );
    }
    // The stripped TAG form no longer errors (D210: `paint` is a title term),
    // but it must still not select the spaced-tag row, in either argv spelling,
    // and it says so on stderr.
    for out in [
        run(&["list", "+needs", "paint"]),
        run(&["list", "+needs paint"]),
    ] {
        assert_eq!(out.status.code(), Some(0), "{out:?}");
        assert!(
            !String::from_utf8_lossy(&out.stdout).contains("painted"),
            "the stripped tag form must not select the spaced tag: {out:?}"
        );
        assert!(
            String::from_utf8_lossy(&out.stderr).contains(r#"+"needs paint""#),
            "and it must hint the quoted spelling: {out:?}"
        );
    }

    // No output on any of those paths may carry the pre-pass sentinel, which is
    // the failure mode the dash escape has already leaked three times.
    let out = run(&["list", "--json", "-api"]);
    assert!(
        !String::from_utf8_lossy(&out.stdout).contains('\u{1}'),
        "sentinel leaked to stdout"
    );
    assert!(
        !String::from_utf8_lossy(&out.stderr).contains('\u{1}'),
        "sentinel leaked to stderr"
    );
}

/// P1a — `cancel` and `done` must AGREE about the dependents they released.
///
/// D11 makes cancelling a blocker release its dependents precisely so the graph
/// stays honest, and the human surface said nothing: `cancel` printed
/// `#1 -> cancelled` while `--json cancel 1` on the same fixture returned
/// `"unblocked":[2]`. The tool computed the cascade, stored it, answered the API
/// with it, and dropped it on the only surface a person reads — the invisible
/// field, again.
///
/// `done` and `cancel` are asserted TOGETHER because they return the same
/// cascade from the same helper (`compute_unblocked`). One of them rendering it
/// is not the property worth guarding; both of them rendering it the same way
/// is, since a reader who learns "unblocked" from `done` will read its absence
/// under `cancel` as "nothing was released". (It was `now actionable:` before
/// D126 gave the released task a line of its own under the card.)
#[test]
fn both_done_and_cancel_name_the_dependents_they_released() {
    for verb in ["done", "cancel"] {
        let tag = format!("unblocked-{verb}");
        let dir = fresh_config_dir(&tag);
        let run = |args: &[&str]| bin(&tag, &dir).args(args).output().expect("run tasqx");

        assert!(run(&["init", "P"]).status.success(), "init");
        assert!(run(&["add", "Blocker"]).status.success(), "add blocker");
        assert!(run(&["add", "Dependent"]).status.success(), "add dependent");
        assert!(run(&["dep", "2", "1"]).status.success(), "dep");

        let out = run(&[verb, "1"]);
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(
            out.status.success(),
            "`{verb} 1` failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            stdout.contains("#2"),
            "`{verb}` released #2 — the API says so — and must name it: {stdout}"
        );
        assert!(
            stdout.contains("#2  unblocked"),
            "`{verb}` must label the release the same way its twin does: {stdout}"
        );
    }
}

/// P1a, the other half: a verb that released NOTHING must not claim it did.
///
/// A guard that only checks the list appears passes just as well against a
/// renderer that prints "unblocked" unconditionally, which would be a worse
/// bug than the silence it replaced.
#[test]
fn neither_verb_announces_a_release_that_did_not_happen() {
    for verb in ["done", "cancel"] {
        let tag = format!("norelease-{verb}");
        let dir = fresh_config_dir(&tag);
        let run = |args: &[&str]| bin(&tag, &dir).args(args).output().expect("run tasqx");

        assert!(run(&["init", "P"]).status.success(), "init");
        assert!(run(&["add", "Lonely"]).status.success(), "add");

        let out = run(&[verb, "1"]);
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(
            out.status.success(),
            "`{verb} 1` failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            !stdout.contains("unblocked"),
            "`{verb}` released nothing and must say nothing: {stdout}"
        );
    }
}

/// P1b — the completion timestamp is stored, returned by the API, and was
/// rendered by exactly one surface.
///
/// `done` printed `completed <ts>`; `show` did not, though `--json show` carried
/// `"completed"`. So the moment a task was finished was readable for exactly as
/// long as the `done` line stayed on screen, and the detail view — the surface
/// whose entire job is showing a task's fields — omitted it.
///
/// Both surfaces are asserted, for the reason the cluster above exists: the
/// property is that they agree, not that one of them works.
#[test]
fn the_completion_timestamp_reaches_every_human_surface() {
    let dir = fresh_config_dir("completed-shown");
    let run = |args: &[&str]| {
        bin("completed-shown", &dir)
            .args(args)
            .output()
            .expect("run tasqx")
    };

    assert!(run(&["init", "P"]).status.success(), "init");
    assert!(run(&["add", "Alpha"]).status.success(), "add");

    // The UTC date on both sides of the write, so a run that crosses midnight
    // is recognised rather than failed (see the wording assertion below).
    let before_day = tasqx_core::clock::now().to_string()[..10].to_string();
    let done = run(&["done", "1"]);
    let after_day = tasqx_core::clock::now().to_string()[..10].to_string();
    assert!(
        done.status.success(),
        "done: {}",
        String::from_utf8_lossy(&done.stderr)
    );
    let done_out = String::from_utf8_lossy(&done.stdout);

    // The timestamp the API carries, so the assertions below compare the
    // surfaces against one value rather than against each other's formatting.
    let json = run(&["--json", "show", "1"]);
    let raw = String::from_utf8_lossy(&json.stdout);
    let v: serde_json::Value = serde_json::from_str(&raw).expect("--json show parses");
    let ts = v
        .get("completed")
        .and_then(|c| c.as_str())
        .expect("the API carries `completed`")
        .to_string();

    // D126 spells the moment on `done` as a calendar day and no clock:
    // `done today`, from that same stored instant, through `day_ago` — the
    // past-facing half of the vocabulary. It was a 30-cell instant in
    // nanoseconds. `yesterday` only when the completion's UTC day is no
    // longer today's, which is a completion stamped just before midnight.
    //
    // Which of the two is right depends on the UTC date, so the date is read
    // on both sides of the write: when the run did not cross midnight the
    // wording is pinned exactly, and when it did (once a day, for one run)
    // both readings are true and either is accepted. The old test read the
    // date once, after the write, and failed outright on that crossing.
    let want = if before_day == after_day {
        vec![format!(
            "done {}",
            if ts[..10] == after_day {
                "today"
            } else {
                "yesterday"
            }
        )]
    } else {
        vec!["done today".to_string(), "done yesterday".to_string()]
    };
    assert!(
        want.iter().any(|w| done_out.contains(w)),
        "`done` must name the moment ({ts}), as one of {want:?}: {done_out}"
    );
    assert!(
        !done_out.contains(&ts[11..16]) || ts[11..16] == *"00:00",
        "`done` printed a clock ({}), which is UTC and reads as the wall \
         clock it is not (D126 l): {done_out}",
        &ts[11..16]
    );

    // D122: the terminal spells the moment as a calendar day by default
    // (`today 10:05 (just now)`), so the exact value is asserted where the
    // reader asked for it, under `detail.time_format = iso`.
    let show = run(&["show", "1"]);
    let show_out = String::from_utf8_lossy(&show.stdout);
    let row = show_out
        .lines()
        .find(|l| l.trim_start().starts_with("completed"))
        .unwrap_or_else(|| panic!("`show` has no completed row: {show_out}"));
    assert!(
        row.contains("today"),
        "the moment is not spelled as a day: {row:?}"
    );
    assert!(
        run(&["config", "set", "detail.time_format", "iso"])
            .status
            .success(),
        "config set"
    );
    let show = run(&["show", "1"]);
    let show_out = String::from_utf8_lossy(&show.stdout);
    assert!(
        show_out.contains(&ts),
        "`show` must render the `completed` value the API returns ({ts}): {show_out}"
    );
    assert!(
        run(&["config", "set", "detail.time_format", "both"])
            .status
            .success(),
        "config reset"
    );

    // A task that was never completed has no such moment, and a detail view
    // that prints an empty `completed` line for every pending task is the
    // mirror-image bug.
    assert!(run(&["add", "Beta"]).status.success(), "add beta");
    let pending = String::from_utf8_lossy(&run(&["show", "2"]).stdout).to_string();
    assert!(
        !pending.contains("completed"),
        "a pending task has no completion moment and must not show one: {pending}"
    );
}

/// P1b, second half — DESIGN.md advertises `completed.after:-7d` as a working
/// query and the filter refused it as an unknown token.
///
/// Code and spec disagreed, and the spec is the reachable reading: the field
/// exists on every row, the API returns it, and `due.before:`/`due.after:`
/// already fix the shape a date-bounded field takes (D33). So the filter grew
/// the pair rather than the manual losing the example.
///
/// Driven through the REAL BINARY because every bug in this area lived between
/// argv and the parser.
#[test]
fn a_completed_bound_selects_by_when_a_task_was_finished() {
    let dir = fresh_config_dir("completed-bound");
    let run = |args: &[&str]| {
        bin("completed-bound", &dir)
            .args(args)
            .output()
            .expect("run tasqx")
    };

    assert!(run(&["init", "P"]).status.success(), "init");
    assert!(run(&["add", "Finished"]).status.success(), "add");
    assert!(run(&["add", "Open"]).status.success(), "add");
    assert!(run(&["done", "1"]).status.success(), "done");

    // The spelling DESIGN.md advertises, and its `before` twin. `-7d` is in the
    // past and `+7d` in the future, so a task completed just now falls after
    // the first and before the second regardless of when the suite runs.
    for bound in ["completed.after:-7d", "completed.before:+7d"] {
        let out = run(&["list", bound, "status:done"]);
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(
            out.status.success(),
            "`{bound}` must be accepted: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            stdout.contains("Finished"),
            "`{bound}` must select the completed task: {stdout}"
        );
        // The task that was never completed has no completion instant, so no
        // bound on that field can select it — the same rule `due.before:` has
        // for a task with no due date.
        assert!(
            !stdout.contains("Open"),
            "`{bound}` must not select an uncompleted task: {stdout}"
        );
    }

    // The other direction of each bound excludes it, which is what proves the
    // comparison runs rather than the predicate matching everything.
    for bound in ["completed.before:-7d", "completed.after:+7d"] {
        let out = run(&["list", bound]);
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(
            out.status.success(),
            "`{bound}` must be accepted: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            !stdout.contains("Finished"),
            "`{bound}` must exclude it: {stdout}"
        );
    }

    // D33: an unreadable bound is refused by name, not answered with the empty
    // list a genuine no-match produces.
    let out = run(&["list", "completed.after:yesterdya"]);
    assert!(
        !out.status.success(),
        "a misspelled completed bound must not exit 0"
    );
    let msg = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        msg.contains("yesterdya"),
        "the error must name the offending value: {msg}"
    );
}

/// A hand-edited `config.toml` naming a theme that does not exist was ignored
/// in silence, and then `config get`/`config list` REPORTED THE IGNORED NAME as
/// though it were in effect. So the one command whose job is answering "what is
/// my theme" answered with a value the renderer had already thrown away, while
/// `theme show` rendered the default. Two surfaces, one question, two answers.
///
/// The rule this pins (the third case in the theme-validation family):
/// `--theme`/`$TASQX_THEME` WARN because refusing would discard a captured task;
/// `theme set`/`config set` REJECT because they persist; a hand-edited FILE also
/// persists, but refusing to start would lock the user out of the very tool that
/// fixes it — so it warns, and every reader reports the EFFECTIVE value.
///
/// Both `config` surfaces are asserted, in both output modes, because a value
/// this wrong being right in the table and wrong in the JSON is exactly the
/// half-fix this project keeps shipping.
#[test]
fn an_unknown_theme_in_the_config_file_is_reported_as_the_theme_actually_used() {
    let dir = fresh_config_dir("file-bogus");
    std::fs::write(
        dir.join("config.toml"),
        "[theme]\nname = \"hand-edited-bogus\"\n",
    )
    .expect("write config");
    let run = |args: &[&str]| {
        bin("file-bogus", &dir)
            .args(args)
            .output()
            .expect("run tasqx")
    };

    let get = run(&["config", "get", "theme.name"]);
    assert_eq!(
        String::from_utf8_lossy(&get.stdout).trim(),
        "slate",
        "`config get` must report the theme in effect, not the one the file asked for"
    );
    let err = String::from_utf8_lossy(&get.stderr);
    assert!(
        err.contains("hand-edited-bogus"),
        "the warning must name the ignored value: {err}"
    );
    assert!(
        err.contains("config.toml"),
        "and the layer it came from: {err}"
    );
    assert_eq!(
        err.matches("unknown theme").count(),
        1,
        "warned twice for one value: {err}"
    );

    // The JSON twin: a script reading this must not get the discarded name.
    let get_json = run(&["--json", "config", "get", "theme.name"]);
    let v: serde_json::Value =
        serde_json::from_slice(&get_json.stdout).expect("config get --json is JSON");
    assert_eq!(v["value"], "slate", "--json reported the ignored name: {v}");

    // `config list` reports a SOURCE too, and a source of "config.toml" beside
    // an effective value of "slate" would be a second, subtler lie.
    let list = run(&["--json", "config", "list"]);
    let v: serde_json::Value =
        serde_json::from_slice(&list.stdout).expect("config list --json is JSON");
    let row = v["settings"]
        .as_array()
        .expect("settings array")
        .iter()
        .find(|r| r["key"] == "theme.name")
        .expect("theme.name row")
        .clone();
    assert_eq!(
        row["value"], "slate",
        "`config list` reported the ignored name: {row}"
    );
    assert_eq!(
        row["source"], "default",
        "the ignored layer must not be credited: {row}"
    );

    // And the surface that disagreed in the first place still renders slate, so
    // the two now agree by having been made to compute the same thing.
    let show = run(&["theme", "show"]);
    assert!(
        String::from_utf8_lossy(&show.stdout).contains("Theme: slate"),
        "theme show: {}",
        String::from_utf8_lossy(&show.stdout)
    );
}

/// The sibling that must NOT change: a config file naming a real theme reports
/// that theme, from that layer, and says nothing on stderr. Without this, a
/// "fix" that always answered `nord` and always warned would pass every
/// assertion above.
#[test]
fn a_known_theme_in_the_config_file_is_reported_from_the_file_and_warns_about_nothing() {
    let dir = fresh_config_dir("file-known");
    std::fs::write(dir.join("config.toml"), "[theme]\nname = \"gruvbox\"\n").expect("write config");
    let run = |args: &[&str]| {
        bin("file-known", &dir)
            .args(args)
            .output()
            .expect("run tasqx")
    };

    let get = run(&["config", "get", "theme.name"]);
    assert_eq!(String::from_utf8_lossy(&get.stdout).trim(), "gruvbox");
    let err = String::from_utf8_lossy(&get.stderr);
    assert!(
        !err.contains("unknown theme"),
        "a real theme must warn about nothing: {err}"
    );

    let list = run(&["--json", "config", "list"]);
    let v: serde_json::Value = serde_json::from_slice(&list.stdout).expect("JSON");
    let row = v["settings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["key"] == "theme.name")
        .unwrap();
    assert_eq!(row["value"], "gruvbox");
    assert_eq!(row["source"], "config.toml", "the file really did win here");
}

/// P3a: the terminal table padded and truncated by CHAR COUNT, so a CJK or
/// emoji title shifted every column to its right and `tasqx list` stopped being
/// a table.
///
/// This drives the REAL BINARY rather than the renderer, because the finding is
/// about bytes reaching a terminal: the titles travel through argv, through the
/// store, through JSON and back out through the render path, and a unit test
/// that hands the renderer a `Value` skips every one of those. Width is measured
/// with `unicode_width` directly rather than through the CLI's own helper, so a
/// wrong width function cannot make its own output look right.
#[test]
fn the_task_table_stays_aligned_when_a_title_is_not_ascii() {
    use unicode_width::UnicodeWidthStr;

    let dir = fresh_config_dir("wide-table");
    let run = |args: &[&str]| {
        bin("wide-table", &dir)
            .args(args)
            .output()
            .expect("run tasqx")
    };
    run(&["init", "work"]);

    // One entry per way a char count and a cell count can disagree: two-cell
    // ideographs, a zero-cell combining mark, a five-char/two-cell emoji ZWJ
    // sequence, and a two-char/two-cell skin-tone cluster. Plus a CJK title long
    // enough that it MUST be truncated, which is where a char-counting truncate
    // overflowed the column by 33 cells.
    let titles = [
        "plain ascii",
        "\u{6f22}\u{5b57}\u{30c6}\u{30b9}\u{30c8}",
        "e\u{301}accent",
        "\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f466} family",
        "\u{1f44d}\u{1f3fd} thumb",
        &"\u{4e2d}\u{6587}".repeat(30),
    ];
    for t in titles {
        let out = run(&["add", t]);
        assert!(
            out.status.success(),
            "add {t:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    let out = run(&["list"]);
    let stdout = String::from_utf8(out.stdout).expect("UTF-8");
    // Summary, blank, header — the three lines `render::task_table` draws
    // before its first row.
    const CHROME: usize = 3;
    let rows: Vec<&str> = stdout.lines().skip(CHROME).take(titles.len()).collect();
    assert_eq!(
        rows.len(),
        titles.len(),
        "expected one row per task:\n{stdout}"
    );

    // Every task carries the same project, due and tags, so the rows differ
    // ONLY in the title — equal display width is exactly "the title column held
    // its 36 cells". The header is included: a table whose rows agree with each
    // other but not with their own column labels is still misaligned.
    let want = rows[0].width();
    for (row, title) in rows.iter().zip(titles) {
        assert_eq!(
            row.width(),
            want,
            "row for {title:?} is {} cells, not {want}:\n{stdout}",
            row.width()
        );
    }
    let header = stdout.lines().nth(CHROME - 1).expect("header");
    let project_col = header.find("PROJECT").expect("PROJECT header");
    let project_col = header[..project_col].width();
    for (row, title) in rows.iter().zip(titles) {
        let at = row
            .find("work")
            .unwrap_or_else(|| panic!("no project cell for {title:?}"));
        assert_eq!(
            row[..at].width(),
            project_col,
            "the PROJECT column moved for {title:?}:\n{stdout}"
        );
    }
}

/// P3b: `tasqx why` printed `age  -0.00`. The age term is
/// `(age_days * 0.01).min(1.0)` over `age_days = (-age).max(0.0)`, and a task
/// created inside the second the clock is read has `age == 0.0` — so the
/// negation hands `max` two zeros that compare equal and it is free to return
/// the `-0.0`, which the multiply carries and `{:.2}` faithfully prints,
/// telling the reader a term subtracted urgency when it contributed none.
///
/// The unit test in `render` is the one that can SCHEDULE the value; this is the
/// end-to-end backstop over the whole path, on the input that produced it in the
/// original report — a task created a moment ago.
#[test]
fn why_prints_no_negative_zero_component() {
    let dir = fresh_config_dir("why-negzero");
    let run = |args: &[&str]| {
        bin("why-negzero", &dir)
            .args(args)
            .output()
            .expect("run tasqx")
    };
    run(&["init", "work"]);
    run(&["add", "fresh"]);

    let out = run(&["why", "1"]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("age"),
        "no age component to check:\n{stdout}"
    );
    assert!(
        !stdout.contains("-0"),
        "a component rendered as negative zero:\n{stdout}"
    );
}

/// P3c: an out-of-range date was refused with `jiff`'s internals — "parameter
/// 'Unix timestamp seconds' is not in the required range of …" — naming neither
/// the value typed nor anything that would have worked.
///
/// Both spellings of the same request are driven: the `due:` sugar the CLI
/// parses itself and the `--due` flag, because they reach `parse_when` from two
/// different places in `lib.rs` and a fix wired into one would leave the other
/// leaking. And `scheduled`, because it is a third call site of the same
/// function on the same command.
#[test]
fn an_out_of_range_date_is_refused_in_this_tools_words() {
    let dir = fresh_config_dir("date-range");
    let run = |args: &[&str]| {
        bin("date-range", &dir)
            .args(args)
            .output()
            .expect("run tasqx")
    };
    run(&["init", "work"]);

    for args in [
        vec!["add", "probe", "due:9999-12-31"],
        vec!["add", "probe", "--due", "9999-12-31T23:59"],
        vec!["add", "probe", "--scheduled", "9999-12-31"],
    ] {
        let out = run(&args);
        let err = String::from_utf8_lossy(&out.stderr);
        assert_eq!(
            out.status.code(),
            Some(2),
            "{args:?} should be bad_request: {err}"
        );
        assert!(
            err.contains("9999-12-31"),
            "{args:?}: value not named: {err}"
        );
        assert!(
            err.contains("9999-12-30"),
            "{args:?}: no usable bound named: {err}"
        );
        for leak in ["Unix timestamp", "parameter", "overflowed", "-377705023201"] {
            assert!(
                !err.contains(leak),
                "{args:?}: jiff internals leaked ({leak:?}): {err}"
            );
        }
    }

    // The near side of the boundary still works — a guard that only proved the
    // refusal would be satisfied by a parser that refused every date.
    let ok = run(&["add", "probe", "due:9999-12-30"]);
    assert!(
        ok.status.success(),
        "a storable date was refused: {}",
        String::from_utf8_lossy(&ok.stderr)
    );
}

/// #352: every table `tasqx` prints fits the terminal it is printed on.
///
/// `projects` laid itself out with `format!("{:<7}  {:<24}  {:<9}  {}")` and an
/// unbounded DESCRIPTION, `config list` sized to its content and never to the
/// terminal, `report` read the width but kept every numeric column at a fixed
/// 10 or 12 cells and so still overflowed at 60, and the memory records
/// printed a fixed-length snippet whatever the width. A terminal wraps an
/// over-long row, and a wrapped row destroys the alignment of every column at
/// once, the failure `TaskCols::fit` exists to prevent in `list`.
///
/// Every violation is collected before failing, so one red run names all the
/// surfaces rather than the first.
#[test]
fn every_table_fits_a_sixty_column_terminal() {
    use unicode_width::UnicodeWidthStr;

    // The tag is this long on purpose. `theme list` names the directory it read
    // user themes from, and a path is one unbreakable word, so whether the line
    // fit sixty columns was decided by the length of the machine's temp dir:
    // the guard held on Linux (`/tmp/…`) and failed on the Windows and macOS
    // runners (`C:\Users\RUNNER~1\AppData\Local\Temp\…`, `/var/folders/…`).
    // That is the fixture measuring the tmp dir rather than the renderer. A tag
    // wider than the terminal on its own puts the path past sixty cells
    // everywhere, so the guard now bites on every platform or on none.
    let tag = "narrow-tables-in-a-config-dir-whose-path-no-sixty-column-terminal-can-hold";
    let dir = fresh_config_dir(tag);
    let run = |args: &[&str]| {
        bin(tag, &dir)
            .env("COLUMNS", "60")
            .args(args)
            .output()
            .expect("run tasqx")
    };
    let long = "a description long enough that no sixty-column terminal \
                could hold it on one line beside the rest of its row";
    for args in [
        &["init", "reporting-redesign-for-width", "--desc", long][..],
        &["init", "second"],
        &["add", "estimate me", "est:4h"],
        &[
            "memory",
            "add",
            "A memory title long enough to overflow a narrow terminal by itself",
            long,
            "--source",
            "docs/some/deeply/nested/path/to/a/source-file.md",
        ],
        // The task `next` hands out: overdue and H, with a title, a project
        // and tags that cannot all share one sixty-column line.
        &[
            "add",
            "A task title long enough that next has to cut it on a narrow terminal",
            "--project",
            "reporting-redesign-for-width",
            "due:yesterday",
            "!high",
            "+alpha",
            "+beta",
        ],
    ] {
        let out = run(args);
        assert!(
            out.status.success(),
            "seeding `{}` failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr)
        );
    }

    // A user theme, so `theme list` draws FROM and names the directory it read
    // them from, which is the line that can run past the terminal.
    std::fs::create_dir_all(dir.join("themes")).unwrap();
    std::fs::write(
        dir.join("themes").join("ocean.toml"),
        "name = \"ocean\"\nextends = \"nord\"\n",
    )
    .unwrap();

    let mut over = Vec::new();
    for args in [
        &["projects"][..],
        &["config", "list"],
        &["report"],
        &["memory", "list"],
        &["memory", "search", "memory"],
        &["theme", "list"],
        &["theme", "show"],
        // Not tables, but the prose under them ran past 60 (#346): the
        // agenda's undated note is the one this store produces.
        &["agenda"],
        &["next"],
    ] {
        let out = run(args);
        assert!(out.status.success(), "`tasqx {}` failed", args.join(" "));
        let text = String::from_utf8(out.stdout).expect("UTF-8");
        for line in text.lines().filter(|l| l.width() > 60) {
            over.push(format!(
                "tasqx {} ({}): {line}",
                args.join(" "),
                line.width()
            ));
        }
    }
    assert!(
        over.is_empty(),
        "lines wider than a 60-column terminal:\n{}",
        over.join("\n")
    );
}

/// D121: off a terminal, `memory list` is a table: one line per doc, the id
/// on the same line as the title it names, under a header and a summary.
///
/// It was three lines per doc: the title with its source in parentheses, a
/// snippet with frontmatter and markdown leaking into it, and a whole line for
/// the id, closed by `N doc(s) of M`. Every row had the same weight, and a
/// reader who grepped for a title got a line without the id `memory show`
/// needs.
#[test]
fn memory_list_off_a_terminal_is_one_line_per_doc() {
    let dir = fresh_config_dir("memory-plain");
    let run = |args: &[&str]| {
        bin("memory-plain", &dir)
            .env("COLUMNS", "120")
            .args(args)
            .output()
            .expect("run tasqx")
    };
    let add = |title: &str, body: &str| {
        let out = run(&["--json", "memory", "add", "--", title, body]);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let v: serde_json::Value = serde_json::from_slice(&out.stdout).expect("json");
        v["id"].as_str().expect("an id").to_string()
    };
    let first = add(
        "Deploy checklist",
        "---\nname: deploy\n---\nRun the smoke tests.",
    );
    let second = add("Release notes style", "Write them for users.");

    let out = run(&["memory", "list"]);
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).expect("UTF-8");
    let lines: Vec<&str> = text.lines().collect();
    assert!(lines[0].contains("2 docs"), "no summary line: {text}");
    let header = lines
        .iter()
        .position(|l| l.contains("TITLE") && l.contains("ID"))
        .unwrap_or_else(|| panic!("no header: {text}"));
    for (title, id) in [
        ("Deploy checklist", &first),
        ("Release notes style", &second),
    ] {
        let row = lines[header + 1..]
            .iter()
            .find(|l| l.contains(title))
            .unwrap_or_else(|| panic!("no row for {title}: {text}"));
        assert!(
            row.contains(id.as_str()),
            "the id is not on the row: {row:?}"
        );
    }
    assert_eq!(
        lines.len(),
        header + 3,
        "one line per doc and nothing more: {text}"
    );
    assert!(!text.contains("doc(s)"), "the old trailer: {text}");
    assert!(!text.contains("---"), "frontmatter leaked: {text}");
}

/// D125: `memory search` prints one record per hit: the title, where it
/// came from and the handle that opens it on one line, the words that matched
/// under it, cut to the terminal.
///
/// It printed three lines per hit (the title with `(doc · source)`, the
/// snippet, and `id <uuid>` on a line of its own), every line at the same
/// weight, and closed on `N hit(s)`. #346's first cut made it a table, and at
/// 60 and 80 columns the 36-cell id left room for the title alone: the matched
/// words were gone, and an annotation showed an id `memory show` refuses.
#[test]
fn memory_search_off_a_terminal_is_a_record_per_hit() {
    use unicode_width::UnicodeWidthStr;

    let dir = fresh_config_dir("memory-search-table");
    let run = |args: &[&str]| {
        bin("memory-search-table", &dir)
            .env("COLUMNS", "60")
            .args(args)
            .output()
            .expect("run tasqx")
    };
    let mut ids = Vec::new();
    for (title, body) in [
        ("Deploy checklist", "Run the smoke tests before the deploy."),
        (
            "Release notes style",
            "Write them for users, not for the deploy log.",
        ),
        ("Unrelated", "Nothing to see."),
    ] {
        let out = run(&["--json", "memory", "add", "--", title, body]);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let v: serde_json::Value = serde_json::from_slice(&out.stdout).expect("json");
        ids.push(v["id"].as_str().expect("an id").to_string());
    }
    for args in [
        &["init", "work"][..],
        &["add", "Ship the thing"],
        &["annotate", "1", "the deploy went out on friday"],
    ] {
        assert!(run(args).status.success(), "seeding `{}`", args.join(" "));
    }

    let out = run(&["memory", "search", "deploy"]);
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).expect("UTF-8");
    let lines: Vec<&str> = text.lines().collect();
    assert!(
        lines[0].starts_with("\"deploy\"") && lines[0].contains("3 hits"),
        "the summary must name the query, set off, and what it found: {text}"
    );
    for l in &lines {
        assert!(l.width() <= 60, "{} cells at 60: {l:?}\n{text}", l.width());
    }
    let record = |head: &str, handle: &str| {
        let at = lines
            .iter()
            .position(|l| l.starts_with(head))
            .unwrap_or_else(|| panic!("no record for {head}: {text}"));
        assert!(
            lines[at].contains(handle),
            "the handle is not on the title's line: {:?}",
            lines[at]
        );
        assert!(
            lines[at + 1].starts_with("  ") && lines[at + 1].contains("deploy"),
            "the matched words are not under the title: {text}"
        );
    };
    record("Deploy checklist", &ids[0]);
    record("Release notes style", &ids[1]);
    // An annotation's handle is its task, the one `tasqx show` takes: the
    // annotation's own id is refused by `memory show`.
    record("Ship the thing", "annotation on #1");
    assert_eq!(
        lines.len(),
        2 + 2 * 3,
        "two lines per hit and nothing more: {text}"
    );
    assert!(!text.contains("hit(s)"), "the old trailer: {text}");

    // Bounded: both numbers, and the exact flag that shows the rest (rule 10).
    let out = run(&["memory", "search", "--limit", "1", "deploy"]);
    let text = String::from_utf8(out.stdout).expect("UTF-8");
    assert!(
        text.lines()
            .next()
            .is_some_and(|l| l.contains("3 hits") && l.contains("1 shown")),
        "a bounded search must name both numbers: {text}"
    );
    assert!(
        text.contains("--limit 3"),
        "the flag that shows every hit is not named: {text}"
    );

    // A miss names the expression that produced it (D69). The summary's label
    // is cut to half the width, so the note carries it WHOLE: round 1 asserted
    // exactly one copy, which this round's review overturned (D125(a)).
    let out = run(&["memory", "search", "zebra"]);
    let text = String::from_utf8(out.stdout).expect("UTF-8");
    assert!(
        text.contains("0 hits") && text.contains("nothing matched"),
        "{text}"
    );
    let note = text
        .lines()
        .find(|l| l.contains("nothing matched"))
        .unwrap_or_else(|| panic!("no miss note: {text}"));
    assert!(
        note.contains("\"zebra\""),
        "the note does not carry the expression: {note:?}"
    );

    // D193: no entry holds both words, so the any-word fallback answers and
    // the screen says so rather than passing a partial match off as a full one.
    // Words only: in hybrid mode meaning answers first and the OR never runs
    // (D196).
    let out = run(&["memory", "search", "--mode", "lexical", "smoke", "friday"]);
    let text = String::from_utf8(out.stdout).expect("UTF-8");
    assert!(
        text.lines()
            .next()
            .is_some_and(|l| l.contains("\"smoke\" OR \"friday\"") && l.contains("2 hits")),
        "the summary names the OR that ran: {text}"
    );
    assert!(
        text.contains("no hit had every word — these match any word"),
        "{text}"
    );
    let out = run(&[
        "--json", "memory", "search", "--mode", "lexical", "smoke", "friday",
    ]);
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).expect("json");
    assert_eq!(v["relaxed"], true, "{v}");
}

/// Task #12/D135: a doc whose body opens with `---\nkey: value\n---\n`
/// (`scripts/demo-store.py`'s own `release-process` doc, verbatim) used to
/// put the fence and the raw `key: value` line straight into the snippet:
///
///     release-process  docs/release.md  01a09c55-...
///         …How an SDK release is cut, tagged and announced --- Cut the release…
///
/// D240: `memory search --source-prefix` reaches `memory.search` as
/// `source_prefix`, so only docs whose source starts with it come back.
#[test]
fn memory_search_source_prefix_keeps_only_matching_docs() {
    let dir = fresh_config_dir("memory-search-source-prefix");
    let run = |args: &[&str]| {
        bin("memory-search-source-prefix", &dir)
            .args(args)
            .output()
            .expect("run tasqx")
    };
    for (source, title) in [(".lessons/a.md", "lesson"), ("docs/a.md", "adr")] {
        let out = run(&[
            "memory",
            "add",
            "--source",
            source,
            "--",
            title,
            "retries are bounded",
        ]);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    let out = run(&[
        "--json",
        "memory",
        "search",
        "--source-prefix",
        ".lessons/",
        "retries",
    ]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).expect("json");
    let titles: Vec<&str> = v["hits"]
        .as_array()
        .expect("hits")
        .iter()
        .map(|h| h["title"].as_str().expect("title"))
        .collect();
    assert_eq!(titles, ["lesson"], "{v}");
    assert_eq!(v["total"], 1, "{v}");
}

/// D135 indexes a leading frontmatter block as flattened prose (a derived
/// `docs.search_body`, never `docs.body` itself), so the snippet `memory
/// search` prints — the same JSON `memory.search` hands `tasqx_search_memory`
/// over MCP — carries neither the `---` delimiter nor a raw `key:` prefix,
/// and a term that lived only inside the frontmatter is still findable, while
/// `docs.body` itself (and so a `--json` read of it) stays exactly what was
/// written.
#[test]
fn memory_search_snippet_never_shows_a_frontmatter_fence() {
    let dir = fresh_config_dir("memory-search-frontmatter");
    let run = |args: &[&str]| {
        bin("memory-search-frontmatter", &dir)
            .env("COLUMNS", "100")
            .args(args)
            .output()
            .expect("run tasqx")
    };
    let out = run(&[
        "memory",
        "add",
        "--source",
        "docs/release.md",
        "--",
        "release-process",
        "---\ndescription: How an SDK release is cut, tagged and announced\n---\n\
         Cut the release branch on Monday, tag after the canary has run for a day, \
         and announce in the changelog feed once the packages are live.",
    ]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );

    let out = run(&["memory", "search", "release"]);
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).expect("UTF-8");
    assert!(
        !text.contains("---"),
        "a frontmatter delimiter leaked: {text}"
    );
    assert!(
        !text.contains("description:"),
        "raw `key: value` frontmatter leaked as body text: {text}"
    );

    // The description's own words still find the doc: flattening keeps the
    // text as prose, `memory.import`'s unrelated frontmatter cut (#228.4)
    // does not apply here.
    let out = run(&["memory", "search", "SDK"]);
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).expect("UTF-8");
    // The exact count line (review finding): a loose `contains("hits")`
    // would pass just as happily on "0 hits" as on the "1 hit" a word that
    // lives only in frontmatter must produce.
    let summary = text.lines().next().unwrap_or("");
    assert!(
        summary.trim_end().ends_with("1 hit") && !summary.contains("hits"),
        "a word that lived only in frontmatter must still find exactly one doc: {summary:?}"
    );
    assert!(text.contains("release-process"), "{text}");

    // `memory show` (`memory.get`) must agree: no client shows a raw fence.
    // `show` takes an id, not a query — reuse the id `memory search` names.
    let search_out = run(&["--json", "memory", "search", "release"]);
    let v: serde_json::Value = serde_json::from_slice(&search_out.stdout).expect("json");
    let id = v["hits"][0]["id"].as_str().expect("a doc id").to_string();
    let out = run(&["memory", "show", &id]);
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).expect("UTF-8");
    assert!(!text.contains("---"), "`memory show` still fences: {text}");
    assert!(
        text.contains("description  How an SDK release is cut"),
        "{text}"
    );

    // `--json memory show` is `memory.get`'s raw result: the stored body,
    // fence and all, so a caller reading the JSON API directly (or
    // round-tripping via `store.export`/`store.import`) never loses it — the
    // human TEXT rendering above is the only surface that flattens.
    let out = run(&["--json", "memory", "show", &id]);
    assert!(out.status.success());
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).expect("json");
    let json_body = v["body"].as_str().expect("a body field");
    assert!(
        json_body.contains("---") && json_body.contains("description:"),
        "the JSON body must stay exactly what was written: {json_body:?}"
    );
}

/// #346: `theme list` is a table. The active theme is marked in a rail, the
/// way `git branch` marks the checked-out one, and the column header is a
/// `table.label`, not a `header`.
///
/// It printed `Built-in themes` in the `header` role, a group label painted
/// as a title (`docs/maintainers/terminal-style.md` rule 12), and spent nine cells of
/// `← active` on one row.
#[test]
fn theme_list_marks_the_active_theme_in_a_rail() {
    let dir = fresh_config_dir("theme-list-table");
    std::fs::create_dir_all(dir.join("themes")).unwrap();
    std::fs::write(
        dir.join("themes").join("broken.toml"),
        "name = \"broken\"\n[roles\n",
    )
    .unwrap();
    let out = bin("theme-list-table", &dir)
        .env("COLUMNS", "100")
        .args(["--theme", "gruvbox", "theme", "list"])
        .output()
        .expect("run tasqx");
    let text = String::from_utf8(out.stdout).expect("UTF-8");
    let lines: Vec<&str> = text.lines().collect();
    assert!(
        lines[0].contains("THEME"),
        "the table opens on its header: {text}"
    );
    let row = |name: &str| {
        lines
            .iter()
            .find(|l| l.get(2..).is_some_and(|rest| rest.starts_with(name)))
            .unwrap_or_else(|| panic!("no row for {name}: {text}"))
    };
    assert!(
        row("gruvbox").starts_with("* "),
        "the active theme is not marked in the rail: {text}"
    );
    assert!(row("nord").starts_with("  "), "{text}");
    assert!(!text.contains("← active"), "{text}");
    assert!(!text.contains("Built-in themes"), "{text}");
    let broken = row("broken");
    assert!(
        broken.contains("user") && broken.contains("parse error"),
        "a user theme says it is one and that it does not load: {broken:?}"
    );
    // Where user themes come from is said once, not on every row.
    assert!(
        text.contains(&*dir.join("themes").to_string_lossy()),
        "the user theme directory is not named: {text}"
    );
}

/// Round 2 review of D125: `theme show` draws no COLOUR column where no role
/// has a colour. In `mono` it was seventeen rows of `-` (D51's rule, one
/// screen over: a column no row fills is not drawn).
#[test]
fn theme_show_drops_the_colour_column_when_no_role_has_one() {
    let dir = fresh_config_dir("theme-show-mono-colour");
    let show = |theme: &str| {
        let out = bin("theme-show-mono-colour", &dir)
            .env("COLUMNS", "100")
            .args(["theme", "show", theme])
            .output()
            .expect("run tasqx");
        String::from_utf8(out.stdout).expect("UTF-8")
    };
    let mono = show("mono");
    assert!(!mono.contains("COLOUR"), "a column of dashes: {mono}");
    assert!(
        !mono.lines().any(|l| l.contains("sample  -")),
        "a column of dashes: {mono}"
    );
    assert!(
        mono.contains("bold"),
        "the emphasis column went too: {mono}"
    );
    let nord = show("nord");
    assert!(
        nord.contains("COLOUR") && nord.contains("#88c0d0"),
        "{nord}"
    );
}

/// #346 review: a user file named like a built-in is the theme in effect
/// (`theme::load` prefers the file), so the rail marks that row and not the
/// built-in it shadows.
#[test]
fn theme_list_marks_the_user_file_that_shadows_a_builtin() {
    let dir = fresh_config_dir("theme-list-shadow");
    std::fs::create_dir_all(dir.join("themes")).unwrap();
    std::fs::write(
        dir.join("themes").join("nord.toml"),
        "name = \"nord\"\nextends = \"nord\"\n",
    )
    .unwrap();
    let out = bin("theme-list-shadow", &dir)
        .env("COLUMNS", "100")
        .args(["--theme", "nord", "theme", "list"])
        .output()
        .expect("run tasqx");
    let text = String::from_utf8(out.stdout).expect("UTF-8");
    let nords: Vec<&str> = text
        .lines()
        .filter(|l| l.get(2..).is_some_and(|rest| rest.starts_with("nord ")))
        .collect();
    assert_eq!(nords.len(), 2, "{text}");
    assert!(
        nords
            .iter()
            .any(|l| l.starts_with("* ") && l.contains("user")),
        "the file in effect is not the marked row: {text}"
    );
    assert!(
        nords
            .iter()
            .any(|l| l.starts_with("  ") && l.contains("built-in")),
        "the shadowed built-in is marked: {text}"
    );
}

/// Round 1 review of #346: FROM is drawn only when some theme came from a
/// user file. On a machine with the built-ins alone it would say `built-in`
/// on every row (D51's rule for a column no row distinguishes).
#[test]
fn theme_list_draws_from_only_when_a_user_theme_exists() {
    let dir = fresh_config_dir("theme-list-plain");
    let out = bin("theme-list-plain", &dir)
        .env("COLUMNS", "100")
        .args(["theme", "list"])
        .output()
        .expect("run tasqx");
    let text = String::from_utf8(out.stdout).expect("UTF-8");
    assert_eq!(text.lines().next(), Some("  THEME"), "{text}");
    assert!(!text.contains("built-in"), "{text}");
}

/// The themes-dir note is cut from the FRONT, and that direction is the half a
/// fit guard cannot see.
///
/// `every_table_fits_a_sixty_column_terminal` pins that this line fits, and a
/// head-first `truncate` fits exactly as well — so the whole reason a path is
/// fitted differently from a title went unguarded. What a reader needs off this
/// line is WHICH config dir the themes came from, and that is the tail: every
/// path on one machine shares its front, and the leaf is `themes` for everybody
/// alive, so it is the parent directly above it that identifies the directory.
#[test]
fn theme_list_cuts_its_themes_dir_from_the_front() {
    use unicode_width::UnicodeWidthStr;

    // Long for the same reason the fit guard's dir is: so the path is over
    // sixty cells on every platform rather than only on the runners'.
    let tag = "theme-list-tail-in-a-config-dir-whose-path-no-sixty-column-terminal-can-hold";
    let dir = fresh_config_dir(tag);
    std::fs::create_dir_all(dir.join("themes")).unwrap();
    std::fs::write(
        dir.join("themes").join("ocean.toml"),
        "name = \"ocean\"\nextends = \"nord\"\n",
    )
    .unwrap();
    let out = bin(tag, &dir)
        .env("COLUMNS", "60")
        .args(["theme", "list"])
        .output()
        .expect("run tasqx");
    let text = String::from_utf8(out.stdout).expect("UTF-8");
    // The note closes the screen, so the path is the last thing printed.
    let path_line = text
        .lines()
        .map(str::trim)
        .rfind(|l| !l.is_empty())
        .unwrap_or_else(|| panic!("the note names the themes dir: {text}"));
    assert!(
        path_line.starts_with("...") || path_line.starts_with('…'),
        "cut at the front means the ellipsis leads: {path_line:?}"
    );
    assert!(
        path_line.ends_with("themes"),
        "the directory it actually reads is the end of the path: {path_line:?}"
    );
    // The pid CLOSES this dir's name, so a tail-first cut keeps it; `tasqx-reg-`
    // OPENS it, so a head-first cut would have kept that instead. One pair of
    // assertions, and they swap places the moment the direction does.
    assert!(
        path_line.contains(&std::process::id().to_string()),
        "the name telling this config dir from another was cut away: {path_line:?}"
    );
    assert!(
        !path_line.contains("tasqx-reg-"),
        "the front every path shares survived in place of the tail: {path_line:?}"
    );
    assert!(path_line.width() <= 60, "{path_line:?}");
}

/// Round 1 review of #346: `theme show` paints a sample in each role and
/// leaves the role's NAME at the terminal's own colour. Painting the name in
/// its role made the faint roles (`muted`, `card.frame`, `priority.L`) hard to
/// read, which is rule 1 broken on the one screen about colour. And where the
/// terminal draws no hue (NO_COLOR, `mono`) the ramp row draws no swatches,
/// which were three identical grey blocks, only the band starts in the
/// emphasis each band keeps.
#[test]
fn theme_show_paints_a_sample_and_leaves_the_name_readable() {
    let dir = fresh_config_dir("theme-show-sample");
    let show = |theme: &str, no_color: bool| {
        let mut c = bin("theme-show-sample", &dir);
        c.env("COLUMNS", "100")
            .env("TASQX_FORCE_COLOR", "1")
            .env("COLORTERM", "truecolor")
            .env("TERM", "xterm-256color")
            .args(["theme", "show", theme]);
        if no_color {
            c.env("NO_COLOR", "1");
        } else {
            c.env_remove("NO_COLOR");
        }
        String::from_utf8(c.output().expect("run tasqx").stdout).expect("UTF-8")
    };
    let nord = show("nord", false);
    let muted = nord
        .lines()
        .find(|l| l.starts_with("muted"))
        .unwrap_or_else(|| panic!("the muted row's name is painted: {nord:?}"));
    let sample = muted.find("sample").expect("a sample cell");
    assert!(
        muted[..sample].contains('\u{1b}'),
        "the sample is not painted: {muted:?}"
    );
    let ramp = nord
        .lines()
        .find(|l| l.starts_with("urgency.ramp"))
        .expect("a ramp row");
    assert!(
        ramp.contains('█'),
        "the hued ramp lost its swatches: {ramp:?}"
    );

    for (theme, no_color) in [("nord", true), ("mono", false)] {
        let out = show(theme, no_color);
        let ramp = out
            .lines()
            .find(|l| l.starts_with("urgency.ramp"))
            .expect("a ramp row");
        assert!(
            !ramp.contains('█'),
            "{theme}, NO_COLOR={no_color}: swatches with no hue to show: {ramp:?}"
        );
    }
}

/// #346: `theme show` says what each role IS, not seventeen times `sample
/// text`. Each row names the role, draws a sample in it, and gives its
/// colour and its emphasis in words.
///
/// Under `NO_COLOR` and in `mono` the old preview was the same grey bar on
/// every row, so it said nothing on exactly the terminals where a theme author
/// most needs to know what a role does.
#[test]
fn theme_show_names_each_roles_colour_and_emphasis() {
    let dir = fresh_config_dir("theme-show-table");
    let show = |theme: &str| {
        let out = bin("theme-show-table", &dir)
            .env("COLUMNS", "100")
            .args(["theme", "show", theme])
            .output()
            .expect("run tasqx");
        String::from_utf8(out.stdout).expect("UTF-8")
    };
    let nord = show("nord");
    assert!(!nord.contains("sample text"), "{nord}");
    assert!(
        nord.lines()
            .any(|l| l.contains("ROLE") && l.contains("COLOUR")),
        "no header: {nord}"
    );
    let accent = nord
        .lines()
        .find(|l| l.trim_start().starts_with("accent"))
        .unwrap_or_else(|| panic!("no accent row: {nord}"));
    assert!(
        accent.contains("#88c0d0"),
        "the accent row does not name its colour: {accent:?}"
    );

    let mono = show("mono");
    let header = mono
        .lines()
        .find(|l| l.trim_start().starts_with("header"))
        .unwrap_or_else(|| panic!("no header row: {mono}"));
    assert!(
        header.contains("bold"),
        "mono's roles differ only in emphasis, so the row must say which: {header:?}"
    );
}

/// D301: a role that paints a background says so in both of `theme show`'s
/// answers. The text preview names the pair even piped, where the sample
/// cannot show it, and the JSON carries `bg` beside `fg`.
#[test]
fn theme_show_names_a_roles_background() {
    let dir = fresh_config_dir("theme-show-bg");
    let out = bin("theme-show-bg", &dir)
        .env("COLUMNS", "120")
        .args(["theme", "show", "slate"])
        .output()
        .expect("run tasqx");
    let text = String::from_utf8(out.stdout).expect("UTF-8");
    let band = text
        .lines()
        .find(|l| l.trim_start().starts_with("surface.selected"))
        .unwrap_or_else(|| panic!("no surface.selected row: {text}"));
    assert!(
        band.contains("#0c2424") && band.contains("#9ce7d4"),
        "the band row must name its text and its background: {band:?}"
    );

    let out = bin("theme-show-bg", &dir)
        .args(["--json", "theme", "show", "slate"])
        .output()
        .expect("run tasqx");
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).expect("JSON");
    let roles = v
        .get("roles")
        .or_else(|| v.pointer("/data/roles"))
        .expect("roles");
    assert_eq!(roles["surface.selected"]["bg"], "#9ce7d4", "{v}");
    assert_eq!(roles["surface.selected"]["fg"], "#0c2424", "{v}");
    assert_eq!(roles["accent"]["bg"], serde_json::Value::Null, "{v}");
}

/// D119's `theme show` ramp line fits the terminal it is printed on.
///
/// The band preview carries a note saying what 12 means, and at 60 columns the
/// line ran to 66 and wrapped. The note is dropped rather than the line cut,
/// because the swatches and their band starts are the preview and the note
/// only explains it (`docs/maintainers/terminal-style.md` rule 9). It returns at a width
/// that holds it.
#[test]
fn the_theme_show_ramp_line_fits_and_drops_its_note_rather_than_wrap() {
    use unicode_width::UnicodeWidthStr;

    let dir = fresh_config_dir("theme-show-width");
    let show = |cols: &str| {
        let out = bin("theme-show-width", &dir)
            .env("COLUMNS", cols)
            .args(["theme", "show", "nord"])
            .output()
            .expect("run tasqx");
        String::from_utf8(out.stdout).expect("UTF-8")
    };

    let narrow = show("60");
    let ramp = narrow
        .lines()
        .find(|l| l.contains("urgency.ramp"))
        .unwrap_or_else(|| panic!("no ramp line:\n{narrow}"));
    assert!(ramp.width() <= 60, "{} cells at 60: {ramp:?}", ramp.width());
    assert!(ramp.contains(" 12"), "the band starts were cut: {ramp:?}");

    let wide = show("100");
    assert!(
        wide.contains("as urgent as overdue"),
        "the note is gone even where it fits:\n{wide}"
    );
}

/// The same char-vs-cell rule on `tasqx config list`, whose VALUE column carries
/// a project name the user chose. The value is the data the reader came to
/// read, so it is kept whole wherever the terminal can hold it. Only a
/// terminal too narrow for it gets an ellipsis, since a wrapped row would
/// break every column (#352), and `config get` prints the value whole.
#[test]
fn the_config_table_stays_aligned_when_a_value_is_not_ascii() {
    use unicode_width::UnicodeWidthStr;

    let dir = fresh_config_dir("wide-config");
    let run = |args: &[&str]| {
        bin("wide-config", &dir)
            .args(args)
            .output()
            .expect("run tasqx")
    };
    // `default_project` is free text the user picks, and it lands in this table.
    run(&["init", "\u{6f22}\u{5b57}"]);

    let out = run(&["config", "list"]);
    let stdout = String::from_utf8(out.stdout).expect("UTF-8");
    let header = stdout.lines().next().expect("header");
    let source_col = header[..header.find("SOURCE").expect("SOURCE header")].width();
    for row in stdout.lines().skip(1).filter(|l| !l.trim().is_empty()) {
        // SOURCE is the last field on the row, and `rfind` takes its LAST
        // occurrence — which matters, because `default` is also a substring of
        // the `default_project` key sitting in column one.
        let Some(last) = row.split_whitespace().last() else {
            continue;
        };
        let at = row.rfind(last).expect("the field came from this row");
        assert_eq!(
            row[..at].width(),
            source_col,
            "the SOURCE column moved on this row:\n{stdout}"
        );
    }
    assert!(
        stdout.contains("\u{6f22}\u{5b57}"),
        "the value must still be shown whole:\n{stdout}"
    );
}

/// `detail.time_format` has three meanings and no more. A fourth value would
/// persist happily and then be read as the default on every run — the config
/// equivalent of answering `ok` to a write that changes nothing — so the refusal
/// belongs at `config set`, and it has to name the vocabulary it is holding the
/// user to.
///
/// End-to-end because the registry check and the exit code are two different
/// facts: validation that returns an error nothing surfaces still exits 0.
#[test]
fn config_set_refuses_an_unknown_detail_time_format() {
    let dir = fresh_config_dir("timefmt");
    let out = bin("timefmt", &dir)
        .args(["config", "set", "detail.time_format", "xyz"])
        .output()
        .expect("config set");
    assert!(!out.status.success(), "an unknown value must be refused");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("iso"),
        "the error must list the valid values, got: {stderr}"
    );

    // And a valid one still works.
    assert!(bin("timefmt", &dir)
        .args(["config", "set", "detail.time_format", "relative"])
        .status()
        .expect("config set")
        .success());
}

/// #55 — `tasqx undo` end to end, through the real binary.
///
/// The binary and not a unit test for the two things that only exist above the
/// engine: the exit code a script branches on (5 for an operation outside the
/// closed set), and the fact that an argument-free verb reaches its handler at
/// all — `undo` has no ref to mistype, so a verb that never routed would look
/// identical to one that had nothing to do.
#[test]
fn undo_reverses_the_last_change_and_refuses_the_operations_it_cannot() {
    let dir = fresh_config_dir("undoverb");
    let run = |args: &[&str]| {
        bin("undoverb", &dir)
            .args(args)
            .output()
            .expect("run tasqx")
    };
    let ok = |args: &[&str]| -> String {
        let out = run(args);
        assert!(
            out.status.success(),
            "{args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).to_string()
    };

    ok(&["init", "work"]);
    ok(&["add", "paint the hall"]);
    ok(&["tag", "1", "api", "release"]);
    ok(&["untag", "1", "api"]);

    // The line has to name the operation AND the task: `undo` takes no
    // argument, so this is the user's only confirmation that it hit the thing
    // they meant.
    let undone = ok(&["undo"]);
    // D126 names the operation by the verb that did it (`untag` for
    // `tag.remove`).
    assert!(
        undone.contains("undid untag") && undone.contains("#1"),
        "the undo line must name the operation and the task: {undone}"
    );
    assert!(
        undone.contains("paint the hall"),
        "and the title — a short_id alone is not recognizable at a glance: {undone}"
    );
    assert!(undone.contains("+api"), "and what came back: {undone}");
    let shown = ok(&["--json", "show", "1"]);
    assert!(
        shown.contains(r#""api""#),
        "the tag must really be back in the store: {shown}"
    );

    // Rule 1: the reversed event stays in the log, with the compensating one
    // behind it. `chart` reads the log, so a rewritten history would show here.
    let log = ok(&["--json", "chart", "throughput"]);
    assert!(!log.is_empty(), "chart must still read the log: {log}");

    // There is no redo: the second undo finds the first one as the newest event.
    let again = run(&["undo"]);
    assert_eq!(
        again.status.code(),
        Some(5),
        "undo of an undo must refuse; stdout was {}",
        String::from_utf8_lossy(&again.stdout)
    );
    assert!(
        String::from_utf8_lossy(&again.stderr).contains("no redo"),
        "the refusal must say why: {}",
        String::from_utf8_lossy(&again.stderr)
    );

    // An operation outside the closed set refuses BY NAME and points at the
    // verb that does take it back — exit 5, and the store untouched.
    ok(&["start", "1"]);
    let refused = run(&["undo"]);
    assert_eq!(
        refused.status.code(),
        Some(5),
        "starting a task is not undoable; stdout was {}",
        String::from_utf8_lossy(&refused.stdout)
    );
    let stderr = String::from_utf8_lossy(&refused.stderr);
    assert!(
        stderr.contains("`start`") && stderr.contains("tasqx stop"),
        "the refusal must name the op and the way back: {stderr}"
    );
    let shown = ok(&["--json", "show", "1"]);
    assert!(
        shown.contains(r#""status": "active""#) || shown.contains(r#""status":"active""#),
        "a refused undo must leave the task exactly as it was: {shown}"
    );

    // The alias DESIGN promised. A verb whose alias never routes is the shape
    // that let `tag`/`untag` sit in the spec unbuilt.
    ok(&["stop", "1"]);
    ok(&["annotate", "1", "wrong task"]);
    let aliased = ok(&["u"]);
    assert!(
        aliased.contains("undid annotate"),
        "`tasqx u` must be `tasqx undo`: {aliased}"
    );
}

/// #52 — `tag`/`untag` end to end, through the real binary.
///
/// The binary and not a unit test, for three reasons that all live above the
/// engine: the exit code a script branches on (4 for a tag the task does not
/// have), the tag *vocabulary* — argv is where `+api` and `api` have to become
/// one name — and the fact that a verb reaches its handler at all. DESIGN listed
/// `tag`/`untag` as shipped MVP while `tasqx tag --help` failed, which is
/// exactly the shape a test below the argv layer cannot see.
#[test]
fn tag_and_untag_agree_with_sugar_and_refuse_a_tag_the_task_lacks() {
    let dir = fresh_config_dir("tagverb");
    let run = |args: &[&str]| bin("tagverb", &dir).args(args).output().expect("run tasqx");
    let ok = |args: &[&str]| -> String {
        let out = run(args);
        assert!(
            out.status.success(),
            "{args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).to_string()
    };

    ok(&["init", "work"]);
    ok(&["add", "paint the hall"]);

    // The two spellings must name ONE tag. `+api` sent verbatim would create a
    // tag literally called `+api`: invisible beside the `api` the `modify +tag`
    // sugar writes, and unreachable by the `+api` filter token that reads it.
    ok(&["tag", "1", "+api", "api", "release"]);
    let shown = ok(&["--json", "show", "1"]);
    assert!(
        shown.contains(r#""api""#) && !shown.contains(r#""+api""#),
        "`+api` and `api` must be one tag, stored without the sigil: {shown}"
    );
    assert_eq!(
        shown.matches(r#""api""#).count(),
        1,
        "the duplicate must collapse rather than being stored twice: {shown}"
    );

    // The human line names what changed AND what remains: "tags: +release" on
    // its own is the line a removal that did nothing would also print.
    let removed = ok(&["untag", "1", "api"]);
    assert!(
        removed.contains("untagged") && removed.contains("+api"),
        "the removal line must name the tag it took: {removed}"
    );
    assert!(
        removed.contains("+release"),
        "and the set that remains: {removed}"
    );

    // D52: a tag the task does not have is exit 4, and nothing is removed.
    let miss = run(&["untag", "1", "release", "blockign"]);
    assert_eq!(
        miss.status.code(),
        Some(4),
        "a tag the task lacks must not answer ok; stdout was {}",
        String::from_utf8_lossy(&miss.stdout)
    );
    let stderr = String::from_utf8_lossy(&miss.stderr);
    assert!(
        stderr.contains("blockign") && stderr.contains("release"),
        "the refusal must name the missing tag and the real ones: {stderr}"
    );
    let shown = ok(&["--json", "show", "1"]);
    assert!(
        shown.contains(r#""release""#),
        "the removable half of an all-or-nothing call must survive it: {shown}"
    );

    // A bare `+` names no tag. In `add` it falls through to the title (C6);
    // here there is no title, so the choice is a refusal or a silent deletion.
    let bare = run(&["tag", "1", "+"]);
    assert_eq!(
        bare.status.code(),
        Some(2),
        "a bare `+` must be refused, not silently dropped"
    );
}

/// #53 — the CLI `archive` verb, end to end through the real binary.
///
/// `project.archive` shipped with the engine and was reachable over the JSON API
/// and MCP, and from the terminal not at all: D22 wrote the rule down ("archiving
/// the current default clears it") together with the sentence "there is no CLI
/// `archive` verb today … when one lands it renders `default_cleared`". This is
/// that verb, and the assertion is deliberately about the terminal rather than
/// the engine — the engine half is pinned in the core suite. What only the binary
/// can show is the exit code a script branches on, the words the user reads, and
/// whether the default really moved underneath them.
///
/// The default-clearing branch is the whole reason the verb needs copy. A `tasqx
/// archive work` that printed nothing but "Project work archived" would change
/// where every later bare `tasqx add` lands with nobody told — this project's
/// recurring failure, arriving through the one verb that had no terminal.
#[test]
fn archive_retires_a_project_and_says_when_it_cleared_the_default() {
    let dir = fresh_config_dir("archiveverb");
    let run = |args: &[&str]| {
        bin("archiveverb", &dir)
            .args(args)
            .output()
            .expect("run tasqx")
    };
    let ok = |args: &[&str]| -> String {
        let out = run(args);
        assert!(
            out.status.success(),
            "{args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).to_string()
    };

    // `work` is created first, so it is the store's default (D21).
    ok(&["init", "work"]);
    ok(&["init", "side"]);
    ok(&["add", "keep this", "--project", "side"]);

    // Archiving a NON-default project leaves the default alone — and says so,
    // rather than saying nothing: silence is also what the cleared case would
    // print if the field were dropped.
    let quiet = ok(&["archive", "side"]);
    assert!(quiet.contains("side"), "must name the project: {quiet}");
    assert!(
        quiet.contains("unchanged"),
        "the untouched default must be stated, not implied: {quiet}"
    );
    let listed = ok(&["--json", "projects"]);
    assert!(
        !listed.contains("side"),
        "an archived project must drop out of `projects`: {listed}"
    );
    let all = ok(&["--json", "projects", "--all"]);
    assert!(
        all.contains("side"),
        "`--all` must still show it — archiving is a shelf, not a delete: {all}"
    );
    // The tasks are untouched: still there, still in the project. Read as JSON
    // rather than as a substring, because `--json` pretty-prints and a
    // hand-spelled `"project":"side"` would be a test that passes on the
    // formatter rather than on the value.
    let shown: serde_json::Value =
        serde_json::from_str(&ok(&["--json", "show", "1"])).expect("show --json");
    assert_eq!(
        shown["project"], "side",
        "archiving a project must not touch its tasks: {shown}"
    );

    // D22, the loud half: archiving the CURRENT default clears the default.
    let loud = ok(&["archive", "work"]);
    assert!(
        !loud.contains("unchanged"),
        "the default was cleared and the line says it was not: {loud}"
    );
    assert!(
        loud.contains("default project"),
        "the default moved and the line does not say so: {loud}"
    );
    assert!(
        loud.contains("tasqx use"),
        "must name the way to point the default somewhere again: {loud}"
    );

    // And the outcome the user actually gets: a bare `add` is now projectless,
    // the same state a fresh store is in.
    //
    // What this does NOT prove, stated plainly, because it was measured rather
    // than assumed: it does not prove the ARCHIVE cleared the key. Deleting
    // `clear_config` from `project_archive` leaves this assertion green, because
    // every CLI command opens the store afresh and D23(b)'s stale-default repair
    // (`storage::repair_stale_default_project`) deletes a default naming an
    // archived project on the way in. The two mechanisms are indistinguishable
    // from a process boundary. The engine half is pinned inside one Engine by
    // `archiving_the_default_project_clears_the_default_and_reports_it` in the
    // core suite, which does redden for that mutation.
    ok(&["add", "homeless"]);
    let shown: serde_json::Value =
        serde_json::from_str(&ok(&["--json", "show", "2"])).expect("show --json");
    assert_eq!(
        shown["project"],
        serde_json::Value::Null,
        "the default was reported cleared and a bare add still landed in it: {shown}"
    );

    // Validation happens at the edge, in the core, exactly as `use` does it:
    // an unknown name is exit 4 naming it, and a blank one is exit 2.
    let unknown = run(&["archive", "nope"]);
    assert_eq!(
        unknown.status.code(),
        Some(4),
        "an unknown project must be not_found; stdout was {}",
        String::from_utf8_lossy(&unknown.stdout)
    );
    assert!(
        String::from_utf8_lossy(&unknown.stderr).contains("nope"),
        "the refusal must name what the caller got wrong: {}",
        String::from_utf8_lossy(&unknown.stderr)
    );
    assert_eq!(
        run(&["archive", ""]).status.code(),
        Some(2),
        "an empty name is bad_request, as it is on `use` (D36)"
    );

    // And the refusal this verb shipped without: archiving `side` a SECOND time
    // changes nothing, so it must not answer like the run that retired it. It
    // used to print the same success line at exit 0 — see the dedicated test
    // below, which is where the reasoning lives.
    let again = run(&["archive", "side"]);
    assert_eq!(
        again.status.code(),
        Some(5),
        "a second archive changes nothing and must not exit 0; stdout was {}",
        String::from_utf8_lossy(&again.stdout)
    );
}

/// D215 at the terminal: `unarchive` is the way back from `archive`, an archived
/// project's tasks stay out of `next` until it is, and naming the project in the
/// filter reaches them anyway.
#[test]
fn unarchive_puts_a_project_back_and_next_skips_it_while_archived() {
    let dir = fresh_config_dir("unarchiveverb");
    let run = |args: &[&str]| {
        bin("unarchiveverb", &dir)
            .args(args)
            .output()
            .expect("run tasqx")
    };
    let ok = |args: &[&str]| -> String {
        let out = run(args);
        assert!(
            out.status.success(),
            "{args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).to_string()
    };

    ok(&["init", "work"]);
    ok(&["init", "old"]);
    ok(&[
        "add",
        "shelved thing",
        "--project",
        "old",
        "--priority",
        "H",
    ]);
    ok(&["add", "live thing", "--project", "work"]);
    ok(&["archive", "old"]);

    let next = ok(&["next"]);
    assert!(next.contains("live thing"), "{next}");
    assert!(!next.contains("shelved thing"), "{next}");
    let named = ok(&["next", "project:old"]);
    assert!(
        named.contains("shelved thing"),
        "naming it reaches it: {named}"
    );

    let line = ok(&["unarchive", "old"]);
    assert!(
        line.contains("old") && line.contains("unarchived"),
        "must name the project and what happened: {line}"
    );
    assert!(
        line.contains("1 open task is back in `next`"),
        "and what that puts back in front of next: {line}"
    );
    let next = ok(&["next"]);
    assert!(next.contains("shelved thing"), "back in rotation: {next}");

    let again = run(&["unarchive", "old"]);
    assert_eq!(again.status.code(), Some(5), "not archived is a conflict");
    let unknown = run(&["unarchive", "nope"]);
    assert_eq!(unknown.status.code(), Some(4), "unknown is not_found");
}

/// The #53 review's first finding, at the terminal: `tasqx archive old` twice
/// printed the same success line and exited 0 both times.
///
/// Kept apart from the verb's own test because it is a different claim. That one
/// asks "does the verb do the job and say what it did"; this one asks "can a
/// human or a script tell the run that retired a project from the run that found
/// it already retired" — D34's rule, and the one this repo's siblings already
/// keep (`use <archived>` is exit 5, `untag <tag the task lacks>` is exit 4).
///
/// The assertions are on the *pair*, not on either run alone. A fix that made
/// the second run print something else while still exiting 0 would leave every
/// script that branches on the exit code exactly as wrong as before, and the
/// no-op run is the one a script is most likely to take for success.
#[test]
fn archiving_an_already_archived_project_is_told_apart_from_archiving_it() {
    let dir = fresh_config_dir("archivetwice");
    let run = |args: &[&str]| {
        bin("archivetwice", &dir)
            .args(args)
            .output()
            .expect("run tasqx")
    };

    assert!(run(&["init", "work"]).status.success());
    assert!(run(&["init", "old"]).status.success());

    let first = run(&["archive", "old"]);
    assert!(
        first.status.success(),
        "the archive that does the work must succeed: {}",
        String::from_utf8_lossy(&first.stderr)
    );

    let second = run(&["archive", "old"]);
    assert_eq!(
        second.status.code(),
        Some(5),
        "a second archive changes nothing, so it must be a conflict; stdout was {}",
        String::from_utf8_lossy(&second.stdout)
    );
    let msg = String::from_utf8_lossy(&second.stderr);
    assert!(
        msg.contains("already archived") && msg.contains("old"),
        "the refusal must name the project and why it was refused: {msg}"
    );
    // The two runs must not be confusable on stdout either: the success line is
    // what a user reads, and printing it again is what made the defect invisible.
    assert_ne!(
        String::from_utf8_lossy(&second.stdout),
        String::from_utf8_lossy(&first.stdout),
        "the no-op run printed the same thing the real one did"
    );

    // The `--json` surface has to refuse too, because that is the one a script
    // reads: `{"archived": true, "default_cleared": false}` at exit 0 came back
    // from every repeat. Post-#194, a CLI refusal under `--json` rides the same
    // `{"ok":false,"error":{...}}` envelope `tasqx api` speaks — what is pinned
    // here is that it is that envelope, and never the success payload's shape.
    let json_again = run(&["--json", "archive", "old"]);
    assert_eq!(
        json_again.status.code(),
        Some(5),
        "--json must not soften the refusal into ok"
    );
    let v: serde_json::Value = serde_json::from_slice(&json_again.stdout).unwrap_or_else(|e| {
        panic!(
            "`--json archive` (refused) did not emit the error envelope on stdout ({e}): {}",
            String::from_utf8_lossy(&json_again.stdout)
        )
    });
    assert_eq!(v["ok"], false, "{v}");
    assert_eq!(v["error"]["code"], "conflict", "{v}");
    assert!(
        v.get("archived").is_none(),
        "a refused archive must not print the success payload's shape: {v}"
    );

    // The audit surface D22 points at for "where did the default go" must not
    // grow a row per no-op: three archive attempts, one archive event.
    let log = {
        use std::io::Write;
        let mut child = bin("archivetwice", &dir)
            .arg("api")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .expect("spawn tasqx api");
        child
            .stdin
            .take()
            .expect("stdin")
            .write_all(
                br#"{"tasqx":"1","id":"e","method":"event.list","params":{"entity":"project","limit":100}}"#,
            )
            .expect("write envelope");
        let out = child.wait_with_output().expect("wait");
        serde_json::from_slice::<serde_json::Value>(&out.stdout).expect("event.list answers JSON")
    };
    let archives = log["result"]["events"]
        .as_array()
        .expect("events array")
        .iter()
        .filter(|ev| ev["op"] == "archive" && ev["payload"]["name"] == "old")
        .count();
    assert_eq!(
        archives, 1,
        "a project archived once must have one archive event: {log}"
    );
}

/// `tasqx agenda`, driven as a session, because the two things most likely to be
/// wrong about it are only visible from outside the process.
///
/// The first is the default filter, and it was wrong in the first draft of this
/// verb. A `scheduled` date in the future parks a task in **backlog** until that
/// instant arrives (`types::effective_status`), and `list`'s `@working` is
/// pending|active — so an agenda that inherited `list`'s default showed no
/// Tuesday at all for a task scheduled on Tuesday. That is invisible to a unit
/// test of the renderer, which is handed rows the filter already chose: the
/// filter is composed in `run_agenda` and evaluated in the engine, and only a
/// real store holds a task whose status the store itself derived.
///
/// The second is that the horizon and the omission notes are what the user reads
/// instead of the rows they do not get.
#[test]
fn agenda_shows_what_is_scheduled_and_counts_what_it_could_not_place() {
    let dir = fresh_config_dir("agenda");
    let run = |args: &[&str]| bin("agenda", &dir).args(args).output().expect("run tasqx");

    assert!(run(&["init", "agendaproj"]).status.success());
    // Every date is a signed offset from now rather than a literal, so the
    // fixture means the same thing on every day the suite is ever run — and
    // stays inside `--days`' parse-time ceiling, which a year literal would not.
    for args in [
        &[
            "add",
            "Deadline only",
            "due:+40d",
            "--project",
            "agendaproj",
        ][..],
        // The task the `@working` default silently swallowed: scheduled, in the
        // future, therefore `backlog`, and with no deadline of its own.
        &[
            "add",
            "Scheduled only",
            "scheduled:+39d",
            "--project",
            "agendaproj",
        ][..],
        &["add", "No dates at all", "--project", "agendaproj"][..],
        &["add", "Far future", "due:+400d", "--project", "agendaproj"][..],
        // Already late, so the Overdue group is exercised — and it is the row
        // that must survive every narrowing of the window below.
        &["add", "Late already", "due:-5d", "--project", "agendaproj"][..],
    ] {
        let out = run(args);
        assert!(
            out.status.success(),
            "{args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    // Wide enough to hold the two tasks 40 days out, and not the one 400 days
    // out. The default fortnight reaches none of the three, which is the other
    // half of the horizon this test drives.
    let days = "60";
    let out = run(&["agenda", "--days", days]);
    assert!(
        out.status.success(),
        "agenda exited {:?}: {}",
        out.status.code(),
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8_lossy(&out.stdout).to_string();

    assert!(
        text.contains("Scheduled only"),
        "a task scheduled in the future is backlog, and an agenda that cannot show it \
         is not an agenda:\n{text}"
    );
    assert!(text.contains("Deadline only"), "{text}");
    // …in that order: the 4th precedes the 5th, whichever field put them there.
    let sched = text.find("Scheduled only").expect("scheduled row");
    let due = text.find("Deadline only").expect("due row");
    assert!(
        sched < due,
        "the agenda orders by time, not by which field carried it:\n{text}"
    );
    assert!(
        text.contains("sched") && text.contains("due"),
        "the WHEN column must name the field that placed each row:\n{text}"
    );

    // Nothing is dropped in silence: both omissions are counted, and each names
    // the way to see what it is holding.
    assert!(
        text.contains("1 undated") && text.contains("tasqx list"),
        "the undated task must be counted, not dropped:\n{text}"
    );
    assert!(
        !text.contains("No dates at all"),
        "an undated task has no day to sit on:\n{text}"
    );
    assert!(
        text.contains("1 further out") && text.contains("--days"),
        "the horizon must report what it cut, with the window that reaches it:\n{text}"
    );
    assert!(
        !text.contains("Far future"),
        "the horizon must actually cut:\n{text}"
    );

    // The horizon is honoured, and `--days` is the whole of the override.
    let narrow = run(&["agenda"]);
    let narrow = String::from_utf8_lossy(&narrow.stdout).to_string();
    assert!(
        !narrow.contains("Deadline only"),
        "the default fortnight cannot reach 40 days out:\n{narrow}"
    );
    assert!(
        narrow.contains("3 further out"),
        "...and must say so rather than showing a nearly empty agenda:\n{narrow}"
    );
    // The one thing a horizon may never hide. `--days` is a question about the
    // future; being late is not in the future.
    assert!(
        narrow.contains("Overdue") && narrow.contains("Late already"),
        "an overdue task must survive every window:\n{narrow}"
    );

    // `--json` describes the same rows the table drew, which is why it is not
    // the raw `task.list` answer: five tasks match the filter, three are drawn.
    let js = run(&["--json", "agenda", "--days", days]);
    let v: serde_json::Value = serde_json::from_slice(&js.stdout).expect("agenda --json is JSON");
    assert_eq!(v["count"], serde_json::json!(3), "{v}");
    assert_eq!(v["agenda"]["undated"], serde_json::json!(1), "{v}");
    assert_eq!(v["agenda"]["beyond_horizon"], serde_json::json!(1), "{v}");

    // D24's rule 2: a caller who names a status is taken literally rather than
    // ANDed into an empty set. `status:done` finds nothing here, but it must
    // find it by ASKING — an exit 2 would mean the composed filter was invalid.
    let done = run(&["agenda", "status:done"]);
    assert!(
        done.status.success(),
        "a filter naming a status must be taken literally: {}",
        String::from_utf8_lossy(&done.stderr)
    );

    // The filter tail is filter DSL, dashes included: `agenda` is in
    // `argv::FILTER_COMMANDS`, so `-tag` reaches the grammar instead of clap.
    let excluded = run(&["agenda", "-nosuchtag", "--days", days]);
    assert!(
        excluded.status.success(),
        "`-tag` must reach the filter grammar: {}",
        String::from_utf8_lossy(&excluded.stderr)
    );
    assert!(
        String::from_utf8_lossy(&excluded.stdout).contains("Scheduled only"),
        "excluding a tag nothing carries must exclude nothing: {}",
        String::from_utf8_lossy(&excluded.stdout)
    );
}

/// The fixture hands out a CLEAN store, not merely a clean config dir.
///
/// Both names carry the pid and nothing used to delete the `.db`, so a run
/// that left `tasqx-reg-<tag>-<pid>.db` behind poisoned the next run drawing
/// the same pid: `init work` answered `conflict: project already exists` and
/// four tests failed on their fixture rather than on their subject. It is not
/// reproducible on demand — that is exactly why it needs a test that does not
/// depend on reproducing it. Calling the fixture twice in one process is the
/// same condition without the coincidence.
#[test]
fn the_fixture_hands_out_a_clean_store_even_after_a_previous_run_left_one() {
    let init = |dir: &std::path::Path| {
        bin("fixture-reuse", dir)
            .args(["init", "work"])
            .output()
            .expect("run tasqx")
    };

    let dir = fresh_config_dir("fixture-reuse");
    assert!(init(&dir).status.success(), "the first run creates `work`");
    assert!(
        db_path("fixture-reuse").exists(),
        "the premise: the first run leaves a store behind"
    );

    // A second run, same tag, same pid — which is exactly what a recycled pid
    // looks like from inside the fixture.
    let dir = fresh_config_dir("fixture-reuse");
    let second = init(&dir);
    assert!(
        second.status.success(),
        "the fixture handed back the previous run's store: {}",
        String::from_utf8_lossy(&second.stderr)
    );
}

/// `--socket` on a verb that opens the store in-process was accepted and
/// silently ignored (2026-08-31 daemon field test, finding #3): with a daemon
/// owning one store and `TASQX_DB` naming another, `tasqx api --socket <addr>`
/// wrote to `$TASQX_DB` — creating a second store and answering `short_id: 1`
/// from it — while the plain CLI verb beside it, same flag, routed to the
/// daemon. Two live tasks numbered 1, in two files, from two commands that
/// differ only in a flag one of them discards. D73 rules the flag refused on
/// every verb that cannot honour it: `api`, `mcp`, `chart`, `report --html`.
///
/// The refusal must fire before any transport opens, so none of these needs a
/// daemon, stdin, or a readable store — which is also why a hang here is a
/// failure and not an environment problem.
#[test]
fn an_explicit_socket_on_a_verb_that_cannot_honour_it_is_refused_not_ignored() {
    let dir = fresh_config_dir("inert-socket");
    for args in [
        &["--socket", "tasqx-reg-inert", "api"][..],
        &["--socket", "tasqx-reg-inert", "mcp", "serve"][..],
        &["--socket", "tasqx-reg-inert", "mcp", "selftest"][..],
        &["--socket", "tasqx-reg-inert", "chart", "burndown"][..],
        &["--socket", "tasqx-reg-inert", "report", "--html"][..],
    ] {
        let out = bin("inert-socket", &dir)
            .args(args)
            .output()
            .expect("run tasqx");
        assert_eq!(
            out.status.code(),
            Some(2),
            "{args:?} must refuse the flag as bad_request, got stdout={} stderr={}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.contains("--socket is not honoured here"),
            "{args:?} must name the flag and the refusal: {stderr}"
        );
        assert!(
            stderr.contains("D73"),
            "{args:?} must cite the ruling so the reader can find the why: {stderr}"
        );
    }

    // The control: an ordinary verb still takes the flag — it routes through a
    // reachable daemon or falls back in-process (here `--no-daemon` from the
    // fixture short-circuits the fallback). The refusal is per-verb, not global.
    let out = bin("inert-socket", &dir)
        .args(["--socket", "tasqx-reg-inert", "list"])
        .output()
        .expect("run tasqx");
    assert!(
        out.status.success(),
        "`list --socket` must not be refused: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// #149 — `tasqx list "$FILTER"` is the shape of every wrapper script and
/// every agent-generated command, and an unset or empty `$FILTER` hands `list`
/// a single empty-string argument rather than none at all. Bare `tasqx list`
/// (an EMPTY argv slice) takes the `@working` default; `tasqx list ""` (one
/// element, empty) reached `from_argv` instead, joined to the literal empty
/// string, and D27/D35's "empty filter means no filtering" fired — silently
/// widening "my open work" to the whole store, done and cancelled rows
/// included, with the same header and no status column to tell the two
/// answers apart.
#[test]
fn an_empty_filter_argument_takes_the_same_default_as_no_argument_at_all() {
    let dir = fresh_config_dir("empty-filter");
    let run = |args: &[&str]| {
        bin("empty-filter", &dir)
            .args(args)
            .output()
            .expect("run tasqx")
    };
    let ok = |args: &[&str]| -> String {
        let out = run(args);
        assert!(
            out.status.success(),
            "{args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).to_string()
    };

    ok(&["init", "work"]);
    ok(&["add", "open task", "--project", "work"]);
    ok(&["add", "closed task", "--project", "work"]);
    // A fresh store mints predictably (D4): the two adds above are #1 and #2.
    ok(&["done", "2"]);

    let bare = ok(&["list"]);
    let quoted_empty = ok(&["list", ""]);
    assert_eq!(
        quoted_empty, bare,
        "`list \"\"` must render exactly what bare `list` does — the working \
         set, not the whole store: bare={bare:?} quoted_empty={quoted_empty:?}"
    );
    assert!(
        !quoted_empty.contains("closed task"),
        "`list \"\"` must not surface a done task the bare default hides: {quoted_empty}"
    );
}

/// #151 (audit-2026-09): `next` took no filter or project scope, unlike
/// `list`/`agenda`/`pick`/`report`.
///
/// `tasqx next --help` showed `Usage: tasqx next [OPTIONS]` with no `[FILTER]`
/// positional at all, and `tasqx next project:fin-9695` was a clap parse
/// error — `unexpected argument 'project:fin-9695' found` — while every
/// sibling read verb took the same token. A developer sitting in one project
/// asking "what now" had no way to scope the answer to it: across a store
/// with several projects `next` picks the single globally highest-urgency
/// unblocked task, which is almost always about something else, and the only
/// workaround (`tasqx list project:X | head -3`) loses the blocked-skipping
/// that is `next`'s entire value — `list` does not mark or exclude blocked
/// rows the way `@working` does.
///
/// Two things are pinned together because a filter that merely REPLACED
/// `@working` (the way `list`/`pick` treat their own default) would make this
/// worse, not better: `tasqx next project:fin` must still skip a blocked task
/// in that project, not resurrect it now that a project filter is in play.
#[test]
fn next_takes_a_filter_and_still_skips_blocked_work_in_scope() {
    let dir = fresh_config_dir("next-filter-scope");
    let run = |args: &[&str]| {
        bin("next-filter-scope", &dir)
            .args(args)
            .output()
            .expect("run tasqx")
    };
    let ok = |args: &[&str]| -> String {
        let out = run(args);
        assert!(
            out.status.success(),
            "{args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).to_string()
    };

    ok(&["init", "fin"]);
    ok(&["init", "qore"]);
    // #1 is fin's only unblocked candidate once #2 is blocked on it.
    ok(&["add", "fin blocker", "project:fin"]);
    ok(&["add", "fin blocked", "project:fin"]);
    ok(&["dep", "2", "1"]);
    // #3 outranks everything in fin on urgency, so a plain `next` answers from
    // the wrong project — the exact complaint #151 raised.
    ok(&["add", "qore high task", "project:qore"]);
    ok(&["modify", "3", "--priority", "high"]);

    let cross_project = ok(&["next"]);
    assert!(
        cross_project.contains("qore high task"),
        "sanity: an unscoped `next` answers globally, from qore: {cross_project}"
    );

    // The exact repro: a project-scoped filter must reach `next` as clap
    // grammar, not error out of it.
    let scoped = ok(&["next", "project:fin"]);
    assert!(
        scoped.contains("fin blocker"),
        "`next project:fin` must answer from fin's own working set: {scoped}"
    );
    assert!(
        !scoped.contains("qore"),
        "the project filter must actually narrow the candidates, not just parse: {scoped}"
    );
    assert!(
        !scoped.contains("fin blocked"),
        "the filter must be ANDed with @working, not substituted for it — a \
         blocked task in the scoped project must still be skipped: {scoped}"
    );

    // `-tag` stays typable on `next` too, the same pre-pass every other filter
    // command gets (`argv::FILTER_COMMANDS`).
    ok(&["tag", "1", "urgent"]);
    let excluded = ok(&["next", "-urgent"]);
    assert!(
        !excluded.contains("fin blocker"),
        "`-urgent` must exclude the tagged task, not fail to parse: {excluded}"
    );

    // D213: one implementation. `next --json` and `task.next` over the API
    // name the same task, unscoped and scoped.
    use std::io::Write;
    let api_pick = |params: &str| -> i64 {
        let mut child = bin("next-filter-scope", &dir)
            .arg("api")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .expect("spawn tasqx api");
        let envelope =
            format!(r#"{{"tasqx":"1","id":"n","method":"task.next","params":{params}}}"#);
        child
            .stdin
            .take()
            .expect("stdin")
            .write_all(envelope.as_bytes())
            .expect("write envelope");
        let out = child.wait_with_output().expect("wait");
        let v: serde_json::Value = serde_json::from_slice(&out.stdout).expect("one response");
        v["result"]["task"]["short_id"].as_i64().expect("a task")
    };
    let cli_pick = |args: &[&str]| -> i64 {
        let v: serde_json::Value = serde_json::from_str(&ok(args)).expect("--json output");
        v["tasks"][0]["short_id"].as_i64().expect("a task")
    };
    assert_eq!(cli_pick(&["next", "--json"]), api_pick("{}"));
    assert_eq!(
        cli_pick(&["next", "--json", "project:fin"]),
        api_pick(r#"{"filter":"project:fin"}"#)
    );
}

/// #90 gave `next` `--card`/`--ascii` beside the `filter` tail #151 gave it
/// above, both bound to the same `Command::Next` variant — so a regression in
/// `Command::filter_tail_mut`'s `Command::Next { filter, .. }` pattern (the
/// `..` that skips the new fields) would either fail to compile or make one
/// half of the parse invisible to the other. This drives the real binary to
/// pin that `--card` and a project filter parse together, and that the filter
/// still narrows the candidate the same way it does without `--card`.
#[test]
fn next_card_and_a_filter_coexist() {
    let dir = fresh_config_dir("next-card-filter");
    let run = |args: &[&str]| {
        bin("next-card-filter", &dir)
            .args(args)
            .output()
            .expect("run tasqx")
    };
    let ok = |args: &[&str]| -> String {
        let out = run(args);
        assert!(
            out.status.success(),
            "{args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).to_string()
    };

    ok(&["init", "demo"]);
    ok(&["init", "other"]);
    ok(&["add", "demo task", "project:demo"]);
    ok(&["add", "other high task", "project:other"]);
    ok(&["modify", "2", "--priority", "high"]);

    let scoped = ok(&["next", "--card", "project:demo"]);
    assert!(
        scoped.starts_with('┌'),
        "`--card` must still draw the D146 box card once a filter word follows it: {scoped}"
    );
    assert!(
        scoped.contains("demo task"),
        "`project:demo` must narrow `next --card` to that project: {scoped}"
    );
    assert!(
        !scoped.contains("other high task"),
        "the filter must actually exclude the other project's higher-urgency task, not just parse: {scoped}"
    );
}

/// #185: `stop` printed the interval it had just closed under the label
/// `tracked` — the exact word `show`, `--json` and `report` use for the
/// *cumulative* total. On a task that already carried an hour of tracked
/// time, stopping a fresh few-second interval read `Stopped  ·  tracked
/// PT3S`, and nothing on the line ever named the real total. A reader who
/// bills by tracked time has no way to tell the two meanings apart without a
/// second `show` call.
///
/// Seeded through `import` (D42's `active_since`/`tracked_seconds` pair)
/// rather than a real sleep: elapsed wall-clock through `start`/`stop` is
/// under a second in a test, which would make the interval and the total
/// coincide and prove nothing. Importing an already-active task, 1h41 in, with
/// an `active_since` two hours back gives an interval that reads differently
/// from the total beside it (`2h` against `3h41`). It was 2020 until D126: at
/// that length the two read alike, and a total that reads the same as its
/// interval is not printed twice.
#[test]
fn stop_reports_the_same_tracked_total_show_does() {
    let dir = fresh_config_dir("stop-tracked-word");
    let mut fixture = std::env::temp_dir();
    fixture.push(format!(
        "tasqx-stop-tracked-word-{}.json",
        std::process::id()
    ));
    // The interval the line must name is derived from the total the binary
    // stored, not from this test's clock (WSL2 was seen to step 2.4 s).
    let two_hours_ago =
        (tasqx_core::clock::now() - jiff::SignedDuration::from_hours(2)).to_string();
    std::fs::write(
        &fixture,
        serde_json::json!({ "tasks": [{
            "id": "019f0000-0000-7000-8000-0000000000a1",
            "short_id": 1,
            "title": "already an hour in",
            "status": "active",
            "tracked_seconds": 6060,
            "active_since": two_hours_ago,
        }]})
        .to_string(),
    )
    .expect("write import fixture");

    let run = |args: &[&str]| {
        bin("stop-tracked-word", &dir)
            .args(args)
            .output()
            .expect("run tasqx")
    };
    let ok = |args: &[&str]| -> String {
        let out = run(args);
        assert!(
            out.status.success(),
            "{args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).to_string()
    };

    let fixture_str = fixture.to_str().expect("fixture path is UTF-8");
    ok(&["import", fixture_str]);

    let stopped = ok(&["stop", "1"]);

    // The exact total, from `show --json`, in the minutes `stop` prints it
    // in (`3h41`): hours and minutes truncated, never rounded, since a total
    // rounded up to its estimate reads as the estimate used up.
    let shown: serde_json::Value =
        serde_json::from_str(&ok(&["--json", "show", "1"])).expect("show --json");
    let total = shown["tracked"].as_str().expect("show must carry tracked");
    let total_secs = tasqx_core::datetime::duration_secs(total).expect("show's tracked must parse");
    let exact = format!("{}h{:02}", total_secs / 3600, (total_secs % 3600) / 60);

    assert!(
        stopped.contains(&format!("tracked {exact}")),
        "`stop` must call the cumulative total `tracked`, exactly (show says tracked \
         {total} = {exact}): {stopped:?}"
    );
    let interval = total_secs - 6060;
    let interval = if (interval % 3600) / 60 == 0 {
        format!("{}h", interval / 3600)
    } else {
        format!("{}h{:02}", interval / 3600, (interval % 3600) / 60)
    };
    assert!(
        stopped.contains(&format!("stopped after {interval}")),
        "and the interval must not be called `tracked`: {stopped:?}"
    );
}

/// `memory show`'s doc path ran the body through `render::san`, whose control
/// filter treats `\n` as a control byte and drops it right along with an
/// escape sequence — so a stored runbook came back as one unbroken line while
/// `memory show --json` still carried the same body with every newline in
/// place (#195, D71: `memory.get` promises the doc back whole, and `memory add
/// --help` promises the body stored verbatim).
#[test]
fn memory_show_prints_the_body_with_its_newlines_intact() {
    let dir = fresh_config_dir("memory-show-nl");
    let body = "# Runbook\n\nDeploys go through the blue-green pipeline.\n\n- step one\n- step two";

    let add = bin("memory-show-nl", &dir)
        .args(["memory", "add", "Runbook", body])
        .output()
        .expect("run memory add");
    assert!(
        add.status.success(),
        "memory add failed: {}",
        String::from_utf8_lossy(&add.stderr)
    );
    let stdout = String::from_utf8_lossy(&add.stdout);
    let id = stdout
        .strip_prefix("Stored ")
        .and_then(|rest| rest.split_whitespace().next())
        .unwrap_or_else(|| panic!("expected `Stored <id>  ·  <title>`, got: {stdout}"))
        .to_string();

    let show = bin("memory-show-nl", &dir)
        .args(["memory", "show", &id])
        .output()
        .expect("run memory show");
    assert!(
        show.status.success(),
        "memory show failed: {}",
        String::from_utf8_lossy(&show.stderr)
    );
    let shown = String::from_utf8_lossy(&show.stdout);
    assert!(
        shown.contains(body),
        "memory show must print the body verbatim, newlines included; got:\n{shown}"
    );
}

/// #228.15: `import -` reads canonical JSON from stdin, so `tasqx add -` reads
/// like the same convention — but `add` never looked at stdin, and silently
/// filed a task literally titled "-", swallowing whatever had been piped in.
#[test]
fn add_dash_refuses_rather_than_filing_a_task_named_dash() {
    let dir = fresh_config_dir("add-dash");
    let out = bin("add-dash", &dir)
        .arg("add")
        .arg("-")
        .output()
        .expect("run tasqx add -");
    assert!(
        !out.status.success(),
        "`add -` must not succeed: stdout={} stderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("import"),
        "the refusal must point at `import -`, which already owns stdin: {stderr}"
    );

    let list = bin("add-dash", &dir)
        .args(["list", "--json"])
        .output()
        .expect("run tasqx list");
    let v: serde_json::Value =
        serde_json::from_slice(&list.stdout).expect("`list --json` must be one JSON document");
    let tasks = v["tasks"].as_array().expect("tasks array");
    assert!(
        tasks.iter().all(|t| t["title"] != "-"),
        "no task titled \"-\" may exist after a refused `add -`: {tasks:?}"
    );
}

/// #229 item 11: a tab or a newline in a task title used to be deleted by
/// `render::san` rather than replaced, welding the text on either side into
/// one different-looking word — `"a\tb"` printed as `"ab"`, `"line1\nline2"`
/// as `"line1line2"` — in both `list` and `show`. ESC is correctly stripped
/// (D19 holds); TAB and newline must now render as a visible separator space
/// instead of vanishing.
#[test]
fn a_tab_or_newline_in_a_title_becomes_a_space_not_a_vanished_separator() {
    let dir = fresh_config_dir("title-tab-newline");
    let add_tab = bin("title-tab-newline", &dir)
        .args(["add", "a\tb"])
        .output()
        .expect("run tasqx add");
    assert!(add_tab.status.success());
    let add_nl = bin("title-tab-newline", &dir)
        .args(["add", "line1\nline2"])
        .output()
        .expect("run tasqx add");
    assert!(add_nl.status.success());

    let list = bin("title-tab-newline", &dir)
        .args(["list"])
        .output()
        .expect("run tasqx list");
    let stdout = String::from_utf8_lossy(&list.stdout);
    assert!(
        !stdout.contains("ab") || stdout.contains("a b"),
        "a tab must not be dropped, welding the title into \"ab\":\n{stdout}"
    );
    assert!(
        !stdout.contains("line1line2"),
        "a newline must not be dropped, welding the title into \"line1line2\":\n{stdout}"
    );
    assert!(
        stdout.contains("a b") && stdout.contains("line1 line2"),
        "tab and newline must render as a visible separator space:\n{stdout}"
    );
}

/// D156: past `STANDING_SOFT_CAP` standing docs in one scope `memory.add`
/// answers with a `hint`, and the plain text output has to say so too — the
/// first cut printed only `Stored <id> · <title>`, so only `--json` callers
/// ever learned the scope was overfull (PR #46 review).
#[test]
fn memory_add_prints_the_soft_cap_hint_once_a_scope_is_overfull() {
    let dir = fresh_config_dir("memory-standing-hint");
    let cap = tasqx_core::engine::STANDING_SOFT_CAP;
    let mut outputs = Vec::new();
    for i in 0..=cap {
        let out = bin("memory-standing-hint", &dir)
            .args(["memory", "add", "--standing", &format!("rule {i}"), "body"])
            .output()
            .expect("run memory add --standing");
        assert!(
            out.status.success(),
            "add {i} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        outputs.push(String::from_utf8_lossy(&out.stdout).to_string());
    }
    let at_cap = &outputs[cap - 1];
    assert!(
        at_cap.starts_with("Stored ") && !at_cap.contains("soft cap"),
        "the add that reaches the cap is still a plain `Stored` line: {at_cap}"
    );
    let over = &outputs[cap];
    assert!(
        over.starts_with("Stored ") && over.contains("soft cap"),
        "the add past the cap must print the engine's hint under the `Stored` line: {over}"
    );
}

/// D249: the engine's `warnings` on a standing doc with a title over 120
/// bytes reach the plain text of both `memory add` and `memory update`, not
/// only `--json`; a short title prints none.
#[test]
fn memory_add_and_update_print_the_standing_title_warning() {
    let dir = fresh_config_dir("memory-title-warning");
    let long = "x".repeat(tasqx_core::engine::STANDING_TITLE_MAX + 1);
    let run = |args: &[&str]| {
        let out = bin("memory-title-warning", &dir)
            .args(args)
            .output()
            .expect("run memory");
        assert!(out.status.success(), "{args:?}: {out:?}");
        String::from_utf8_lossy(&out.stdout).to_string()
    };
    let short = run(&["memory", "add", "--standing", "short rule", "body"]);
    assert!(!short.contains("bytes"), "{short}");
    let id = short
        .strip_prefix("Stored ")
        .and_then(|rest| rest.split_whitespace().next())
        .expect("Stored <id>")
        .to_string();

    let added = run(&["memory", "add", "--standing", &long, "body"]);
    assert!(added.contains("-byte limit"), "add must print it: {added}");

    let updated = run(&["memory", "update", &id, "--title", &long]);
    assert!(
        updated.contains("-byte limit"),
        "update must print it: {updated}"
    );
    let ok = run(&["memory", "update", &id, "--title", "short again"]);
    assert!(!ok.contains("bytes"), "{ok}");
}

/// #229 item 7: the CLI, the API and MCP each name this operation
/// differently — `memory show` (CLI), `memory.get` (`core.capabilities`),
/// `tasqx_get_memory` (MCP) — while every other verb keeps one name across
/// the three (`show`/`task.get`/`tasqx_get_task`). `memory get`, the name a
/// reader learns from the API or MCP, was not even an alias.
#[test]
fn memory_get_is_an_alias_of_memory_show() {
    let dir = fresh_config_dir("memory-get-alias");
    let add = bin("memory-get-alias", &dir)
        .args(["memory", "add", "T", "B"])
        .output()
        .expect("run memory add");
    let stdout = String::from_utf8_lossy(&add.stdout).to_string();
    let id = stdout
        .strip_prefix("Stored ")
        .and_then(|rest| rest.split_whitespace().next())
        .unwrap_or_else(|| panic!("expected `Stored <id>  ·  <title>`, got: {stdout}"))
        .to_string();

    let show = bin("memory-get-alias", &dir)
        .args(["memory", "show", &id])
        .output()
        .expect("run memory show");
    let get = bin("memory-get-alias", &dir)
        .args(["memory", "get", &id])
        .output()
        .expect("run memory get");
    assert!(
        get.status.success(),
        "`memory get` must be an alias of `memory show`, got: {}",
        String::from_utf8_lossy(&get.stderr)
    );
    assert_eq!(
        show.stdout, get.stdout,
        "`memory get` and `memory show` must produce identical output"
    );
}

/// `memory update` printed `(rev 0)` unconditionally: `Engine::memory_update`
/// answers the bumped revision under the key `_rev` (matching `memory.get`
/// and `memory.search`), but the CLI's format string read `result["rev"]`,
/// a key that is never present, so `.unwrap_or(0)` silently papered over the
/// miss every single call. Two updates in a row must print two different
/// revs — `1` then `2` — not `0` twice.
#[test]
fn memory_update_prints_the_actual_bumped_rev_not_a_hardcoded_zero() {
    let dir = fresh_config_dir("memory-update-rev-text");
    let add = bin("memory-update-rev-text", &dir)
        .args(["memory", "add", "T", "v1"])
        .output()
        .expect("run memory add");
    let stdout = String::from_utf8_lossy(&add.stdout).to_string();
    let id = stdout
        .strip_prefix("Stored ")
        .and_then(|rest| rest.split_whitespace().next())
        .unwrap_or_else(|| panic!("expected `Stored <id>  ·  <title>`, got: {stdout}"))
        .to_string();

    let update1 = bin("memory-update-rev-text", &dir)
        .args(["memory", "update", &id, "--body", "v2"])
        .output()
        .expect("run memory update");
    assert!(
        update1.status.success(),
        "memory update failed: {}",
        String::from_utf8_lossy(&update1.stderr)
    );
    let text1 = String::from_utf8_lossy(&update1.stdout).to_string();
    assert!(
        text1.contains("(rev 1)"),
        "first update must report the doc at rev 1, got: {text1}"
    );

    let update2 = bin("memory-update-rev-text", &dir)
        .args(["memory", "update", &id, "--body", "v3"])
        .output()
        .expect("run memory update");
    let text2 = String::from_utf8_lossy(&update2.stdout).to_string();
    assert!(
        text2.contains("(rev 2)"),
        "second update must report the doc at rev 2, not stuck at 0: {text2}"
    );
}

/// #4202/D251: `memory update --no-project` clears the scope, and clap refuses
/// it beside `--project`.
#[test]
fn memory_update_no_project_clears_the_scope_and_conflicts_with_project() {
    let dir = fresh_config_dir("memory-update-no-project");
    let run = |args: &[&str]| {
        bin("memory-update-no-project", &dir)
            .args(args)
            .output()
            .expect("run tasqx")
    };
    assert!(run(&["init", "ledger"]).status.success());
    let add = run(&["memory", "add", "T", "v1", "--project", "ledger"]);
    let stdout = String::from_utf8_lossy(&add.stdout).to_string();
    let id = stdout
        .strip_prefix("Stored ")
        .and_then(|rest| rest.split_whitespace().next())
        .unwrap_or_else(|| panic!("expected `Stored <id>`, got: {stdout}"))
        .to_string();

    let both = run(&[
        "memory",
        "update",
        &id,
        "--no-project",
        "--project",
        "ledger",
    ]);
    assert!(!both.status.success());
    assert!(
        String::from_utf8_lossy(&both.stderr).contains("cannot be used with"),
        "{}",
        String::from_utf8_lossy(&both.stderr)
    );

    let out = run(&["memory", "update", &id, "--no-project", "--json"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let shown = run(&["memory", "show", &id, "--json"]);
    let doc: serde_json::Value = serde_json::from_slice(&shown.stdout).expect("json");
    assert!(doc["project"].is_null(), "{doc}");
}

/// #657/#640: `memory import --project` scopes every doc the batch lands, so
/// an executor with no MCP tools (the CLI-only path #640 found) can land its
/// own repo docs scoped instead of unscoped and invisible to a
/// project-filtered list. Naming a DIFFERENT project on a re-import MOVES the
/// scope there (D168) — the engine's own `project` semantics are exercised in
/// `tests/memory.rs`; this is the CLI plumbing that reaches them.
#[test]
fn memory_import_project_scopes_the_batch_and_a_reimport_moves_it() {
    let dir = fresh_config_dir("memory-import-project");
    let src = std::env::temp_dir().join(format!(
        "tasqx-reg-memory-import-project-src-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&src);
    std::fs::create_dir_all(&src).expect("create source dir");
    std::fs::write(src.join("runbook.md"), "# Runbook\n\nDeploy on Monday.").expect("write doc");

    let run = |args: &[&str]| {
        bin("memory-import-project", &dir)
            .args(args)
            .output()
            .expect("run tasqx")
    };
    for proj in ["ledger", "other"] {
        let out = run(&["init", proj]);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    let out = run(&[
        "--json",
        "memory",
        "import",
        src.to_str().expect("utf-8 path"),
        "--project",
        "ledger",
    ]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );

    let list = run(&["--json", "memory", "list", "--project", "ledger"]);
    assert!(list.status.success());
    let v: serde_json::Value = serde_json::from_slice(&list.stdout).expect("json");
    assert_eq!(v["count"], 1, "the import landed in the named project: {v}");

    // A re-import naming a different project moves the doc's scope, since
    // import replaces by source (D168) — a caller who names one has an
    // opinion the batch is stating.
    let out = run(&[
        "--json",
        "memory",
        "import",
        src.to_str().expect("utf-8 path"),
        "--project",
        "other",
    ]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let moved_out = run(&["--json", "memory", "list", "--project", "ledger"]);
    let v: serde_json::Value = serde_json::from_slice(&moved_out.stdout).expect("json");
    assert_eq!(v["count"], 0, "the doc moved out of ledger: {v}");
    let moved_in = run(&["--json", "memory", "list", "--project", "other"]);
    let v: serde_json::Value = serde_json::from_slice(&moved_in.stdout).expect("json");
    assert_eq!(v["count"], 1, "and into other: {v}");

    let _ = std::fs::remove_dir_all(&src);
}

/// #784/D179: `docs/`, `./docs/`, the absolute path and `../docs` (run from a
/// subdirectory) all name the same folder, so an import from any of them
/// lands the SAME doc — `source` is stored relative to the git toplevel, not
/// spelled the way the caller typed the path.
#[test]
fn memory_import_source_is_relative_to_the_git_toplevel_from_any_starting_directory() {
    let dir = fresh_config_dir("memory-import-source-git");
    let repo = std::env::temp_dir().join(format!(
        "tasqx-reg-memory-import-source-git-repo-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&repo);
    std::fs::create_dir_all(repo.join("docs")).expect("create docs dir");
    std::fs::create_dir_all(repo.join(".git")).expect("create .git dir");
    std::fs::write(repo.join("docs").join("a.md"), "# A\n\nbody").expect("write doc");
    // A sibling of `docs`, not nested inside it: `../docs` from a directory
    // UNDER `docs` would resolve to `docs/docs`, not back to `docs` itself.
    let sub = repo.join("sub");
    std::fs::create_dir_all(&sub).expect("create sub");
    let abs_docs = repo.join("docs");

    let run = |args: &[&str], cwd: &std::path::Path| {
        bin("memory-import-source-git", &dir)
            .current_dir(cwd)
            .args(args)
            .output()
            .expect("run tasqx")
    };

    let abs_str = abs_docs.to_str().expect("utf-8 path").to_string();
    for (args, cwd) in [
        (vec!["memory", "import", "docs"], repo.as_path()),
        (vec!["memory", "import", "./docs"], repo.as_path()),
        (vec!["memory", "import", abs_str.as_str()], repo.as_path()),
        (vec!["memory", "import", "../docs"], sub.as_path()),
    ] {
        let out = run(&args, cwd);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    let list = run(&["--json", "memory", "list"], &repo);
    assert!(list.status.success());
    let v: serde_json::Value = serde_json::from_slice(&list.stdout).expect("json");
    assert_eq!(
        v["count"], 1,
        "one doc for one file, however the path was spelled: {v}"
    );
    // #972/D203: led by the toplevel's directory name.
    assert_eq!(
        v["docs"][0]["source"],
        format!("{}/docs/a.md", dir_name(&repo))
    );

    let _ = std::fs::remove_dir_all(&repo);
}

/// The last component of `p`, the name #972/D203 puts at the head of every
/// imported doc's `source`.
fn dir_name(p: &std::path::Path) -> String {
    p.file_name()
        .expect("a named directory")
        .to_string_lossy()
        .into_owned()
}

/// #784: outside a git work tree, `source` falls back to the path relative to
/// the current directory — led by that directory's name (#972/D203).
#[test]
fn memory_import_source_outside_a_git_tree_is_relative_to_cwd() {
    let dir = fresh_config_dir("memory-import-source-nogit");
    let base = std::env::temp_dir().join(format!(
        "tasqx-reg-memory-import-source-nogit-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(base.join("notes")).expect("create notes dir");
    std::fs::write(base.join("notes").join("n.md"), "# N\n\nbody").expect("write doc");

    let run = |args: &[&str]| {
        bin("memory-import-source-nogit", &dir)
            .current_dir(&base)
            .args(args)
            .output()
            .expect("run tasqx")
    };

    let out = run(&["memory", "import", "notes"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );

    let list = run(&["--json", "memory", "list"]);
    assert!(list.status.success());
    let v: serde_json::Value = serde_json::from_slice(&list.stdout).expect("json");
    assert_eq!(v["count"], 1, "{v}");
    assert_eq!(
        v["docs"][0]["source"],
        format!("{}/notes/n.md", dir_name(&base))
    );

    let _ = std::fs::remove_dir_all(&base);
}

/// #784: a doc already holding an older spelling of a file this import just
/// landed under the new spelling is named in a `note:` line (and under
/// `--json`, `superseded`) — never removed, since only a person can confirm
/// it really is the same file.
#[test]
fn memory_import_notes_an_older_spelling_of_the_same_file_without_removing_it() {
    let dir = fresh_config_dir("memory-import-source-note");
    let repo = std::env::temp_dir().join(format!(
        "tasqx-reg-memory-import-source-note-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&repo);
    std::fs::create_dir_all(repo.join("docs")).expect("create docs dir");
    std::fs::create_dir_all(repo.join(".git")).expect("create .git dir");
    std::fs::write(repo.join("docs").join("a.md"), "# A\n\nbody").expect("write doc");

    let run = |args: &[&str]| {
        bin("memory-import-source-note", &dir)
            .current_dir(&repo)
            .args(args)
            .output()
            .expect("run tasqx")
    };

    // Plant a doc under the spelling a pre-#784 import would have stored for
    // `./docs`.
    let planted = run(&[
        "--json",
        "memory",
        "add",
        "Old A",
        "old body",
        "--source",
        "./docs/a.md",
    ]);
    assert!(
        planted.status.success(),
        "{}",
        String::from_utf8_lossy(&planted.stderr)
    );
    let planted_v: serde_json::Value = serde_json::from_slice(&planted.stdout).expect("json");
    let old_id = planted_v["id"].as_str().expect("planted id").to_string();

    let out = run(&["--json", "memory", "import", "docs"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).expect("json");
    let superseded = v["superseded"].as_array().expect("superseded array");
    assert_eq!(superseded.len(), 1, "{v}");
    assert_eq!(superseded[0]["id"], old_id);
    assert_eq!(superseded[0]["source"], "./docs/a.md");
    assert_eq!(
        superseded[0]["matches"][0],
        format!("{}/docs/a.md", dir_name(&repo))
    );
    // #972: planted by `memory add`, so no file is recorded for it — a hint,
    // not a claim that it is the same file.
    assert_eq!(superseded[0]["same_file"], false);

    let text_out = run(&["memory", "import", "docs"]);
    assert!(text_out.status.success());
    let stdout = String::from_utf8_lossy(&text_out.stdout);
    assert!(
        stdout.contains("if it is an older key of"),
        "expected a note about the old source, got: {stdout}"
    );

    // Nothing was deleted.
    let show = run(&["--json", "memory", "show", &old_id]);
    assert!(
        show.status.success(),
        "the old doc must still exist: {}",
        String::from_utf8_lossy(&show.stderr)
    );

    let _ = std::fs::remove_dir_all(&repo);
}

/// #797: `import_source` canonicalises (D179), so a directory holding a real
/// file and a symlink pointing at it computes the SAME `source` for both —
/// and `memory.import` refuses a batch with a duplicated source outright
/// (D174). `memory_docs_from_path` dedupes before the batch is built, so the
/// import still succeeds, with one doc under the real file's spelling.
#[test]
#[cfg(unix)]
fn memory_import_collapses_a_symlink_alias_to_one_doc() {
    let dir = fresh_config_dir("memory-import-symlink-alias");
    let repo = std::env::temp_dir().join(format!(
        "tasqx-reg-memory-import-symlink-alias-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&repo);
    std::fs::create_dir_all(repo.join("docs")).expect("create docs dir");
    std::fs::create_dir_all(repo.join(".git")).expect("create .git dir");
    std::fs::write(repo.join("docs").join("a.md"), "# A\n\nbody").expect("write doc");
    std::os::unix::fs::symlink(
        repo.join("docs").join("a.md"),
        repo.join("docs").join("alias.md"),
    )
    .expect("create symlink");

    let run = |args: &[&str]| {
        bin("memory-import-symlink-alias", &dir)
            .current_dir(&repo)
            .args(args)
            .output()
            .expect("run tasqx")
    };

    let out = run(&["--json", "memory", "import", "docs"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).expect("json");
    assert_eq!(
        v["imported"], 1,
        "the alias must not count as a second doc: {v}"
    );

    let list = run(&["--json", "memory", "list"]);
    assert!(list.status.success());
    let list_v: serde_json::Value = serde_json::from_slice(&list.stdout).expect("json");
    assert_eq!(list_v["count"], 1, "{list_v}");
    assert_eq!(
        list_v["docs"][0]["source"],
        format!("{}/docs/a.md", dir_name(&repo))
    );

    let _ = std::fs::remove_dir_all(&repo);
}

/// #798 (Qodo, PR #116): the sorted-first entry used to win a group and name
/// every later entry an alias — backwards when the ALIAS name sorts before
/// the real file's (`a.md` before `z.md`), because the note then named the
/// real file as the one skipped. A non-symlink entry now wins regardless of
/// sort order, and `--json` carries the skip structurally under
/// `aliases_skipped` — always present, empty when nothing collapsed — so a
/// caller that never reads the text still sees it.
#[test]
#[cfg(unix)]
fn memory_import_alias_that_sorts_first_still_loses_to_the_real_file() {
    let dir = fresh_config_dir("memory-import-symlink-alias-sorts-first");
    let repo = std::env::temp_dir().join(format!(
        "tasqx-reg-memory-import-symlink-alias-sorts-first-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&repo);
    std::fs::create_dir_all(repo.join("docs")).expect("create docs dir");
    std::fs::create_dir_all(repo.join(".git")).expect("create .git dir");
    std::fs::write(repo.join("docs").join("z.md"), "# Z\n\nbody").expect("write doc");
    std::os::unix::fs::symlink(
        repo.join("docs").join("z.md"),
        repo.join("docs").join("a.md"),
    )
    .expect("create symlink");

    let run = |args: &[&str]| {
        bin("memory-import-symlink-alias-sorts-first", &dir)
            .current_dir(&repo)
            .args(args)
            .output()
            .expect("run tasqx")
    };

    let out = run(&["--json", "memory", "import", "docs"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).expect("json");
    assert_eq!(
        v["imported"], 1,
        "the alias must not count as a second doc: {v}"
    );
    assert_eq!(
        v["aliases_skipped"],
        serde_json::json!([{
            "source": format!("{}/docs/z.md", dir_name(&repo)),
            "via": ["docs/a.md"]
        }]),
        "the alias, not the real file, must be named as skipped: {v}"
    );

    let list = run(&["--json", "memory", "list"]);
    assert!(list.status.success());
    let list_v: serde_json::Value = serde_json::from_slice(&list.stdout).expect("json");
    assert_eq!(list_v["count"], 1, "{list_v}");
    assert_eq!(
        list_v["docs"][0]["source"],
        format!("{}/docs/z.md", dir_name(&repo)),
        "the real file must win, not the alias that sorted first: {list_v}"
    );

    let _ = std::fs::remove_dir_all(&repo);
}

/// #972/D203: every repo's `README.md` used to share the key `README.md`, so
/// importing a second repo's silently replaced the first's (seen on a real
/// store, 2026-10-01). The key now leads with the repo's directory name: two
/// repos land two docs, and re-importing one replaces exactly that one —
/// named in the text and under `--json`'s `replaced_docs`. Two CLONES under
/// one directory name still share a key, and there the stored origin file
/// refuses the replace with `conflict`.
#[test]
fn memory_import_keeps_two_repos_readmes_apart_and_names_what_it_replaces() {
    let dir = fresh_config_dir("memory-import-two-repos");
    let base = std::env::temp_dir().join(format!(
        "tasqx-reg-memory-import-two-repos-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&base);
    for (name, title) in [
        ("alpha", "Alpha"),
        ("beta", "Beta"),
        ("clone/alpha", "Clone"),
    ] {
        let repo = base.join(name);
        std::fs::create_dir_all(repo.join(".git")).expect("create .git dir");
        std::fs::write(repo.join("README.md"), format!("# {title}\n\nbody")).expect("write");
    }
    let run = |args: &[&str]| {
        bin("memory-import-two-repos", &dir)
            .current_dir(&base)
            .args(args)
            .output()
            .expect("run tasqx")
    };
    let import = |rel: &str| run(&["--json", "memory", "import", rel]);

    for rel in ["alpha/README.md", "beta/README.md"] {
        let out = import(rel);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let v: serde_json::Value = serde_json::from_slice(&out.stdout).expect("json");
        assert_eq!(v["replaced"], 0, "a second repo must not replace: {v}");
        assert_eq!(v["replaced_docs"], serde_json::json!([]), "{v}");
    }
    let list = run(&["--json", "memory", "list"]);
    let listed: serde_json::Value = serde_json::from_slice(&list.stdout).expect("json");
    assert_eq!(listed["count"], 2, "two repos, two docs: {listed}");
    let alpha_id = listed["docs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["source"] == "alpha/README.md")
        .expect("alpha's doc")["id"]
        .clone();

    std::fs::write(base.join("alpha").join("README.md"), "# Alpha v2\n\nbody").expect("edit");
    let out = import("alpha/README.md");
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).expect("json");
    assert_eq!(
        v["replaced_docs"],
        serde_json::json!([{
            "id": alpha_id,
            "source": "alpha/README.md",
            "previous_title": "Alpha"
        }]),
        "{v}"
    );
    std::fs::write(base.join("alpha").join("README.md"), "# Alpha v3\n\nbody").expect("edit");
    let text = run(&["memory", "import", "alpha/README.md"]);
    let stdout = String::from_utf8_lossy(&text.stdout);
    assert!(
        stdout.contains("alpha/README.md") && stdout.contains("Alpha v2"),
        "the text must name the replaced doc and its old title: {stdout}"
    );

    // A second clone also named `alpha`: same key, different file.
    let out = run(&["memory", "import", "clone/alpha/README.md"]);
    assert_eq!(
        out.status.code(),
        Some(5),
        "a replace from another file is a conflict: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains(alpha_id.as_str().unwrap()),
        "the refusal names the doc: {stderr}"
    );
    let after = run(&["--json", "memory", "show", alpha_id.as_str().unwrap()]);
    let doc: serde_json::Value = serde_json::from_slice(&after.stdout).expect("json");
    assert_eq!(doc["title"], "Alpha v3", "the refused import wrote nothing");

    let _ = std::fs::remove_dir_all(&base);
}

/// #86/D221: re-running `memory import` over files nobody edited is a no-op:
/// the summary says `unchanged`, names nothing as replaced, and `--json`
/// carries the count. An edited file still replaces.
#[test]
fn memory_import_rerun_over_unedited_files_reports_unchanged() {
    let dir = fresh_config_dir("memory-import-unchanged");
    let repo = std::env::temp_dir().join(format!(
        "tasqx-reg-memory-import-unchanged-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&repo);
    std::fs::create_dir_all(repo.join("docs")).expect("create docs dir");
    std::fs::create_dir_all(repo.join(".git")).expect("create .git dir");
    for (n, t) in [("a", "A"), ("b", "B")] {
        std::fs::write(
            repo.join("docs").join(format!("{n}.md")),
            format!("# {t}\n\nbody"),
        )
        .expect("write doc");
    }
    let run = |args: &[&str]| {
        bin("memory-import-unchanged", &dir)
            .current_dir(&repo)
            .args(args)
            .output()
            .expect("run tasqx")
    };
    assert!(run(&["memory", "import", "docs"]).status.success());

    let out = run(&["memory", "import", "docs"]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("2 unchanged"), "{stdout}");
    assert!(!stdout.contains("replaced"), "{stdout}");
    let v: serde_json::Value =
        serde_json::from_slice(&run(&["--json", "memory", "import", "docs"]).stdout).expect("json");
    assert_eq!(v["unchanged"], 2, "{v}");
    assert_eq!(v["replaced"], 0, "{v}");

    std::fs::write(repo.join("docs").join("a.md"), "# A\n\nedited").expect("edit");
    let stdout = String::from_utf8_lossy(&run(&["memory", "import", "docs"]).stdout).to_string();
    assert!(stdout.contains("1 replaced, 1 unchanged"), "{stdout}");
    let _ = std::fs::remove_dir_all(&repo);
}

/// #788/D180: `memory import` records which file each doc came from and what
/// it looked like — the ABSOLUTE path (`source` stays the git-relative
/// spelling D179 made it), the file's size in bytes and its mtime — so a
/// later check can tell whether the file has changed since.
#[test]
fn memory_import_records_the_origin_file_of_every_doc_it_lands() {
    let dir = fresh_config_dir("memory-import-origin");
    let repo = std::env::temp_dir().join(format!(
        "tasqx-reg-memory-import-origin-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&repo);
    std::fs::create_dir_all(repo.join("docs")).expect("create docs dir");
    std::fs::create_dir_all(repo.join(".git")).expect("create .git dir");
    let file = repo.join("docs").join("a.md");
    let text = "# A\n\nbody";
    std::fs::write(&file, text).expect("write doc");

    let run = |args: &[&str]| {
        bin("memory-import-origin", &dir)
            .current_dir(&repo)
            .args(args)
            .output()
            .expect("run tasqx")
    };

    // Relative, from inside the repo: `origin_path` must still come back
    // absolute, which is the whole difference from `source`.
    let out = run(&["memory", "import", "docs"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );

    let list = run(&["--json", "memory", "list"]);
    let listed: serde_json::Value = serde_json::from_slice(&list.stdout).expect("json");
    let id = listed["docs"][0]["id"].as_str().expect("an id").to_string();
    let show = run(&["--json", "memory", "show", &id]);
    assert!(
        show.status.success(),
        "{}",
        String::from_utf8_lossy(&show.stderr)
    );
    let doc: serde_json::Value = serde_json::from_slice(&show.stdout).expect("json");

    assert_eq!(
        doc["source"],
        format!("{}/docs/a.md", dir_name(&repo)),
        "{doc}"
    );
    let origin_path = doc["origin_path"].as_str().expect("an origin_path");
    assert!(
        std::path::Path::new(origin_path).is_absolute(),
        "origin_path must be absolute, got {origin_path:?}"
    );
    assert!(
        origin_path.ends_with("a.md"),
        "origin_path must name the file, got {origin_path:?}"
    );
    assert_eq!(
        doc["origin_size"],
        serde_json::json!(text.len()),
        "origin_size is the file's length on disk: {doc}"
    );
    let mtime = doc["origin_mtime"].as_i64().expect("an origin_mtime");
    assert!(mtime > 0, "an mtime in unix seconds, got {mtime}");

    let _ = std::fs::remove_dir_all(&repo);
}

/// #789: `memory import --refresh` is the other half of what recording an
/// origin file was for (D180). It takes no path — the store says which files
/// it read — re-reads the ones that changed, NAMES the ones that are gone
/// without removing their docs, and exits 0 either way, because a refresh in
/// a script must not fail over a file somebody moved.
#[test]
fn memory_import_refresh_re_reads_an_edited_file_and_names_a_deleted_one() {
    let dir = fresh_config_dir("memory-import-refresh");
    let repo = std::env::temp_dir().join(format!(
        "tasqx-reg-memory-import-refresh-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&repo);
    std::fs::create_dir_all(repo.join("docs")).expect("create docs dir");
    std::fs::create_dir_all(repo.join(".git")).expect("create .git dir");
    let edited = repo.join("docs").join("edited.md");
    let doomed = repo.join("docs").join("doomed.md");
    let steady = repo.join("docs").join("steady.md");
    std::fs::write(&edited, "# Edited\n\nbefore").expect("write doc");
    std::fs::write(&doomed, "# Doomed\n\nstill here").expect("write doc");
    std::fs::write(&steady, "# Steady\n\nunchanged").expect("write doc");

    let run = |args: &[&str]| {
        bin("memory-import-refresh", &dir)
            .current_dir(&repo)
            .args(args)
            .output()
            .expect("run tasqx")
    };

    let out = run(&["memory", "import", "docs"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );

    std::fs::write(&edited, "# Edited\n\nafter, and longer than before").expect("edit one");
    std::fs::remove_file(&doomed).expect("delete one");

    let out = run(&["memory", "import", "--refresh"]);
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    assert_eq!(
        out.status.code(),
        Some(0),
        "a missing file is a report, not a failure: {text}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        text.contains(&format!("refreshed {}/docs/edited.md", dir_name(&repo))),
        "the edited file must be named as refreshed: {text}"
    );
    assert!(
        text.contains("docs/doomed.md") && text.contains("is gone"),
        "the deleted file must be named: {text}"
    );
    assert!(
        text.contains("3 checked, 1 refreshed, 1 unchanged, 1 missing"),
        "the summary must account for all three docs: {text}"
    );

    // The doc whose file vanished is still there, with the text it had.
    let list = run(&["--json", "memory", "list"]);
    let listed: serde_json::Value = serde_json::from_slice(&list.stdout).expect("json");
    assert_eq!(
        listed["total"], 3,
        "nothing may have been deleted: {listed}"
    );

    let _ = std::fs::remove_dir_all(&repo);
}

/// #2332/D235: `memory verify` reports each doc against the code it cites in
/// the git toplevel of the working directory: a renamed file is
/// `missing_path`, a removed function in a file that is still there is
/// `missing_symbol`, a doc whose citations hold is `ok`, and a doc with
/// nothing to check is `unverifiable`, never ok. A report: exit 0 when stale.
#[test]
fn memory_verify_flags_renamed_files_and_removed_functions() {
    let dir = fresh_config_dir("memory-verify");
    let base = std::env::temp_dir().join(format!("tasqx-reg-memory-verify-{}", std::process::id()));
    // The checkout's name is the project its docs are scoped to (D218, D235).
    let repo = base.join("verifyrepo");
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(repo.join("src")).expect("create src");
    std::fs::create_dir_all(repo.join(".git")).expect("create .git dir");
    std::fs::write(repo.join("src/new_name.rs"), "fn moved() {}").expect("write");
    std::fs::write(repo.join("src/live.rs"), "pub fn kept() {}").expect("write");
    let run = |args: &[&str]| {
        bin("memory-verify", &dir)
            .current_dir(repo.join("src"))
            .args(args)
            .output()
            .expect("run tasqx")
    };
    assert!(run(&["init", "verifyrepo"]).status.success());
    let add = |title: &str, body: &str| {
        let out = run(&[
            "--json",
            "memory",
            "add",
            title,
            body,
            "--project",
            "verifyrepo",
        ]);
        let v: serde_json::Value = serde_json::from_slice(&out.stdout).expect("json");
        v["id"].as_str().expect("an id").to_string()
    };
    let renamed = add("renamed", "lives in `src/old_name.rs`");
    let fine = add("fine", "lives in `src/live.rs::kept`");
    let removed = add("removed", "calls `src/live.rs::dropped_fn`");
    let plain = add("plain", "no code cited here");
    // A global doc names no repo, so it is never checked against this one.
    let out = run(&["--json", "memory", "add", "global", "in `src/old_name.rs`"]);
    let global: serde_json::Value = serde_json::from_slice(&out.stdout).expect("json");
    let global = global["id"].as_str().expect("an id").to_string();

    let out = run(&["--json", "memory", "verify"]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).expect("json");
    let status = |id: &str| {
        v["docs"]
            .as_array()
            .expect("docs")
            .iter()
            .find(|d| d["id"] == id)
            .map(|d| (d["status"].clone(), d["stale_refs"].clone()))
            .unwrap_or_else(|| panic!("{id} not reported: {v}"))
    };
    use serde_json::json;
    assert_eq!(
        status(&renamed),
        (json!("missing_path"), json!(["src/old_name.rs"]))
    );
    assert_eq!(status(&fine), (json!("ok"), json!([])));
    assert_eq!(
        status(&removed),
        (json!("missing_symbol"), json!(["src/live.rs::dropped_fn"]))
    );
    assert_eq!(status(&plain), (json!("unverifiable"), json!([])));
    assert_eq!(status(&global), (json!("unverifiable"), json!([])));

    // One doc by id, as text: the status and the failing ref are named.
    let out = run(&["memory", "verify", &renamed]);
    assert_eq!(out.status.code(), Some(0));
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        text.contains("missing_path") && text.contains("src/old_name.rs"),
        "{text}"
    );

    // `memory show` and `memory search` say so in text too, checked in the
    // directory they run from; a doc whose citations hold says nothing.
    for args in [
        vec!["memory", "show", renamed.as_str()],
        vec!["memory", "search", "renamed", "--mode", "lexical"],
    ] {
        let out = run(&args);
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(text.contains("stale: src/old_name.rs"), "{args:?}: {text}");
    }
    let out = run(&["memory", "show", &fine]);
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(!text.contains("stale:"), "{text}");
    let _ = std::fs::remove_dir_all(&base);
}

/// #790/D180: `memory search` marks a doc hit `stale` once its origin file has
/// moved on since it was imported — no `memory import --refresh` run, the
/// case a reader has no other way to notice. Nothing prints before the edit.
#[test]
fn memory_search_prints_the_stale_word_after_an_edit_and_not_before() {
    let dir = fresh_config_dir("memory-search-stale");
    // Not `...-stale-...`: since #972/D203 the repo's directory name leads
    // the doc's source, which the hit prints, so a "stale" in it would match.
    let repo = std::env::temp_dir().join(format!(
        "tasqx-reg-memory-search-edited-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&repo);
    std::fs::create_dir_all(repo.join("docs")).expect("create docs dir");
    std::fs::create_dir_all(repo.join(".git")).expect("create .git dir");
    let file = repo.join("docs").join("a.md");
    std::fs::write(
        &file,
        "# Deploy runbook\n\nRun the smoke tests before the deploy.",
    )
    .expect("write doc");

    // Wide enough for the source column, where `stale` rides: the
    // directory-led source (#972/D203) of a temp repo no longer fits 80.
    let run = |args: &[&str]| {
        bin("memory-search-stale", &dir)
            .current_dir(&repo)
            .env("COLUMNS", "160")
            .args(args)
            .output()
            .expect("run tasqx")
    };

    let out = run(&["memory", "import", "docs"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );

    let out = run(&["memory", "search", "deploy"]);
    let text = String::from_utf8(out.stdout).expect("UTF-8");
    assert!(
        out.status.success() && !text.contains("stale"),
        "an untouched file must not print stale: {text}"
    );

    std::fs::write(
        &file,
        "# Deploy runbook\n\nRun the smoke tests before the deploy, twice now.",
    )
    .expect("edit the file on disk, without running memory import --refresh");

    let out = run(&["memory", "search", "deploy"]);
    let text = String::from_utf8(out.stdout).expect("UTF-8");
    assert!(
        text.contains("stale"),
        "the file moved on and the search hit must say so: {text}"
    );

    let _ = std::fs::remove_dir_all(&repo);
}

/// #229 item 8: a store the engine cannot open (`TASQX_DB` pointing at an
/// unwritable path) printed `error: cannot open store ...` at exit 1 — a bare
/// `error:` prefix with no bracketed code, which DESIGN.md reserves for
/// clap's own usage errors, and an exit code (1) that appears nowhere in the
/// documented `0/2/4/5/...` contract. Every other engine failure carries
/// `error [<code>]: ...` and an exit code the table maps it to.
#[test]
fn a_store_that_cannot_be_opened_is_reported_with_a_bracketed_code() {
    let dir = fresh_config_dir("bad-store");
    // A directory, not `/proc/nope/x.db`: that path is Unix-specific and, on
    // Windows, is just an ordinary creatable relative path — the store opened
    // fine there and the test never exercised the failure it names. Pointing
    // `TASQX_DB` at a real directory fails identically on both: neither POSIX
    // nor Win32 will open a directory as a regular file.
    let out = common::bin(&dir, &dir)
        .arg("list")
        .output()
        .expect("run tasqx");
    assert!(!out.status.success(), "an unopenable store must not exit 0");
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.starts_with("error ["),
        "must use the bracketed-code shape every other engine failure uses, \
         not a bare `error:` (reserved for clap's own usage errors): {err:?}"
    );
    assert!(
        err.contains("cannot open store"),
        "must still say what went wrong: {err:?}"
    );
}

/// `tasqx about` names the store it WOULD open, and authors nothing.
///
/// Asserted against the FILESYSTEM, and with `$TASQX_DB` pointed at a path
/// whose PARENT DOES NOT EXIST. That shape is the whole test: the only thing
/// `db_path` adds over `db_path_read_only` is `create_dir_all(parent)`, so a
/// fixture whose parent already exists cannot tell the two apart, and a guard
/// written against that shape passes while the binary authors a directory.
/// `tests/completion.rs` documents the same trap, measured: the mutation was
/// applied, confirmed on disk, and the test stayed green.
///
/// `HOME` and `TASQX_CONFIG_DIR` are redirected into the fixture as well, so a
/// resolution that ignored `$TASQX_DB` entirely would land inside the watched
/// directory rather than in the real one on this machine.
#[test]
fn about_names_the_store_without_creating_it() {
    let dir = fresh_config_dir("about-creates-nothing");
    let db = dir.join("never-run").join("tasks.db");
    let out = common::raw_bin(&dir, &db)
        .env("HOME", &dir)
        .arg("about")
        .output()
        .expect("run tasqx about");
    assert!(out.status.success(), "`about` must not fail: {out:?}");
    let screen = String::from_utf8_lossy(&out.stdout);
    assert!(
        screen.contains(&db.to_string_lossy().into_owned()),
        "the screen must name the store it would open:\n{screen}"
    );
    let left: Vec<String> = std::fs::read_dir(&dir)
        .expect("the fixture directory")
        .filter_map(Result::ok)
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    assert!(
        left.is_empty(),
        "`about` authored {left:?} under a store that was never run"
    );
}

/// D196 compiles a third-party model into the binary, and an installer that
/// copies only the binary leaves the archive's NOTICE behind: the notices
/// have to be printable from the binary itself, byte for byte the file.
#[test]
fn about_notices_prints_the_compiled_in_notice() {
    let dir = fresh_config_dir("about-notices");
    let out = common::raw_bin(&dir, &dir.join("tasks.db"))
        .env("HOME", &dir)
        .args(["about", "--notices"])
        .output()
        .expect("run tasqx about --notices");
    assert!(out.status.success(), "{out:?}");
    let text = String::from_utf8(out.stdout).expect("utf-8");
    let notice = include_str!("../../../NOTICE");
    assert_eq!(text.trim_end(), notice.trim_end());
    assert!(text.contains("potion-base-8M") && text.contains("Apache License"));
}

/// `tasqx api`'s store-open failure fires before the request is even parsed,
/// which used to mean it fired before `id` was even READ — the one response
/// shape a multiplexed caller (the daemon protocol, or any batching wrapper)
/// most needs to correlate is precisely the one that could never carry it.
#[test]
fn the_api_carries_the_request_id_through_a_store_open_failure() {
    use std::io::Write;
    let dir = fresh_config_dir("store-open-id");
    // A path whose PARENT is a plain file, not a directory: `db_path()`
    // creates `$TASQX_DB`'s parent directory on the way (so a bare missing
    // directory would just get created and the store would open fine), but
    // it cannot conjure a directory out of an existing regular file, and
    // `Connection::open` fails identically once it can't either. This is the
    // one shape that reliably reproduces a store-open failure through the
    // real `$TASQX_DB` resolution path rather than the read-only completion
    // one.
    let mut blocker = std::env::temp_dir();
    blocker.push(format!(
        "tasqx-reg-store-open-id-blocker-{}",
        std::process::id()
    ));
    std::fs::write(&blocker, b"not a directory").expect("write blocker file");
    let mut bad_db = blocker.clone();
    bad_db.push("sub");
    bad_db.push("s.db");
    let mut child = bin("store-open-id", &dir)
        .env("TASQX_DB", &bad_db)
        .arg("api")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("spawn tasqx api");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(br#"{"tasqx":"1","id":"abc","method":"task.list","params":{}}"#)
        .expect("write envelope");
    let out = child.wait_with_output().expect("wait");
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).expect("one JSON response");

    assert_eq!(
        v["ok"], false,
        "a missing store directory must not succeed: {v}"
    );
    assert_eq!(
        v["id"], "abc",
        "the response must echo the request id even when the store never opened: {v}"
    );
}

/// #139/D108: `add test task deadline:friday` used to fold `deadline:friday`
/// into the title silently, exit 0, with nothing telling the caller `deadline`
/// is not a recognized sugar key — reproduced against the real binary before
/// this landed. `add` still exits 0 and still stores the word verbatim (a
/// blanket refusal would break `recur::advance_once`/`note:`/`C:\path`/ratios
/// typed as prose); the only change is a stderr warning naming what looked
/// like sugar.
///
/// Unquoted, separate argv words — `test`, `task`, `deadline:friday` — on
/// purpose: `declined_key_shape` only scrutinises a single suspicious WORD
/// with no internal whitespace of its own (#156's rule, shared by D108), so a
/// user's `tasqx add "test task deadline:friday"` (one shell-quoted title)
/// stays exactly as unscrutinised as it already was — a multi-word sentence
/// containing a colon is unambiguously prose either way.
#[test]
fn add_warns_on_stderr_for_an_unrecognized_sugar_looking_key_but_still_succeeds() {
    let dir = fresh_config_dir("add-declined-key-warns");
    let out = bin("add-declined-key-warns", &dir)
        .args(["add", "test", "task", "deadline:friday"])
        .output()
        .expect("run add");
    assert!(
        out.status.success(),
        "add must still exit 0: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("deadline:friday"),
        "the word must still be stored in the title, exactly as before D108"
    );
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("deadline") && err.contains("looks like sugar"),
        "stderr must warn about the declined key: {err}"
    );

    // Real prose a blanket refusal would have broken stays silent on stderr,
    // in the same unquoted, separate-argv-word shape.
    let quiet = bin("add-declined-key-warns", &dir)
        .args(["add", "fix", "recur::advance_once"])
        .output()
        .expect("run add");
    assert!(quiet.status.success());
    assert!(
        String::from_utf8_lossy(&quiet.stderr).is_empty(),
        "a Rust path must not trigger the sugar warning: {}",
        String::from_utf8_lossy(&quiet.stderr)
    );
}

/// #153/D109: `tasqx list project:FIN-9695` (wrong case) or
/// `project:nope-does-not-exist` used to print `No tasks.` at exit 0 — both
/// reproduced against the real binary before this landed, the same silence
/// `status:pendign` answered before D34. `project:` in a filter is now
/// validated against the live projects table, case-sensitive exact match
/// only, exit 4 naming the typo — mirroring D23's write-side guarantee.
#[test]
fn list_refuses_an_unknown_or_wrong_case_project_filter() {
    let dir = fresh_config_dir("list-project-filter-typo");
    let run = |args: &[&str]| {
        bin("list-project-filter-typo", &dir)
            .args(args)
            .output()
            .expect("run tasqx")
    };
    assert!(run(&["init", "FIN-9695"]).status.success());
    assert!(run(&["add", "a task", "project:FIN-9695"]).status.success());

    // Wrong case.
    let wrong_case = run(&["list", "project:fin-9695"]);
    assert_eq!(
        wrong_case.status.code(),
        Some(4),
        "wrong case must be not_found"
    );
    assert!(
        String::from_utf8_lossy(&wrong_case.stderr).contains("fin-9695"),
        "{}",
        String::from_utf8_lossy(&wrong_case.stderr)
    );

    // Genuinely unknown.
    let unknown = run(&["list", "project:nope-does-not-exist"]);
    assert_eq!(
        unknown.status.code(),
        Some(4),
        "unknown name must be not_found"
    );

    // The exact, correctly-cased name still works, unaffected.
    let good = run(&["list", "project:FIN-9695"]);
    assert!(good.status.success());
    assert!(String::from_utf8_lossy(&good.stdout).contains("a task"));

    // `status:` still errors on a genuine typo too — the two vocabularies now
    // agree, which is the whole point.
    let bad_status = run(&["list", "status:nonsense"]);
    assert_eq!(
        bad_status.status.code(),
        Some(2),
        "status: is bad_request, not not_found"
    );
}

/// D110: `task.list` with no `limit` at all no longer answers the entire
/// store, through `tasqx api` — a transport that (unlike MCP's own stdio
/// server) applied no default of its own, and is exactly the surface D110
/// closes: measured at 10,000 tasks, 4.55 MB and ~1.1M tokens for one
/// response, with nothing saying anything had been left out.
///
/// The store is seeded directly through `tasqx_core::Engine` rather than
/// through ~120 `tasqx add` subprocesses — fast, and it is `task.list` over
/// the real `api` one-shot process being asserted on, not `task.add`.
#[test]
fn api_task_list_with_no_limit_gets_the_engine_default_page() {
    use std::io::Write;

    let dir = fresh_config_dir("api-task-list-default-page");
    let db = db_path("api-task-list-default-page");
    let want = tasqx_core::engine::task::DEFAULT_TASK_LIST_LIMIT + 15;
    {
        let e = tasqx_core::Engine::open(db.to_str().expect("utf8 path")).expect("open store");
        for i in 0..want {
            e.task_add(&serde_json::json!({ "title": format!("task {i}") }))
                .expect("seed task");
        }
    }

    let mut child = bin("api-task-list-default-page", &dir)
        .arg("api")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("spawn tasqx api");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(br#"{"tasqx":"1","id":"1","method":"task.list","params":{}}"#)
        .expect("write envelope");
    let out = child.wait_with_output().expect("wait");
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).expect("one JSON response");
    assert_eq!(v["ok"], true, "{v}");
    assert_eq!(
        v["result"]["count"],
        tasqx_core::engine::task::DEFAULT_TASK_LIST_LIMIT,
        "an absent `limit` over `tasqx api` must page at the engine default: {v}"
    );
    assert_eq!(v["result"]["total"], want, "{v}");
    assert_eq!(
        v["result"]["next_offset"],
        tasqx_core::engine::task::DEFAULT_TASK_LIST_LIMIT,
        "{v}"
    );
}

/// D132: a clock time typed with no offset is UTC, whatever `$TZ` says.
///
/// Reproduced on a Europe/London box in summer time: `add "C"
/// due:2026-09-13T09:00` stored `2026-09-13T08:00:00Z`, and `list` then showed
/// `today 08:00` — an hour off what was typed, in a view that prints UTC. The
/// child runs under a POSIX `TZ` nine hours east so the drift is unmistakable
/// and no tz database is needed. Every CLI spelling is driven: the inline sugar,
/// each date flag, and `modify`'s flag, because each reaches the parser from its
/// own call site.
#[test]
fn a_typed_clock_time_is_stored_as_that_utc_clock_whatever_tz_says() {
    let dir = fresh_config_dir("utc-clock");
    let run = |args: &[&str]| {
        let out = bin("utc-clock", &dir)
            .env("TZ", "JST-9")
            .args(args)
            .output()
            .expect("run tasqx");
        assert!(
            out.status.success(),
            "{args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        out
    };
    let field = |id: &str, name: &str| -> String {
        let out = run(&["--json", "show", id]);
        let v: serde_json::Value = serde_json::from_slice(&out.stdout).expect("json");
        v[name].as_str().unwrap_or_default().to_string()
    };
    run(&["init", "work"]);

    run(&[
        "add",
        "C",
        "due:2026-09-13T09:00",
        "remind:2026-09-13T08:00",
    ]);
    assert_eq!(field("1", "due"), "2026-09-13T09:00:00Z");
    assert_eq!(field("1", "remind"), "2026-09-13T08:00:00Z");

    run(&[
        "add",
        "D",
        "--due",
        "2026-09-20 17:30",
        "--scheduled",
        "2026-09-19T08:00",
        "--wait",
        "2026-09-18T07:45",
    ]);
    assert_eq!(field("2", "due"), "2026-09-20T17:30:00Z");
    assert_eq!(field("2", "scheduled"), "2026-09-19T08:00:00Z");
    assert_eq!(field("2", "wait"), "2026-09-18T07:45:00Z");

    run(&["modify", "2", "--due", "2026-09-21T06:00"]);
    assert_eq!(field("2", "due"), "2026-09-21T06:00:00Z");

    // An offset written out keeps its meaning.
    run(&["modify", "2", "--due", "2026-09-21T06:00:00+02:00"]);
    assert_eq!(field("2", "due"), "2026-09-21T04:00:00Z");
}

// ---- the capture clock (D149) ----------------------------------------------

/// A pin the CLI cannot read is fatal at the door, and it says which value it
/// choked on.
///
/// The alternative — ignore it and use the wall clock — is the failure the pin
/// exists to remove: the capture runs, the screens look right, and the fixtures
/// drift by a day against a `TASQX_NOW` with a typo in it. The engine's own
/// `clock::now` falls back instead of exiting (a library cannot exit a process
/// it does not own), so this exit is what makes that branch unreachable from a
/// real run, and it must be asserted through the binary rather than on the
/// function.
#[test]
fn a_clock_pin_the_cli_cannot_read_exits_two_and_quotes_it() {
    let dir = fresh_config_dir("bad-pin");
    let out = bin("bad-pin", &dir)
        .env("TASQX_NOW", "tomorrow")
        .args(["list"])
        .output()
        .expect("run tasqx");
    assert_eq!(
        out.status.code(),
        Some(2),
        "a bad TASQX_NOW must exit 2, not render: {}",
        String::from_utf8_lossy(&out.stdout)
    );
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("TASQX_NOW") && err.contains("tomorrow"),
        "the refusal must name the variable and the value: {err:?}"
    );

    // Blank is not a typo: `TASQX_NOW=` is how a script clears it.
    let cleared = bin("bad-pin", &dir)
        .env("TASQX_NOW", "  ")
        .args(["list"])
        .output()
        .expect("run tasqx");
    assert!(
        cleared.status.success(),
        "a blank pin is an unset pin: {}",
        String::from_utf8_lossy(&cleared.stderr)
    );
}

/// The pin reaches the STORE, and that is the whole point of it.
///
/// A read-only pin was the first cut of D149 and it is half a pin: the capture
/// manifest renders write echoes (`add`, `start`, `done`) against a demo store
/// standing on a day in the past, so a `created` stamped from the wall clock
/// lands after the pinned "today" and `show` spells the new task "created in 15
/// days", with `active_since` in the future and `tracked` negative. Here: a
/// task added under a pin is stamped with the pinned instant, its due date is
/// relative to the pinned day, and its urgency — computed inside the engine —
/// is scored at the same instant rather than at the real one.
#[test]
fn a_write_under_a_pin_is_stamped_with_the_pin() {
    let dir = fresh_config_dir("pin-writes");
    let pin = "2026-09-16T09:00:00Z";
    let run = |args: &[&str]| -> std::process::Output {
        let out = bin("pin-writes", &dir)
            .env("TASQX_NOW", pin)
            .args(args)
            .output()
            .expect("run tasqx");
        assert!(
            out.status.success(),
            "{args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        out
    };
    run(&["add", "Ship it", "due:tomorrow"]);
    let out = run(&["--json", "show", "1"]);
    let task: serde_json::Value = serde_json::from_slice(&out.stdout).expect("json");

    assert_eq!(
        task["created"].as_str(),
        Some(pin),
        "`created` must be the pinned instant, not the wall clock: {task}"
    );
    assert_eq!(
        task["due"].as_str(),
        Some("2026-09-17T00:00:00Z"),
        "`due:tomorrow` is midnight of the day after the PINNED today: {task}"
    );

    // Urgency is the engine's arithmetic, not a label, and it is the value a
    // read-only pin would have left moving with the real day.
    let urgency = task["urgency"].as_f64().expect("an urgency score");
    let day_later = bin("pin-writes", &dir)
        .env("TASQX_NOW", "2026-09-17T09:00:00Z")
        .args(["--json", "show", "1"])
        .output()
        .expect("run tasqx");
    let later: serde_json::Value = serde_json::from_slice(&day_later.stdout).expect("json");
    assert_ne!(
        later["urgency"].as_f64(),
        Some(urgency),
        "a day of pinned time must move the score the way a real day would: {later}"
    );
    assert_eq!(
        later["created"].as_str(),
        Some(pin),
        "reading at another pin must not restamp the row: {later}"
    );
}

/// Two capture runs at one pin produce the same bytes, writes included; two
/// pins a day apart do not.
///
/// This is the property the drift job in #644 rests on, asserted end to end:
/// the same commands against two FRESH stores, each built by the same writes
/// under the same pin, must render identically — which can only hold if the
/// stamps, the scores and the spellings all come from the pin.
#[test]
fn one_pin_renders_the_same_bytes_twice_and_another_pin_does_not() {
    let pin = "2026-09-16T09:00:00Z";
    // The store is BUILT at one instant and RENDERED at another, because a
    // store built fresh at every pin renders the same relative text at any of
    // them ("created today", "due tomorrow") — which is a real property and
    // not the one under test. What a drift job compares is a fixed store seen
    // from a moving day.
    let capture = |tag: &str, built_at: &str, read_at: &str| -> String {
        let dir = fresh_config_dir(tag);
        let run = |at: &str, args: &[&str]| -> String {
            let out = bin(tag, &dir)
                .env("TASQX_NOW", at)
                .env("COLUMNS", "100")
                .args(args)
                .output()
                .expect("run tasqx");
            assert!(
                out.status.success(),
                "{args:?} failed: {}",
                String::from_utf8_lossy(&out.stderr)
            );
            String::from_utf8_lossy(&out.stdout).into_owned()
        };
        let mut screen = run(built_at, &["add", "Ship it", "due:tomorrow"]);
        screen.push_str(&run(built_at, &["done", "1"]));
        screen.push_str(&run(read_at, &["list", "status:done"]));
        screen.push_str(&run(read_at, &["why", "1"]));
        screen.push_str(&run(read_at, &["show", "1"]));
        screen
    };

    let first = capture("pin-bytes-a", pin, pin);
    let second = capture("pin-bytes-b", pin, pin);
    assert_eq!(
        first, second,
        "two runs at one pin must be byte-identical, or a drift job fires on the calendar"
    );

    let day_later = capture("pin-bytes-c", pin, "2026-09-17T09:00:00Z");
    assert_ne!(
        first, day_later,
        "the same store read a pinned day later must read differently, or the \
         relative dates are not following the clock at all"
    );
}

/// A malformed pin is refused BEFORE anything writes, and on every path.
///
/// Review finding (PR #26): `clock::now` was the only fatal reader, and it runs
/// while a verb renders — after the engine has already stamped and committed
/// the row. `tasqx add` with a broken `TASQX_NOW` therefore created a task from
/// the wall clock and exited 2 afterwards, which reads as "nothing happened"
/// and is not. Commands that never ask the time at all — `about`, `docs`,
/// `daemon` — did not notice the broken environment at any point. The check now
/// sits at the top of `run()`, so the exit code is the same for all of them and
/// the store is untouched.
#[test]
fn a_malformed_pin_cannot_write_and_is_refused_on_clockless_paths_too() {
    let dir = fresh_config_dir("pin-before-write");
    let bad = |args: &[&str]| -> std::process::Output {
        bin("pin-before-write", &dir)
            .env("TASQX_NOW", "not-an-instant")
            .args(args)
            .output()
            .expect("run tasqx")
    };

    let added = bad(&["add", "This must not exist"]);
    assert_eq!(
        added.status.code(),
        Some(2),
        "add under a broken pin must refuse: {}",
        String::from_utf8_lossy(&added.stdout)
    );

    // The store is the assertion, not the exit code: a refusal that lands after
    // the INSERT is not a refusal.
    let listed = bin("pin-before-write", &dir)
        .args(["--json", "list"])
        .output()
        .expect("run tasqx");
    assert!(listed.status.success());
    let result: serde_json::Value = serde_json::from_slice(&listed.stdout).expect("json");
    assert_eq!(
        result["tasks"].as_array().map(Vec::len),
        Some(0),
        "a refused command wrote a task anyway: {result}"
    );

    // Bytes that are not UTF-8 at all. `std::env::var(..).ok()` folded this
    // into "no pin" and the command ran on the wall clock, silently — the one
    // outcome the door exists to prevent (CodeRabbit, PR #26).
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let raw = std::ffi::OsStr::from_bytes(b"2026-09-16T09:00:00\xffZ");
        let out = bin("pin-before-write", &dir)
            .env("TASQX_NOW", raw)
            .args(["list"])
            .output()
            .expect("run tasqx");
        assert_eq!(
            out.status.code(),
            Some(2),
            "a TASQX_NOW that is not Unicode was treated as no pin at all"
        );
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("TASQX_NOW"),
            "the refusal must name the variable: {:?}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    // `about` reads no clock and used to run happily on a broken pin, on the
    // very screen that is supposed to tell you which clock you are on.
    for clockless in [vec!["about"], vec!["docs"], vec!["completions", "bash"]] {
        let out = bad(&clockless);
        assert_eq!(
            out.status.code(),
            Some(2),
            "{clockless:?} ignored a malformed TASQX_NOW"
        );
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("TASQX_NOW"),
            "{clockless:?} refused without naming the variable"
        );
    }
}

/// A pinned clock never travels through a daemon — in either direction.
///
/// Review finding (PR #26): `TASQX_NOW` is read per process and nothing on the
/// wire carries it, so a pinned client talking to an unpinned daemon had the
/// engine stamp and score at one instant while the client parsed and rendered
/// at another. Both halves are closed here: a pinned one-shot command runs
/// in-process even with a daemon reachable, and the two commands that ARE a
/// daemon refuse to start pinned at all.
#[cfg(unix)]
#[test]
fn a_pinned_command_runs_in_process_and_a_pinned_daemon_refuses_to_start() {
    let dir = fresh_config_dir("pin-no-daemon");
    let stub = StubDaemon::start("pin-no-daemon");
    let socket = stub.addr.to_string_lossy().into_owned();

    // The stub accepts and hangs up, so anything that routes to it dies on
    // `UnexpectedEof`. Success here IS the proof that the pin kept the command
    // in-process — the fixture's own `--no-daemon` cannot be what did it,
    // because `--socket` is refused alongside it.
    let mut cmd = common::raw_bin(&dir, &db_path("pin-no-daemon"));
    let pinned = cmd
        .env("TASQX_NOW", "2026-09-16T09:00:00Z")
        .args(["--socket", &socket, "add", "In process, not over the wire"])
        .output()
        .expect("run tasqx");
    assert!(
        pinned.status.success(),
        "a pinned command was routed to a daemon: {}",
        String::from_utf8_lossy(&pinned.stderr)
    );

    // And it landed in the local store, which is the other half of "in-process":
    // the remote path never reads $TASQX_DB at all.
    let listed = bin("pin-no-daemon", &dir)
        .env("TASQX_NOW", "2026-09-16T09:00:00Z")
        .args(["--json", "list"])
        .output()
        .expect("run tasqx");
    let result: serde_json::Value = serde_json::from_slice(&listed.stdout).expect("json");
    assert_eq!(
        result["tasks"].as_array().map(Vec::len),
        Some(1),
        "the pinned write did not reach $TASQX_DB: {result}"
    );

    for server in [vec!["daemon"], vec!["watch"]] {
        let out = bin("pin-no-daemon", &dir)
            .env("TASQX_NOW", "2026-09-16T09:00:00Z")
            .args(&server)
            .output()
            .expect("run tasqx");
        assert_eq!(
            out.status.code(),
            Some(2),
            "`tasqx {}` started on a pinned clock",
            server[0]
        );
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(
            err.contains("TASQX_NOW cannot be served through a daemon"),
            "`tasqx {}` refused without saying why: {err:?}",
            server[0]
        );
    }
}

/// An event written under a pin is inside its own window.
///
/// Review finding (PR #26): `ts` followed the pin but `id` was minted by
/// `Uuid::now_v7()` off the wall clock, and `event.list {from}` bounds on `id`
/// (D59, because `ts` is TEXT that cannot be compared). With the pin AHEAD of
/// real time the new event's id sorted below a floor derived from its own
/// timestamp, so a bounded read dropped rows the same command had just written
/// — silently, since an empty window looks like a quiet day.
#[test]
fn an_event_written_under_a_future_pin_is_inside_its_own_window() {
    let dir = fresh_config_dir("pin-event-floor");
    // Years ahead of the wall clock, which is the shape of the bug: the
    // one-second margin in `event_id_floor` covers a millisecond tick, not a
    // clock disagreement.
    let pin = "2030-01-01T00:00:00Z";
    let added = bin("pin-event-floor", &dir)
        .env("TASQX_NOW", pin)
        .args(["add", "Written in the future"])
        .output()
        .expect("run tasqx");
    assert!(
        added.status.success(),
        "{}",
        String::from_utf8_lossy(&added.stderr)
    );

    let mut child = bin("pin-event-floor", &dir)
        .env("TASQX_NOW", pin)
        .args(["api"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("spawn api");
    {
        use std::io::Write;
        child
            .stdin
            .as_mut()
            .expect("stdin")
            .write_all(
                format!(r#"{{"tasqx":"1","method":"event.list","params":{{"from":"{pin}"}}}}"#)
                    .as_bytes(),
            )
            .expect("write envelope");
    }
    let out = child.wait_with_output().expect("api output");
    let resp: serde_json::Value = serde_json::from_slice(&out.stdout).expect("json");
    let events = resp["result"]["events"]
        .as_array()
        .unwrap_or_else(|| panic!("event.list returned no events array: {resp}"));
    assert!(
        events.iter().any(|e| e["op"] == "add"),
        "the add event is outside a window that starts at its own instant: {resp}"
    );
    // The id is what `from` actually bounds on, and it must carry the PIN: a
    // v7 minted in 2026 starts `01…`, one minted at this pin starts `01b8…`,
    // and the second is the only one that can sort above the floor.
    let id = events[0]["id"].as_str().expect("an event id");
    let pinned_floor = {
        // The same derivation `storage::event_id_floor` uses, spelled out here
        // so the test does not depend on the crate it is guarding.
        let ms: i64 = 1_893_456_000_000 - 1_000; // 2030-01-01T00:00:00Z, less the margin
        format!(
            "{:08x}-{:04x}-7000-8000-000000000000",
            ms >> 16,
            ms & 0xffff
        )
    };
    assert!(
        id > pinned_floor.as_str(),
        "the event id was minted off the wall clock ({id}), so a window starting \
         at the pin cannot contain it"
    );
}

/// A page that cannot be written answers in the shape the caller asked for.
///
/// `tasqx docs --out` and `tasqx docs --screen … --out` both went through one
/// writer that printed `error: cannot create …` on stderr and called `exit(1)`
/// itself. Under `--json` that left a caller with an exit code and nothing to
/// parse — on the one path where it had explicitly asked for a parseable answer
/// — which is exactly the class `json_flag_emits_the_error_envelope_on_the_error
/// _path_too` above fixed for the verbs that route through the shared terminal.
/// The writer now returns `internal`, so the same terminal renders it.
///
/// The unwritable path is a regular FILE standing where a directory component
/// would have to be: `create_dir_all` refuses that on every platform, with no
/// permission games and nothing to clean up but the file itself.
#[test]
fn a_docs_page_that_cannot_be_written_is_a_json_envelope_not_a_bare_exit() {
    let dir = fresh_config_dir("docs-write-envelope");
    let blocker = dir.join("not-a-directory");
    std::fs::write(&blocker, b"a file, not a directory").expect("write the blocker");
    let target = blocker.join("under").join("page.html");

    for args in [
        vec!["--json", "docs", "--screen", "list", "--out"],
        vec!["--json", "docs", "--out"],
    ] {
        let out = bin("docs-write-envelope", &dir)
            .args(&args)
            .arg(&target)
            .output()
            .expect("run");
        assert_eq!(
            out.status.code(),
            Some(1),
            "a failed write must still exit 1: {args:?}"
        );
        let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap_or_else(|e| {
            panic!(
                "`{args:?}` printed no envelope on stdout ({e}): stdout={:?} stderr={:?}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            )
        });
        assert_eq!(v["ok"], false, "{v}");
        assert_eq!(v["error"]["code"], "internal", "{v}");
        let msg = v["error"]["message"].as_str().unwrap_or_default();
        assert!(
            msg.contains("cannot create") || msg.contains("cannot write"),
            "the envelope must name what failed, not just that something did: {v}"
        );
    }
    let _ = std::fs::remove_file(&blocker);
}

/// #838 review: `--raw` is words only, so it takes `--mode lexical` — which
/// the API accepts — and is refused beside a mode that runs meaning, with
/// the engine's own reason, not clap's.
#[test]
fn raw_takes_mode_lexical_and_refuses_a_mode_with_meaning() {
    let dir = fresh_config_dir("raw-mode");
    let run = |args: &[&str]| {
        bin("raw-mode", &dir)
            .args(args)
            .output()
            .expect("run tasqx")
    };
    let out = run(&["memory", "add", "--", "Deploy", "run the smoke tests"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let out = run(&["memory", "search", "--raw", "--mode", "lexical", "smok*"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(String::from_utf8_lossy(&out.stdout).contains("Deploy"));
    for mode in ["hybrid", "semantic"] {
        let out = run(&["memory", "search", "--raw", "--mode", mode, "smok*"]);
        assert_eq!(out.status.code(), Some(2), "{mode}");
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(err.contains("mode: lexical"), "{mode}: {err}");
    }
}

/// D210 / #1119: `tasqx list foo bar` was `unknown filter token`; a bare word is
/// now a case-insensitive title substring, several are ANDed, a quoted phrase is
/// one substring, and `status:any` lifts the status restriction.
#[test]
fn list_matches_title_words_and_status_any_sees_closed_tasks() {
    let dir = std::env::temp_dir().join(format!("tasqx-reg-title-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("config dir");
    let tag = "title-terms";
    let _ = std::fs::remove_file(db_path(tag));
    let run = |args: &[&str]| {
        let out = bin(tag, &dir).args(args).output().expect("run tasqx");
        assert_eq!(out.status.code(), Some(0), "{args:?}: {out:?}");
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    run(&["add", "Weekly planning review"]);
    run(&["add", "Memory explorer polish"]);
    run(&["add", "Review memory"]);
    run(&["add", "Old closed chore"]);
    run(&["done", "4"]);

    let s = run(&["list", "weekly", "REVIEW"]);
    assert!(s.contains("Weekly planning review"), "{s}");
    assert!(!s.contains("Memory explorer"), "{s}");
    let s = run(&["list", "memory explorer"]);
    assert!(s.contains("Memory explorer polish"), "{s}");
    assert!(
        !s.contains("Review memory"),
        "one phrase, not two words: {s}"
    );
    let s = run(&["list", "title:CHORE"]);
    assert!(
        s.contains("Old closed chore"),
        "title: is the explicit key: {s}"
    );
    let s = run(&["list", "chore", "status:any"]);
    assert!(s.contains("Old closed chore"), "status:any sees done: {s}");
    let s = run(&["list", "chore", "status:all"]);
    assert!(s.contains("Old closed chore"), "status:all too: {s}");
}

/// D238: a proposal has no agreed date, so the agenda leaves it out by default
/// — not even as overdue — and shows it only when the filter names triage.
#[test]
fn agenda_leaves_proposals_out_unless_asked() {
    let dir = fresh_config_dir("agenda-triage");
    let run = |args: &[&str]| {
        bin("agenda-triage", &dir)
            .args(args)
            .output()
            .expect("run tasqx")
    };
    assert!(run(&["init", "triageproj"]).status.success());
    for args in [
        &["add", "Late proposal", "due:-5d", "--triage"][..],
        &["add", "Late work", "due:-5d"][..],
    ] {
        assert!(run(args).status.success(), "{args:?}");
    }
    let text = String::from_utf8_lossy(&run(&["agenda"]).stdout).to_string();
    assert!(text.contains("Late work"), "{text}");
    assert!(!text.contains("Late proposal"), "{text}");
    let asked = String::from_utf8_lossy(&run(&["agenda", "status:triage"]).stdout).to_string();
    assert!(asked.contains("Late proposal"), "{asked}");
}

/// #12: while another connection holds the store's write lock, the one-shot
/// reads answer at once instead of failing with `database is locked` after
/// the three-second busy timeout, and a write that genuinely times out says
/// `conflict` (exit 5) with a remedy rather than `internal`.
#[test]
fn reads_answer_while_a_writer_holds_the_lock_and_a_timed_out_write_says_retry() {
    let (cfg, db) = common::scratch_store("reg-writer-lock");
    let run = |args: &[&str]| {
        common::bin(&cfg, &db)
            .args(args)
            .output()
            .expect("spawn tasqx")
    };
    assert!(run(&["init", "perf"]).status.success());
    assert!(run(&["add", "the cache ruling"]).status.success());
    assert!(run(&["memory", "add", "cache", "the cache ruling"])
        .status
        .success());

    let writer = tasqx_core::Engine::open(&db.to_string_lossy()).expect("open the store");
    writer
        .conn()
        .execute_batch("BEGIN IMMEDIATE")
        .expect("hold the write lock");

    for args in [
        &["list"][..],
        &["next"],
        &["show", "1"],
        &["memory", "search", "--mode", "lexical", "cache"],
    ] {
        let started = std::time::Instant::now();
        let out = run(args);
        let took = started.elapsed();
        assert!(
            out.status.success(),
            "{args:?} failed under a held write lock: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            took < std::time::Duration::from_millis(1500),
            "{args:?} waited {took:?} on the writer"
        );
    }

    let out = run(&["add", "blocked"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(5), "{stderr}");
    assert!(stderr.contains("error [conflict]"), "{stderr}");
    assert!(stderr.contains("retry"), "no remedy: {stderr}");
    writer.conn().execute_batch("ROLLBACK").expect("release");

    // A store written before the schema stamp must migrate on its first
    // open, which does need the lock: timing out there is the same
    // retryable conflict, not an `internal` open failure.
    writer
        .conn()
        .execute_batch("PRAGMA user_version = 0; BEGIN IMMEDIATE")
        .expect("unstamp and hold the write lock");
    let out = run(&["list"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(5), "{stderr}");
    assert!(
        stderr.contains("conflict") && stderr.contains("retry"),
        "{stderr}"
    );
    writer.conn().execute_batch("ROLLBACK").expect("release");
}

/// #91: a daemon or stdio MCP server that starts on an unstamped store while
/// another connection holds the write lock gets the same retryable conflict
/// the one-shot verbs do, and says so in its exit status: 5 with the typed
/// code on stderr, not 1, which a supervisor reads as an internal failure.
#[test]
fn serving_an_unstamped_store_under_a_held_writer_exits_with_the_conflict_code() {
    let (cfg, db) = common::scratch_store("reg-serve-busy");
    assert!(common::bin(&cfg, &db)
        .args(["init", "perf"])
        .status()
        .expect("spawn tasqx")
        .success());
    let writer = tasqx_core::Engine::open(&db.to_string_lossy()).expect("open the store");
    writer
        .conn()
        .execute_batch("PRAGMA user_version = 0; BEGIN IMMEDIATE")
        .expect("unstamp and hold the write lock");

    let sock = if cfg!(windows) {
        format!("tasqx-reg-serve-busy-{}", std::process::id())
    } else {
        cfg.join("serve-busy.sock").to_string_lossy().into_owned()
    };
    let db_arg = db.to_string_lossy().into_owned();
    for args in [
        &["daemon", "--socket", &sock, "--db", &db_arg][..],
        &["mcp", "serve"],
    ] {
        let mut child = common::raw_bin(&cfg, &db)
            .args(args)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .expect("spawn tasqx");
        // A server that wrongly starts serves until killed: fail on a
        // deadline instead of hanging the suite.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while child.try_wait().expect("poll tasqx").is_none() {
            if std::time::Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                writer.conn().execute_batch("ROLLBACK").expect("release");
                panic!("{args:?} was still running after 30 s: it started serving");
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let out = child.wait_with_output().expect("collect tasqx output");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(5), "{args:?}: {stderr}");
        assert!(
            out.stdout.is_empty(),
            "{args:?} wrote to stdout: {}",
            String::from_utf8_lossy(&out.stdout)
        );
        assert!(
            stderr.contains("conflict") && stderr.contains("retry"),
            "{args:?}: {stderr}"
        );
    }
    writer.conn().execute_batch("ROLLBACK").expect("release");
}
