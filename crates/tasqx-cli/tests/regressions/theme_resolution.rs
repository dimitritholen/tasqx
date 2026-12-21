//! Which theme a command ends up using, and what it says when the one asked for
//! is unknown or broken.

use super::support::{bin, fresh_config_dir};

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
