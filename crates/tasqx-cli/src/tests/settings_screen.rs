//! The settings screen behind `tasqx config edit`: its rows, its theme and its saves.

use tasqx_core::{ApiError, ErrorCode};

use crate::backend::Backend;
use crate::config_cmd::{
    apply_save, build_row, frame_theme, frame_theme_name, setting_value, settings_rows,
};
use crate::{config, tui};

// ---- config edit: the glue between the screen and the disk -------------

/// `config edit` could be severed from `config::write_value` entirely — a
/// validate-only no-op, so the screen reported success and nothing reached
/// the file — with all 362 tests green. The state machine was covered by 22
/// tests; the twelve lines that turn its decision into a write were covered
/// by none, because every TUI test stopped at the Action.
#[test]
fn a_save_action_actually_reaches_the_writer() {
    let s = config::find("theme.name").unwrap();
    let mut app = tui::settings::App::new(
        vec![build_row(
            s,
            "nord".into(),
            "default".into(),
            &["nord".to_string(), "mono".to_string()],
        )],
        tui::settings::SyncInfo::default(),
    );
    let mut saved = Vec::new();
    let mut seen: Vec<(String, String)> = Vec::new();

    apply_save(&mut app, "theme.name", "mono", None, &mut saved, |st, v| {
        seen.push((st.key.to_string(), v.to_string()));
        Ok(())
    });

    assert_eq!(
        seen,
        vec![("theme.name".to_string(), "mono".to_string())],
        "the writer must be called"
    );
    assert_eq!(
        saved,
        vec![("theme.name".to_string(), "mono".to_string())],
        "and the change recorded"
    );
}

/// A failed write must surface on the screen and must NOT be recorded as a
/// change — otherwise the summary printed after the alt screen closes lists
/// a setting the user's next command will not show.
#[test]
fn a_failed_write_is_reported_and_not_recorded() {
    let s = config::find("theme.name").unwrap();
    let mut app = tui::settings::App::new(
        vec![build_row(s, "nord".into(), "default".into(), &[])],
        tui::settings::SyncInfo::default(),
    );
    let mut saved = Vec::new();

    apply_save(&mut app, "theme.name", "mono", None, &mut saved, |_, _| {
        Err(ApiError::bad_request("disk on fire"))
    });

    assert!(
        saved.is_empty(),
        "a failed write must not count as a change"
    );
}

/// An unknown value must never reach the writer, on this path as much as on
/// `config set` — `theme set` and `config set` already diverged on exactly
/// this once.
#[test]
fn an_invalid_value_never_reaches_the_writer() {
    let s = config::find("theme.name").unwrap();
    let mut app = tui::settings::App::new(
        vec![build_row(s, "nord".into(), "default".into(), &[])],
        tui::settings::SyncInfo::default(),
    );
    let mut saved = Vec::new();
    let mut called = false;

    apply_save(
        &mut app,
        "theme.name",
        "not-a-theme",
        None,
        &mut saved,
        |_, _| {
            called = true;
            Ok(())
        },
    );

    assert!(!called, "validation must run before the writer");
    assert!(saved.is_empty());
}

/// The live preview is the only reason this screen exists, and nothing
/// proved the frame theme follows the picker: hoisting `theme::load` out of
/// the loop — resolving once instead of per frame — left the suite green,
/// because the render test passed a theme in directly.
#[test]
fn the_frame_theme_follows_the_picker_and_yields_to_a_flag() {
    let s = config::find("theme.name").unwrap();
    let themes = vec!["nord".to_string(), "gruvbox".to_string()];
    let mut app = tui::settings::App::new(
        vec![build_row(s, "nord".into(), "default".into(), &themes)],
        tui::settings::SyncInfo::default(),
    );

    assert_eq!(
        frame_theme_name(&app, None),
        "nord",
        "browsing shows the saved value"
    );

    // Open the picker and move: the frame theme must follow the cursor
    // BEFORE anything is committed.
    use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    let press = |c| KeyEvent::new(c, KeyModifiers::NONE);
    app.on_key(press(KeyCode::Enter));
    app.on_key(press(KeyCode::Down));
    let previewed = frame_theme_name(&app, None);
    assert_ne!(
        previewed, "nord",
        "moving the picker must change the frame theme"
    );
    assert!(
        themes.contains(&previewed),
        "and it must be a real candidate: {previewed}"
    );

    // An explicit --theme outranks the preview: the screen must not paint
    // itself in a theme the surrounding terminal is not using.
    assert_eq!(frame_theme_name(&app, Some("mono")), "mono");
    assert_eq!(
        frame_theme_name(&app, Some("   ")),
        previewed,
        "a blank flag is not a flag"
    );
}

