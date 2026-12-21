//! `tasqx config`: what it reads, checks, stores and warns about.

use std::time::Duration;

use clap::Parser;
use serde_json::json;

use crate::backend::Backend;
use crate::command::{Cli, ConfigAction};
use crate::config_cmd::{
    config_file_warnings_in, effective_setting, idle_timeout_from_minutes, run_config,
    saved_summary, theme_pointer, validate_setting,
};
use crate::theme::Ctx;
use crate::{config, theme};

// ---- the theme pointer (D26 follow-up) ----------------------------------

/// `config edit` saved a theme and said only `theme.name = gruvbox`, which
/// the user could not act on: tasqx's own output barely changes colour, so
/// they came back asking where they were supposed to see it. This is the
/// only reachable test of that path — the rest of `run_config_edit` needs a
/// real terminal — so without it the TUI could lose the pointer silently
/// while the two non-interactive paths stayed covered end to end.
#[test]
fn config_edit_summary_points_a_saved_theme_at_theme_show() {
    let saved = vec![("theme.name".to_string(), "gruvbox".to_string())];
    let text = saved_summary(&saved);
    assert!(text.contains("theme.name = gruvbox"), "{text}");
    assert!(text.contains("tasqx theme show"), "{text}");
}

/// The pointer is theme-specific. An unconditional append would satisfy the
/// test above while telling someone who toggled token attribution to go look
/// at a colour swatch.
#[test]
fn config_edit_summary_says_nothing_about_themes_for_other_keys() {
    let saved = vec![("tokens.enabled".to_string(), "true".to_string())];
    let text = saved_summary(&saved);
    assert_eq!(text, "tokens.enabled = true\n");
}

/// The no-op case still has to read as a no-op; folding the pointer in
/// unconditionally would have printed advice about a theme nobody set.
#[test]
fn config_edit_summary_reports_an_untouched_session() {
    assert_eq!(saved_summary(&[]), "no changes\n");
}

/// The pointer names a command that must actually exist and take no
/// arguments. A hint pointing at a verb tasqx does not have is worse than
/// no hint; this pins the text to something clap can parse.
#[test]
fn the_pointed_at_command_is_a_real_one() {
    let hint = theme_pointer("theme.name").expect("theme.name has a pointer");
    assert!(hint.contains("tasqx theme show"), "{hint}");
    Cli::try_parse_from(["tasqx", "theme", "show"]).expect("`tasqx theme show` must parse");
}

