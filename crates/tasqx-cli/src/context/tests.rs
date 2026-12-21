use crate::config_cmd::{effective_setting, unknown_theme_warning, validate_setting};
use crate::context::build_ctx;
use crate::{config, theme};

/// `theme set` rejects an unknown name because it PERSISTS one; `--theme`
/// and `$TASQX_THEME` apply to a single run, so they must still render —
/// `tasqx --theme typo add "urgent thing"` may not refuse to record work
/// because a colour scheme was misspelled. But the silence was wrong: a
/// typo rendered nord with no hint, which reads as the flag being ignored
/// rather than the name being wrong.
#[test]
fn an_unknown_theme_from_a_flag_warns_without_refusing() {
    assert!(
        validate_setting("theme.name", "geen-thema-xyz").is_err(),
        "fixture must be unknown"
    );
    assert!(
        validate_setting("theme.name", "nord").is_ok(),
        "a built-in must stay valid"
    );
    // The warning itself, not a proxy for it.
    let msg = unknown_theme_warning("theme.name", "geen-thema-xyz", "--theme").expect("must warn");
    assert!(msg.contains("geen-thema-xyz"), "{msg}");
    assert!(
        msg.contains("--theme"),
        "must name the layer it came from: {msg}"
    );
    assert!(
        msg.contains("theme list"),
        "must point somewhere useful: {msg}"
    );
    assert!(
        unknown_theme_warning("theme.name", "nord", "--theme").is_none(),
        "a real theme is silent"
    );

    // And the command still runs: rendering must never refuse over a theme.
    let ctx = build_ctx(Some("geen-thema-xyz"));
    assert_eq!(
        ctx.theme.name,
        theme::DEFAULT_THEME,
        "an unknown name falls back, it does not panic"
    );
}

/// #197 — a rejected layer must fall through to the NEXT layer in the D9
/// chain, not straight to the bottom. `effective_setting` used to call
/// `config::resolve` once and discard straight to the default the moment
/// that single winning layer failed validation, so `--theme gruvbx` with
/// `gruvbox` sitting in `config.toml` reported `nord`/`Source::Default` —
/// a value the user had typed and persisted, thrown away over a typo in a
/// *different, higher* layer.
#[test]
fn a_rejected_flag_falls_through_to_config_toml_not_the_default() {
    let s = config::find("theme.name").unwrap();
    let (value, source, warning) = effective_setting(s, Some("gruvbx"), Some("gruvbox"));
    assert_eq!(
        value, "gruvbox",
        "config.toml must win once --theme is rejected"
    );
    assert_eq!(
        source,
        config::Source::File,
        "and be credited as the source, not `default`"
    );
    let msg = warning.expect("the rejected flag must still warn");
    assert!(msg.contains("gruvbx"), "{msg}");
    assert!(msg.contains("--theme"), "{msg}");
    assert!(
        msg.contains("config.toml"),
        "the message must name the layer that actually won, not just say \
         \"using the default\": {msg}"
    );
}

/// The chain's floor is still the default when NOTHING validates — the
/// case `effective_setting` already covered before #197, pinned so the
/// per-layer walk cannot quietly drop it.
#[test]
fn a_rejected_flag_with_no_valid_layer_below_it_still_falls_to_the_default() {
    let s = config::find("theme.name").unwrap();
    let (value, source, warning) = effective_setting(s, Some("gruvbx"), None);
    assert_eq!(value, s.default);
    assert_eq!(source, config::Source::Default);
    let msg = warning.expect("must still warn");
    assert!(
        msg.contains("gruvbx") && msg.contains("using the default"),
        "{msg}"
    );
}