/// Review round 1: under the floor `config edit` shows only the warning,
/// and its keys still acted on rows nobody could see (Enter saves a
/// setting). Every key but the way out does nothing until the window is
/// big enough again: a hidden Down leaves the cursor where it was, and
/// nothing is saved.
#[test]
fn under_the_floor_settings_keys_do_nothing() {
    use crate::tui::testing::{Recording, Script};
    use ratatui::crossterm::event::KeyCode;
    let s = config::find("theme.name").unwrap();
    let d = config::find("dashboard.enabled").unwrap();
    let themes = vec!["nord".to_string()];
    let mut app = tui::settings::App::new(
        vec![
            build_row(s, "nord".into(), "default".into(), &themes),
            build_row(d, "true".into(), "default".into(), &themes),
        ],
        tui::settings::SyncInfo::default(),
    );
    let mut be = Backend::Local(tasqx_core::Engine::open_in_memory().expect("store"));
    let ctx = crate::theme::Ctx::new(crate::theme::load("nord", None), crate::theme::Caps::PLAIN);
    let mut term = ratatui::Terminal::new(Recording::new(39, 11)).unwrap();
    let mut input = Script::new()
        .key(std::time::Duration::ZERO, KeyCode::Down)
        .ch('q');
    let saved = crate::config_cmd::settings_loop(
        &mut term,
        &mut input,
        &mut app,
        crate::theme::Caps::PLAIN,
        None,
        &mut be,
        &ctx,
    )
    .unwrap();
    assert!(saved.is_empty());
    assert_eq!(app.selected, 0, "a hidden Down moved the cursor");
    assert_eq!(input.remaining(), 0);
}

/// #36: the settings loop read the theme from disk on every frame. It now
/// loads once per name: the same name is served from what was loaded,
/// and a new name (the preview moving) loads again, so the preview still
/// follows the picker.
#[test]
fn the_frame_theme_is_loaded_once_per_name() {
    let mut loaded = None;
    let mut loads = Vec::new();
    for name in ["nord", "nord", "nord", "gruvbox", "gruvbox", "nord"] {
        let th = frame_theme(&mut loaded, name, None, |n, file| {
            loads.push(n.to_string());
            crate::theme::load_file(n, file)
        });
        assert_eq!(th.theme.name, name);
    }
    assert_eq!(loads, ["nord", "gruvbox", "nord"]);
}