/// #192 — a broken or misspelled `config.toml` must earn a warning
/// wherever `config_file_warnings_in` is asked, independent of the
/// per-setting readers (`toml_value`/`toml_value_strict`), which
/// stay silent or narrowly scoped for their own reasons.
#[test]
fn config_file_warnings_name_a_parse_error_and_every_unknown_key() {
    let dir = std::env::temp_dir().join(format!("tasqx-cfgwarn-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    // An unclosed table: not valid TOML at all.
    std::fs::write(dir.join("config.toml"), "[theme\nname = \"nord\"\n").unwrap();
    let warnings = config_file_warnings_in(&dir);
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains("not valid TOML"), "{warnings:?}");

    // Two misspelled keys: parse-clean TOML, but neither key is a setting.
    std::fs::write(
        dir.join("config.toml"),
        "[theme]\nnmae = \"nord\"\n[dashboard]\nwindw = \"month\"\n",
    )
    .unwrap();
    let warnings = config_file_warnings_in(&dir);
    assert_eq!(warnings.len(), 2, "{warnings:?}");
    assert!(
        warnings.iter().any(|w| w.contains("theme.nmae")),
        "{warnings:?}"
    );
    assert!(
        warnings.iter().any(|w| w.contains("dashboard.windw")),
        "{warnings:?}"
    );

    // A clean file, and a missing one, must both stay silent.
    std::fs::write(dir.join("config.toml"), "[theme]\nname = \"gruvbox\"\n").unwrap();
    assert!(config_file_warnings_in(&dir).is_empty());
    std::fs::remove_file(dir.join("config.toml")).unwrap();
    assert!(
        config_file_warnings_in(&dir).is_empty(),
        "no file is a fresh install"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// The one conversion between `[daemon] idle_timeout` and what the daemon
/// takes (D5), including both spellings of "never".
///
/// The junk case is not hypothetical: `write_value` only guards
/// `config set`, so a hand-edited `idle_timeout = "soon"` reaches this
/// function as whatever the resolver handed back, and the wrong answer here
/// is a daemon that exits at some invented deadline the file never asked
/// for. Every failure lands on "never", the same direction
/// `config_is_enabled` falls in.
#[test]
fn an_idle_timeout_of_zero_or_junk_is_never_and_minutes_become_a_duration() {
    assert_eq!(idle_timeout_from_minutes("0"), None, "0 means never");
    assert_eq!(
        idle_timeout_from_minutes(config::find("daemon.idle_timeout").unwrap().default),
        None,
        "and the shipped default is that off switch"
    );
    assert_eq!(idle_timeout_from_minutes("soon"), None);
    assert_eq!(idle_timeout_from_minutes(""), None);
    assert_eq!(idle_timeout_from_minutes("-5"), None);
    assert_eq!(
        idle_timeout_from_minutes("15"),
        Some(Duration::from_secs(900)),
        "minutes, not seconds — a daemon that left after 15 seconds would be \
         indistinguishable from a crash"
    );
    assert_eq!(
        idle_timeout_from_minutes(" 1 "),
        Some(Duration::from_secs(60)),
        "the resolver hands back what the file held, whitespace and all"
    );
}

/// The theme validator must not be applied to settings that are not themes.
///
/// `effective_setting` runs for EVERY registered setting, and a first
/// version handed each one to a validator that hard-coded `theme.name`. So
/// a boolean `enabled = true` in config.toml was validated as a theme name,
/// failed, and was discarded in favour of the default — the user's value
/// silently dropped and reported as `default` by `config get`/`config list`.
/// That is the silent-drop class (D27/D32/D35) reappearing inside the fix
/// for a silent drop, which is exactly why this asserts over the whole
/// registry rather than over `theme.name` alone.
#[test]
fn only_the_theme_setting_is_validated_as_a_theme() {
    for s in config::SETTINGS {
        if s.key == "theme.name" {
            continue;
        }
        // A value this setting can legitimately hold must survive the
        // effective-value resolution untouched, whatever it looks like.
        let held = match s.kind {
            config::Kind::Bool => "true",
            config::Kind::Uint => "4318",
            config::Kind::Minutes => "15",
            _ => "a-value-that-is-not-a-theme",
        };
        let (value, source, warning) = effective_setting(s, None, Some(held));
        assert_eq!(
            value, held,
            "{}: a file value must survive, not be replaced",
            s.key
        );
        assert!(
            warning.is_none(),
            "{}: must not warn about themes: {warning:?}",
            s.key
        );
        assert!(
            !matches!(source, config::Source::Default),
            "{}: the file supplied it, so the file must be credited",
            s.key
        );
    }
}

// ---- the config verb ----------------------------------------------------

/// `config list` has to show BOTH homes. A user asking "what are my
/// settings" expects their default project in the list, and omitting it
/// because it lives in the store rather than the file would be a lie by
/// omission. Writing is a different question — reading is not.
#[test]
fn config_list_reports_both_homes_with_their_source() {
    let e = tasqx_core::Engine::open_in_memory().unwrap();
    e.project_create(&json!({ "name": "work" })).unwrap();
    let mut be = Backend::Local(e);
    let ctx = Ctx::new(theme::default_theme(), theme::Caps::PLAIN);

    let (result, text) = run_config(&mut be, &ctx, &ConfigAction::List, None).expect("list ran");

    let rows = result["settings"].as_array().expect("a settings array");
    let keys: Vec<&str> = rows.iter().map(|r| r["key"].as_str().unwrap()).collect();
    assert!(keys.contains(&"theme.name"), "{keys:?}");
    assert!(
        keys.contains(&"default_project"),
        "the store home must appear too: {keys:?}"
    );

    let dp = rows.iter().find(|r| r["key"] == "default_project").unwrap();
    assert_eq!(dp["value"], "work", "the store value must be the live one");
    assert_eq!(dp["home"], "store");
    assert!(
        text.contains("default_project"),
        "the human table must show it too"
    );
}

/// tasqx audit 2026-09 #223: `config.rs::Setting` has always carried a
/// `summary` — `config list --json` includes it per row — but
/// `tasqx --json config get <key>` answered `{key, value}` with no way
/// for a caller to learn what `tokens.enabled` or `otlp.port` actually do
/// short of reading the source. Plain-text `config get` stdout stays
/// untouched on purpose: `config_get_is_silent_about_a_well_typed_value`
/// and `a_wrong_typed_value_stays_silent_outside_config` already pin it
/// to exactly the value on stdout and nothing on stderr, for
/// `x=$(tasqx config get key)` scripting — so the summary can only be
/// additive JSON, not a second stdout line.
#[test]
fn config_get_json_carries_the_settings_own_summary() {
    let e = tasqx_core::Engine::open_in_memory().unwrap();
    let mut be = Backend::Local(e);
    let ctx = Ctx::new(theme::default_theme(), theme::Caps::PLAIN);

    let key = "otlp.enabled";
    let want = config::find(key)
        .expect("otlp.enabled is a real setting")
        .summary;
    let (result, _) = run_config(
        &mut be,
        &ctx,
        &ConfigAction::Get {
            key: key.to_string(),
        },
        None,
    )
    .expect("get ran");
    assert_eq!(
        result["summary"], want,
        "`tasqx --json config get {key}` must carry the setting's own \
         summary: {result:?}"
    );
}

/// `config get` on a key nobody registered must say so and list the valid
/// ones. Today an unknown key in config.toml is read by nothing and
/// reported by nothing, so a typo looks like it worked.
#[test]
fn config_get_rejects_an_unknown_key_and_names_the_valid_ones() {
    let e = tasqx_core::Engine::open_in_memory().unwrap();
    let mut be = Backend::Local(e);
    let ctx = Ctx::new(theme::default_theme(), theme::Caps::PLAIN);

    let err = run_config(
        &mut be,
        &ctx,
        &ConfigAction::Get {
            key: "theme.nmae".into(),
        },
        None,
    )
    .expect_err("an unknown key must not succeed");
    assert_eq!(err.code, tasqx_core::ErrorCode::BadRequest);
    assert!(
        err.message.contains("theme.name"),
        "must list valid keys: {}",
        err.message
    );
}

/// `--theme` is the highest-precedence layer in D9, and `config` — the one
/// command whose stated job is naming the layer that won — could not see it.
/// Driven before the fix: with `[theme] name = "gruvbox"` on disk,
/// `tasqx --theme mono theme list` rendered "mono ← active" while
/// `tasqx --theme mono config get theme.name` answered "gruvbox". The binary
/// disagreed with its own settings report. `Source::Flag` was constructible
/// only from a unit test and unreachable from every user-facing path.
#[test]
fn config_reports_the_flag_layer_when_one_is_given() {
    let e = tasqx_core::Engine::open_in_memory().unwrap();
    let mut be = Backend::Local(e);
    let ctx = Ctx::new(theme::default_theme(), theme::Caps::PLAIN);

    let (result, _) = run_config(
        &mut be,
        &ctx,
        &ConfigAction::Get {
            key: "theme.name".into(),
        },
        Some("mono"),
    )
    .expect("get ran");
    assert_eq!(
        result["value"], "mono",
        "the flag must win over file and default"
    );

    let (listed, _) =
        run_config(&mut be, &ctx, &ConfigAction::List, Some("mono")).expect("list ran");
    let row = listed["settings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["key"] == "theme.name")
        .unwrap()
        .clone();
    assert_eq!(row["value"], "mono");
    assert_eq!(
        row["source"], "--theme",
        "the SOURCE column must name the flag"
    );
}

/// Derived from the registry, never a key list: every `Choices::Themes`
/// setting is validated, so a second Themes-valued setting cannot join
/// the registry and silently skip the check — the exact hole the old
/// `key == "theme.name"` match left open.
#[test]
fn every_themes_choiced_setting_validates_its_value() {
    let themed: Vec<_> = config::SETTINGS
        .iter()
        .filter(|s| s.choices == config::Choices::Themes)
        .collect();
    assert!(
        !themed.is_empty(),
        "the registry carries at least one Themes setting, or this guard is vacuous"
    );
    for s in themed {
        assert!(
            validate_setting(s.key, "geen-thema-xyz").is_err(),
            "{}",
            s.key
        );
        assert!(validate_setting(s.key, "nord").is_ok(), "{}", s.key);
    }
}

/// `theme set bogus` was rejected while `config set theme.name bogus` wrote
/// it and exited 0 — the primitive was looser than its own alias, which is
/// backwards. The written name silently does nothing on every run from then
/// on, because `theme::load` falls back to the default for an unknown name.
#[test]
fn config_set_validates_the_value_not_just_the_key() {
    let e = tasqx_core::Engine::open_in_memory().unwrap();
    let mut be = Backend::Local(e);
    let ctx = Ctx::new(theme::default_theme(), theme::Caps::PLAIN);

    let err = run_config(
        &mut be,
        &ctx,
        &ConfigAction::Set {
            key: "theme.name".into(),
            value: "not-a-theme".into(),
        },
        None,
    )
    .expect_err("an unknown theme must not be persisted");
    assert_eq!(err.code, tasqx_core::ErrorCode::BadRequest);
    assert!(
        err.message.contains("theme list"),
        "must point at the lister: {}",
        err.message
    );
}

/// D21 put default_project in the store on purpose. `config set` must
/// refuse it and name the verb that owns it, rather than writing a second
/// copy into config.toml where nothing validates it against the store.
#[test]
fn config_set_refuses_a_store_owned_key_and_names_its_verb() {
    let e = tasqx_core::Engine::open_in_memory().unwrap();
    let mut be = Backend::Local(e);
    let ctx = Ctx::new(theme::default_theme(), theme::Caps::PLAIN);

    let err = run_config(
        &mut be,
        &ctx,
        &ConfigAction::Set {
            key: "default_project".into(),
            value: "work".into(),
        },
        None,
    )
    .expect_err("a store-owned key must not be writable through config set");
    assert_eq!(err.code, tasqx_core::ErrorCode::BadRequest);
    assert!(
        err.message.contains("tasqx use"),
        "must name the verb: {}",
        err.message
    );
}
