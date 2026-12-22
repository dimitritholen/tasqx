//! One setting by its key: read from its home, checked and stored.

use serde_json::{json, Value};
use tasqx_core::ApiError;

use crate::backend::Backend;
use crate::config_cmd::edit::build_row;
use crate::config_cmd::effective::effective_setting;
use crate::config_cmd::themes::themes_dir;
use crate::theme::Ctx;
use crate::{config, render, theme, tui, CmdOutcome, StoreLookup};

/// Persist one setting and describe the write. The single implementation behind
/// `tasqx config set <key> <value>` and `tasqx theme set <name>`.
pub(crate) fn set_setting(key: &str, value: &str) -> CmdOutcome {
    let s = config::find(key).ok_or_else(|| unknown_key(key))?;
    validate_setting(s.key, value)?;
    let path = config::write_value(None, s, value)?;
    let mut text = format!("{} = {}  ({})\n", s.key, value, path.display());
    if let Some(p) = theme_pointer(s.key) {
        text.push_str(&format!("{p}\n"));
    }
    Ok((
        json!({ "key": s.key, "value": value, "path": path.to_string_lossy() }),
        text,
    ))
}

/// `tasqx config set`: [`set_setting`], and what else the person has to do for
/// it to work.
pub(crate) fn set_and_tell(be: &mut Backend, ctx: &Ctx, key: &str, value: &str) -> CmdOutcome {
    let (result, mut text) = set_setting(key, value)?;
    for told in crate::sync::told_when_set(be, key, value) {
        text.push_str(&render::note_line(ctx, &told));
    }
    Ok((result, text))
}

/// The live value of a `Home::Store` setting. Read from `core.capabilities`,
/// which already reports `default_project`, so this needs no new API method.
///
/// `Result<Option<_>>` and not `Option<_>`: the two answers "this setting is not
/// set" and "we could not ask the store" are different facts and the caller
/// must be able to tell them apart. The first version was `.ok()?`, which
/// flattened a failed `core.capabilities` call — a dead daemon mid-request, say
/// — into `None`, which every caller then rendered as the empty string. So
/// `config get default_project` answered a transport failure with a blank line
/// and exit 0, and a script reading that value could not tell it from an unset
/// one. A failure is not a value.
pub(crate) fn store_value(be: &mut Backend, key: &str) -> Result<Option<String>, ApiError> {
    let caps = be.call("core.capabilities", &json!({}))?;
    Ok(caps.get(key).and_then(Value::as_str).map(str::to_string))
}

/// One setting's resolved value and the label naming where it came from.
///
/// The ONE answer for all three readers — `config get`, `config list` and the
/// `config edit` snapshot. It was spelled out three times, and the three copies
/// are exactly how a `Home::Store` setting can go missing from one surface
/// while the other two keep reporting it (D30: derive it, do not keep three
/// lists in sync).
pub(crate) fn setting_value(
    store: StoreLookup,
    s: &config::Setting,
    flag: Option<&str>,
) -> Result<(String, String), ApiError> {
    match s.home {
        config::Home::Store => Ok((store(s.key)?.unwrap_or_default(), "store".to_string())),
        config::Home::Toml => {
            // The EFFECTIVE value, never the one a layer asked for and the tool
            // discarded. The warning is dropped here rather than printed:
            // `build_ctx` has already resolved the same setting from the same
            // layers this run and said it once.
            let (v, src, _) = effective_setting(s, flag, file_value(s)?.as_deref());
            Ok((v, src.label(s)))
        }
    }
}

/// Every registered setting, as the rows the interactive screen shows.
///
/// This is the code that decides which settings a user SEES, and it is extracted
/// so a test can run it. Dropping the `Home::Store` arm — so `default_project`
/// silently never appeared on screen — used to leave the whole suite green,
/// because the loop was inline in `run_config_edit`, which needs a real
/// terminal, and every TUI test built its rows by hand.
pub(crate) fn settings_rows(
    store: StoreLookup,
    themes: &[String],
    theme_flag: Option<&str>,
) -> Result<Vec<tui::settings::Row>, ApiError> {
    let mut rows = Vec::new();
    for s in config::SETTINGS {
        let (value, source) = setting_value(store, s, setting_flag_value(s, theme_flag))?;
        rows.push(build_row(s, value, source, themes));
    }
    Ok(rows)
}

/// An unknown key must name the valid ones. Without the list the user's only
/// recourse is to guess, and the registry already knows the answer.
pub(crate) fn unknown_key(key: &str) -> ApiError {
    let valid: Vec<&str> = config::SETTINGS.iter().map(|s| s.key).collect();
    ApiError::bad_request(format!(
        "unknown setting {key:?} (valid: {})",
        valid.join(", ")
    ))
}