/// Round-1 review of #36: the cache was keyed on the name alone, so a user
/// rewriting `themes/mine.toml` while the screen was open, or creating or
/// deleting it, never saw the preview change. The rewrite here keeps the
/// file's length, so a size-only key would miss it too.
#[test]
fn a_rewritten_theme_file_under_the_same_name_reloads() {
    let mut dir = std::env::temp_dir();
    dir.push(format!("tasqx-frame-theme-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch themes dir");
    let file = dir.join("nord.toml");
    let mut loaded = None;
    let mut loads = 0;
    // Review round 2: the theme is parsed from the very read the cache
    // key came from; the loader is handed it and never reads again.
    let mut tag = |loaded: &mut _| {
        frame_theme(loaded, "nord", Some(&dir), |n, file| {
            loads += 1;
            let file = file.expect("a themes dir was given");
            assert_eq!(
                file.read.as_ref().ok(),
                std::fs::read_to_string(dir.join("nord.toml")).ok().as_ref(),
                "the loader was not handed the file as read"
            );
            crate::theme::load_file(n, Some(file))
        })
        .theme
        .role("tag")
    };
    let builtin = tag(&mut loaded);
    assert_eq!(tag(&mut loaded), builtin, "an unchanged file reloaded");
    std::fs::write(
        &file,
        "extends = \"nord\"\n[roles]\ntag = { fg = \"#123456\" }\n",
    )
    .expect("write theme");
    let first = tag(&mut loaded);
    assert_ne!(first, builtin, "a file that appeared was not picked up");
    std::fs::write(
        &file,
        "extends = \"nord\"\n[roles]\ntag = { fg = \"#654321\" }\n",
    )
    .expect("rewrite theme");
    let second = tag(&mut loaded);
    assert_ne!(second, first, "a same-name rewrite stayed stale");
    std::fs::remove_file(&file).expect("remove theme");
    assert_eq!(tag(&mut loaded), builtin, "a deleted file stayed in use");
    drop(tag);
    assert_eq!(loads, 4, "one load per change, none for the repeat");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Dropping `Home::Store` settings from the snapshot loop — so
/// `default_project` silently never appeared on the screen — left the suite
/// green, because every TUI test built its rows by hand and none exercised
/// the code deciding which settings a user sees.
///
/// The first version of this guard reproduced that mistake: it built the
/// rows by mapping over `SETTINGS` itself and then asserted the result had
/// `SETTINGS.len()` entries. Both sides came from one constant, so it was a
/// self-consistency check that could not fail however the real snapshot
/// broke. It now calls `settings_rows` — the production function — and the
/// expectation comes from the registry, which the function does not consult
/// on the test's behalf.
#[test]
fn every_registered_setting_becomes_a_row() {
    let themes = vec!["nord".to_string()];
    // A store that answers, so a dropped `Home::Store` arm shows up as a
    // MISSING ROW rather than as an error from the lookup.
    let mut store = |_: &str| Ok(Some("inbox".to_string()));
    let rows = settings_rows(&mut store, &themes, None).expect("the snapshot must succeed");

    let seen: Vec<&str> = rows.iter().map(|r| r.setting.key).collect();
    for s in config::SETTINGS {
        assert!(
            seen.contains(&s.key),
            "{} never reached the screen: saw {seen:?}",
            s.key
        );
    }
    assert_eq!(
        rows.len(),
        config::SETTINGS.len(),
        "a setting reached the screen twice"
    );

    // The specific setting the original bug hid, named on purpose: it is
    // the only `Home::Store` entry, so a test that only counted rows would
    // pass if the store arm were replaced by anything that still pushed one.
    let dp = rows
        .iter()
        .find(|r| r.setting.key == "default_project")
        .expect("default_project");
    assert_eq!(
        dp.source, "store",
        "a store-homed row must say where it lives"
    );
    assert_eq!(
        dp.value, "inbox",
        "and must carry the value the store actually returned"
    );
    assert!(dp.choices.is_empty(), "a store setting offers no picker");

    let theme_row = rows.iter().find(|r| r.setting.key == "theme.name").unwrap();
    assert_eq!(
        theme_row.choices, themes,
        "the theme row must carry its candidates"
    );
}

/// `config get`/`list`/`edit` rendered a FAILED `core.capabilities` call as
/// the empty string: `store_value` was `.ok()?`, so a dead daemon mid-request
/// came back as a blank line and exit 0, indistinguishable from an unset
/// setting. A failure is not a value.
///
/// Driven through the closure seam because `Backend::Local` cannot fail this
/// call at all — without the seam this error path is unreachable from a test.
#[test]
fn a_failing_store_lookup_is_an_error_not_a_blank_value() {
    let boom = || ApiError::internal("daemon transport error: broken pipe");
    let dp = config::find("default_project").expect("the store-homed setting");

    let err = setting_value(&mut |_| Err(boom()), dp, None)
        .expect_err("a failed lookup must not resolve to a value");
    assert_eq!(err.code, ErrorCode::Internal);
    assert!(
        err.message.contains("broken pipe"),
        "the cause must survive: {}",
        err.message
    );

    // The screen snapshot must refuse for the same reason: showing a blank
    // `default_project` row invites the user to "fix" a setting that is fine.
    // `Row` is not Debug, so match rather than `expect_err`.
    match settings_rows(&mut |_| Err(boom()), &["nord".to_string()], None) {
        Ok(rows) => panic!("the snapshot painted a failure as {} rows", rows.len()),
        Err(e) => assert!(e.message.contains("broken pipe"), "{}", e.message),
    }

    // And the success path still resolves normally, so the guard above is
    // about the ERROR and not about the function refusing everything.
    let (v, src) = setting_value(&mut |_| Ok(Some("work".into())), dp, None).expect("ok");
    assert_eq!((v.as_str(), src.as_str()), ("work", "store"));
}
