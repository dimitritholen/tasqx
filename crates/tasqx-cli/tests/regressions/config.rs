//! What `config` reports, warns about and refuses.

use super::support::{bin, fresh_config_dir};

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