/// #94 review: a config test re-run under a `TASQX_CONFIG_CHILD` it
/// inherited (from a shell, a CI job, or a test binary run by hand)
/// skipped the fork, took whatever `TASQX_CONFIG_DIR` named for its own
/// scratch directory and deleted it, a real user's config included. Each
/// config test is run here under an inherited marker against a directory
/// holding a config and a sentinel: it must refuse, and leave both alone.
#[test]
fn a_config_test_under_an_inherited_marker_refuses_and_touches_nothing() {
    // Every test that calls `in_config_child`.
    let tests = ["context::tests::build_ctx_reads_config_toml_once"];
    let tmp = std::env::temp_dir();
    let pid = std::process::id();
    let plain = tmp.join(format!("tasqx-inherited-marker-{pid}"));
    // Shaped like a scratch root, with a user's config already inside.
    let root = tmp.join(format!("{}inherited-{pid}", crate::CONFIG_CHILD_ROOT));
    let held = root.join("config");
    let cases = [
        ("0".into(), plain.clone()),
        ("1".into(), plain.clone()),
        (plain.clone(), plain.clone()),
        (root.clone(), plain.clone()),
        (root.clone(), held.clone()),
    ];
    for test in tests {
        for (marker, config_dir) in &cases {
            for dir in [&plain, &held] {
                let _ = std::fs::remove_dir_all(dir);
                std::fs::create_dir_all(dir).unwrap();
                std::fs::write(dir.join("config.toml"), "[theme]\nname = \"nord\"\n").unwrap();
                std::fs::write(dir.join("sentinel"), "keep me").unwrap();
            }
            let out = std::process::Command::new(std::env::current_exe().unwrap())
                .args([test, "--exact", "--nocapture"])
                .env(crate::CONFIG_CHILD, marker)
                .env("TASQX_CONFIG_DIR", config_dir)
                .output()
                .unwrap();
            let case = format!("{test} under {marker:?} with {config_dir:?}");
            assert!(
                !out.status.success(),
                "{case} must refuse to run:\n{}",
                String::from_utf8_lossy(&out.stdout)
            );
            let said = format!(
                "{}{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
            assert!(
                said.contains("refusing to run"),
                "{case} failed for another reason than the refusal:\n{said}"
            );
            for dir in [&plain, &held] {
                assert_eq!(
                    std::fs::read_to_string(dir.join("sentinel"))
                        .ok()
                        .as_deref(),
                    Some("keep me"),
                    "{case} touched {dir:?}"
                );
                assert_eq!(
                    std::fs::read_to_string(dir.join("config.toml"))
                        .ok()
                        .as_deref(),
                    Some("[theme]\nname = \"nord\"\n"),
                    "{case} touched the config in {dir:?}"
                );
            }
        }
    }
    let _ = std::fs::remove_dir_all(&plain);
    let _ = std::fs::remove_dir_all(&root);
}

/// D274: `build_ctx` reads `config.toml` once, for the file warnings, the
/// theme name and the time format together, every reader that defaults to
/// the user's file shares that one parse, and it still honours what it
/// read. It read and parsed the file three times before every command.
///
/// #94: this used to count reads through `build_ctx_in` over a
/// `ConfigFile` of its own, which `build_ctx` never hands it, so neither
/// `build_ctx` nor a `toml_value(None, ..)` was under the count. It runs
/// in a process of its own because the user's file is one per process.
#[test]
fn build_ctx_reads_config_toml_once() {
    let Some(dir) = crate::in_config_child(module_path!(), "build_ctx_reads_config_toml_once")
    else {
        return;
    };
    std::fs::write(
        dir.join("config.toml"),
        "[theme]\nname = \"gruvbox\"\n[detail]\ntime_format = \"iso\"\n",
    )
    .unwrap();

    let ctx = build_ctx(None);
    let tf = config::find("detail.time_format").unwrap();
    let theme = config::find("theme.name").unwrap();
    assert_eq!(config::toml_value(None, tf).as_deref(), Some("iso"));
    assert_eq!(
        config::toml_value_strict(None, theme)
            .unwrap()
            .value
            .as_deref(),
        Some("gruvbox")
    );
    assert_eq!(
        config::reads(),
        1,
        "config.toml must be read once for build_ctx and the readers after it"
    );
    assert_eq!(ctx.time_format, tasqx_core::markdown::TimeFormat::Iso);
    assert_eq!(ctx.theme.name, "gruvbox");

    // A write through the config writer is seen by the next read, and only
    // that read goes back to the disk: the writer reads the file once to
    // edit it, and the readers once after it.
    config::write_value(None, tf, "relative").unwrap();
    assert_eq!(config::reads(), 2, "the writer reads the file it edits");
    assert_eq!(config::toml_value(None, tf).as_deref(), Some("relative"));
    assert_eq!(config::toml_value(None, tf).as_deref(), Some("relative"));
    assert_eq!(config::reads(), 3, "one write costs one re-read");
    crate::config_child_passed(&dir);
}