/// Read one setting from `config.toml` strictly, reporting a wrong-typed value
/// on stderr before returning the fallback.
///
/// A warning and not an error, on purpose. A malformed file is a parse error
/// because nothing in it can be trusted; a wrong-typed value is one bad line in
/// a file whose other keys still work, and failing the command would break
/// `config list` — the command you run to find exactly this — over that one
/// line. stderr keeps stdout scriptable, so `$(tasqx config get theme.name)`
/// still yields a usable value while the human sees what the file did.
///
/// Every `tasqx config` read goes through here rather than calling
/// `toml_value_strict` directly, so a new read site cannot quietly re-acquire
/// the silence this replaced.
pub(crate) fn file_value(s: &config::Setting) -> Result<Option<String>, ApiError> {
    let read = config::toml_value_strict(None, s)?;
    if let Some(m) = &read.mismatch {
        eprintln!("warning: {m}");
    }
    Ok(read.value)
}

/// The one-line pointer to the command that makes a theme change visible.
///
/// tasqx's normal output carries only a few coloured accents, so a user who
/// switches themes sees almost nothing change in `tasqx list` and reasonably
/// concludes the write did not take — which is exactly what happened: gruvbox
/// was saved correctly from `config edit` and the user came back asking where
/// they were supposed to notice. `tasqx theme show` prints every role with a
/// swatch and is the only place the choice is obvious.
///
/// One function, three callers (`theme set`, `config set`, `config edit`),
/// because a pointer added to one write path and not the others is precisely
/// how those three drifted apart over validation once already. `None` for every
/// other key: `tokens.enabled = true` has nothing to do with themes.
pub(crate) fn theme_pointer(key: &str) -> Option<&'static str> {
    (key == "theme.name").then_some("See it with `tasqx theme show`.")
}

/// Reject a value that would persist but never take effect.
///
/// Shared because the first version put theme validation inline in `theme set`
/// only — so `tasqx theme set bogus` was rejected while
/// `tasqx config set theme.name bogus` wrote it happily and exited 0, and
/// `theme show bogus` previewed the default as if nothing were wrong. The
/// primitive was looser than its own alias, which is backwards: `theme::load`
/// falls back to the default for an unknown name, so the write persists a value
/// that silently does nothing on every run from then on.
/// The CLI-flag layer for one setting. The registry says WHICH settings carry
/// a flag (`Setting::flag`); the invocation supplies that flag's value — today
/// only `--theme` exists, and this is the ONE place it is wired to its
/// setting. Three call sites used to spell the rule as
/// `s.key == "theme.name"` independently — the parallel-list shape D30 exists
/// to kill: a second flag-carrying setting had to be wired into each, and a
/// missed one silently mis-reported the winning layer.
pub(crate) fn setting_flag_value<'a>(
    s: &config::Setting,
    theme_flag: Option<&'a str>,
) -> Option<&'a str> {
    match s.flag {
        Some("--theme") => theme_flag,
        _ => None,
    }
}

/// Why `name` would not be drawn as itself: its file cannot be read or is not
/// valid TOML, or is gone. `theme::load` falls back to another theme for all
/// three, so the `config edit` list drew the fallback and saved the name as if
/// it had worked (D323). `None` for a file that only had parts of it dropped,
/// which D46 reports and still uses.
pub(super) fn theme_problem(
    name: &str,
    loaded: &theme::Loaded,
    dir: Option<&std::path::Path>,
) -> Option<String> {
    let Some(why) = loaded.file.rejection() else {
        let gone = loaded.file == theme::FileOutcome::Untouched && !theme::BUILTINS.contains(&name);
        return gone.then(|| "its file is gone".to_string());
    };
    // The path is known from the name, and toml's drawing of the line needs
    // columns this has not got; its first line and its reason say enough.
    let file = dir
        .unwrap_or(std::path::Path::new(""))
        .join(format!("{name}.toml"));
    let why = why
        .strip_prefix(&format!("theme file {}: ", file.display()))
        .unwrap_or(why);
    let why = why.strip_prefix("invalid theme TOML: ").unwrap_or(why);
    let said: Vec<&str> = why
        .lines()
        .map(str::trim)
        .filter(|l| {
            !l.is_empty()
                && !l
                    .trim_start_matches(|c: char| c.is_ascii_digit() || c == ' ')
                    .starts_with('|')
        })
        .collect();
    Some(render::san(&said.join(": ")))
}

pub(crate) fn validate_setting(key: &str, value: &str) -> Result<(), ApiError> {
    // Dispatch on the registry's declared vocabulary, never the key string —
    // config/registry.rs declares `choices: Choices::Themes` precisely so callers do
    // not test keys. Matched on the key, a second Themes-valued setting
    // silently skipped validation: the `theme set bogus` bug this function
    // was created to fix, re-armed.
    let themed = config::find(key).is_some_and(|s| s.choices == config::Choices::Themes);
    if themed {
        let known = theme::BUILTINS.contains(&value)
            || themes_dir().is_some_and(|d| d.join(format!("{value}.toml")).is_file());
        if !known {
            return Err(ApiError::bad_request(format!(
                "unknown theme {value:?} (try `tasqx theme list`)"
            )));
        }
        let dir = themes_dir();
        let loaded = theme::load_reporting(value, dir.as_deref());
        if let Some(why) = theme_problem(value, &loaded, dir.as_deref()) {
            return Err(ApiError::bad_request(format!(
                "theme {value:?} cannot be used: {why}"
            )));
        }
    }
    Ok(())
}
