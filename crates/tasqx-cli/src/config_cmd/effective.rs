//! The value a setting has in effect, and the warnings about a file or a theme
//! name that does not hold.

use crate::config;
use crate::config_cmd::values::{unknown_key, validate_setting};

/// Resolve the active theme (flag > $TASQX_THEME > config > default) and detect
/// terminal capability, producing the render context every command shares.
/// Warn, but never refuse, when a theme name cannot be honoured.
///
/// `theme set` and `config set` REJECT an unknown name because they persist it,
/// and a persisted name that silently does nothing is a lie the user carries
/// forever. `--theme` and `$TASQX_THEME` apply to one invocation, so the same
/// treatment would be wrong in the other direction: `tasqx --theme typo add
/// "urgent thing"` must still capture the task. Refusing to record work because
/// a colour scheme was misspelled is the one thing a task manager may not do.
///
/// So the fallback stays and the silence goes. Before this, a typo'd `--theme`
/// or a stale `$TASQX_THEME` rendered nord with no hint, which reads as the
/// flag being ignored rather than the name being wrong.
///
/// **A hand-edited `config.toml` is the third case, and it warns too.** It
/// persists like `config set`, but refusing to start would lock the user out of
/// the one tool that can fix the file — the D28 inversion, one config layer
/// over. It was left silent on the theory that `tasqx config` would report it;
/// `tasqx config` was in fact reporting the ignored name as though it were in
/// effect, so nothing in the tool said the name had been dropped. Warning on
/// every command is the point rather than the cost: a persisted bad name is
/// wrong on every run, and stderr keeps stdout scriptable.
///
/// The message, or `None` when there is nothing to say.
///
/// Split from the printing so it is testable at all: the emitting version can
/// only be observed through process-global stderr, and a first version of this
/// was pinned by a test that checked `validate_setting` and that `build_ctx`
/// did not panic — so disabling the warning outright left the suite green.
/// `key` is the setting being resolved, NOT a constant. Hard-coding
/// `"theme.name"` here meant every OTHER setting was validated as a theme name,
/// so a boolean `enabled = true` failed that check and was silently replaced by its
/// default — the caller's value dropped, and `config get` reporting `default`.
/// `validate_setting` answers `Ok` for a key with no closed value set, so
/// passing the real key is also what keeps this correct as settings are added.
pub(crate) fn unknown_theme_warning(key: &str, name: &str, source: &str) -> Option<String> {
    validate_setting(key, name).err().map(|_| {
        format!("warning: unknown theme {name:?} from {source}; using the default (try `tasqx theme list`)")
    })
}

/// One setting's value **as it will actually be used**, the layer that supplied
/// it, and the complaint if a layer's value had to be discarded.
///
/// This is the one place the difference between "what a layer said" and "what
/// the tool will do" is resolved, and every reader goes through it — `build_ctx`
/// on the render path, and `config get`/`config list`/`config edit` through
/// `setting_value`. Before it, `config::resolve` was the answer for both, and it
/// only knows precedence: a `config.toml` naming a theme that does not exist was
/// dropped by `theme::load` on the way to the renderer while `config get`
/// happily reported the dropped name. One question, two surfaces, two answers —
/// and the one the user could read was the wrong one.
///
/// **Walks the D9 chain one layer at a time (#197).** The first version called
/// `config::resolve` once — which only knows precedence, not validity — and
/// discarded straight to the default the moment THAT single winning layer
/// failed validation. So `--theme gruvbx` with `gruvbox` sitting right there in
/// `config.toml` reported `nord`/`Source::Default`: a value the user had typed
/// AND persisted, thrown away because a *different, higher* layer had a typo in
/// it. D9's own promise is a chain, and the one thing a chain must get right is
/// what happens when a link misses — it hands off to the next link, not to the
/// ground. The fallback is `s.default` with `Source::Default` only once EVERY
/// layer has been tried and failed: that IS where the value comes from at that
/// point, and crediting `config.toml` for a value it did not supply would be
/// the same lie one field over.
pub(crate) fn effective_setting(
    s: &config::Setting,
    flag: Option<&str>,
    file: Option<&str>,
) -> (String, config::Source, Option<String>) {
    fn pick(v: Option<&str>) -> Option<String> {
        v.map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    }
    // The env layer is read here, not passed in, for the same reason
    // `config::resolve` reads it internally: a caller cannot forget it.
    let env = s.env.and_then(|e| std::env::var(e).ok());
    let candidates = [
        (pick(flag), config::Source::Flag),
        (pick(env.as_deref()), config::Source::Env),
        (pick(file), config::Source::File),
    ];

    // The highest-precedence layer that supplied a value tasqx could not use —
    // named in the eventual warning regardless of which lower layer rescues
    // it, or of "the default" when none does. Only the first is kept: one
    // warning line per invocation, same as before this walked more than one
    // layer.
    let mut rejected: Option<(String, config::Source)> = None;
    for (value, source) in candidates {
        let Some(value) = value else { continue };
        if validate_setting(s.key, &value).is_ok() {
            let warning = rejected.map(|(name, rej_source)| {
                format!(
                    "warning: unknown theme {name:?} from {}; using {} instead (try `tasqx theme list`)",
                    rej_source.label(s),
                    source.label(s)
                )
            });
            return (value, source, warning);
        }
        rejected.get_or_insert((value, source));
    }

    // Nothing validated: `unknown_theme_warning`'s own wording is exactly this
    // case's message, so build it from the same function rather than a second
    // copy of the sentence.
    let warning = rejected.map(|(name, source)| {
        unknown_theme_warning(s.key, &name, &source.label(s)).expect("already known invalid")
    });
    (s.default.to_string(), config::Source::Default, warning)
}

/// The complaints `config.toml` earns before anything reads a single setting
/// out of it: it does not parse at all, or a `[section] key` names no
/// registered setting (#192).
///
/// Split from the printing exactly like `unknown_theme_warning` is: the
/// emitting version can only be observed through process-global stderr. Two
/// distinct classes, both silent until now: `config::read_table_strict`
/// already existed for `tasqx config`'s OWN reads (`file_value`), but nothing
/// called it from the render path, so every OTHER verb read through the silent
/// `toml_value` and never learned the file failed to parse at all. An
/// unknown key is a different failure mode again — `coerce` only rejects a
/// value of the wrong TYPE, so a key nothing declares is simply never looked
/// up, and even `config list` (which reads strictly) had nothing to say about
/// it.
#[cfg(test)]
pub(crate) fn config_file_warnings_in(dir: &std::path::Path) -> Vec<String> {
    config_file_warnings(&config::ConfigFile::at(dir))
}

/// [`config_file_warnings_in`] over a file already in hand, so `build_ctx`
/// reads it once for the warnings and the settings alike (D274).
pub(crate) fn config_file_warnings(file: &config::ConfigFile) -> Vec<String> {
    match file.document() {
        Err(e) => vec![e.message],
        Ok(None) => Vec::new(),
        Ok(Some(doc)) => {
            let mut unknown: Vec<(&str, &str)> = doc
                .iter()
                .filter_map(|(section, item)| item.as_table_like().map(|t| (section, t)))
                .flat_map(|(section, inner)| inner.iter().map(move |(key, _)| (section, key)))
                .filter(|(section, key)| config::find(&format!("{section}.{key}")).is_none())
                .collect();
            // Sorted, as the `toml::Table` this was read through before #737
            // iterated: a warning's place must not depend on where in the file
            // the stray key sits.
            unknown.sort_unstable();
            unknown
                .into_iter()
                .map(|(section, key)| unknown_key(&format!("{section}.{key}")).message)
                .collect()
        }
    }
}

/// Warn once, on stderr, about whatever [`config_file_warnings_in`] finds in
/// the user's real `config.toml`.
///
/// Called from `build_ctx`, which already runs before every command (see its
/// own doc comment) — the same "once per process, every verb" treatment the
/// theme-resolution warning gets a few lines below it. Before this, an
/// unclosed `[theme` was reported nowhere but `config get`/`config list`, so
/// `list`, `next` and `add` exited 0 with the config quietly reverted to every
/// default and nothing on stderr to say so.
pub(crate) fn warn_about_config_file(file: &config::ConfigFile) {
    for msg in config_file_warnings(file) {
        eprintln!("warning: {msg}");
    }
}
