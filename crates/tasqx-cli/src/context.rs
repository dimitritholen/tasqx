//! The render context every command draws with: the active theme, the terminal's
//! capabilities and the time format.

use crate::config_cmd::{
    config_detail_time_format_in, effective_setting, themes_dir, warn_about_config_file,
};
use crate::theme::{Caps, Ctx};
use crate::{config, theme};

pub(crate) fn build_ctx(flag: Option<&str>) -> Ctx {
    build_ctx_in(&config::ConfigFile::user(), flag)
}

/// [`build_ctx`] over one `config.toml`, which it reads once for the file
/// warnings, the theme name and the time format together (D274).
fn build_ctx_in(file: &config::ConfigFile, flag: Option<&str>) -> Ctx {
    // Loud about the FILE ITSELF (#192) before anything reads a setting out of
    // it — a parse error or an unknown key means every value below is either
    // the default or a stale idea of what the file said.
    warn_about_config_file(file);
    // One chain for every setting (config::resolve), rather than a per-setting
    // fold. The env layer is read inside the resolver so a caller cannot forget it.
    let s = config::find("theme.name").expect("theme.name is a registered setting");
    let (name, _, warning) = effective_setting(s, flag, file.value(s).as_deref());
    // Every layer, not just the ones typed for THIS run. The older rule warned
    // for `--theme`/`$TASQX_THEME` only and left a hand-edited `config.toml` to
    // `tasqx config` — but `config` was reporting the file's value as though it
    // were in effect, so nothing anywhere said the name had been dropped. A
    // persisted unknown theme is the loudest case, not the quietest: it is wrong
    // on every run until someone is told. Warning here rather than in
    // `setting_value` keeps it to exactly one line per invocation, since
    // `build_ctx` runs before every command including `config` itself.
    if let Some(msg) = warning {
        eprintln!("{msg}");
    }
    let dir = themes_dir();
    // `load_reporting`, not `load` (#193, completing D46): a theme FILE that
    // fails to load must warn the same way an unknown theme NAME already does
    // a few lines up — before this, `--theme broken`/`$TASQX_THEME=broken`
    // silently rendered the fallback with nothing on stderr, unlike a typo'd
    // name. It still never refuses: a broken theme must not block a task
    // capture, so `Merged`'s dropped-piece warnings and a `Rejected` message
    // are both just printed and rendering continues on the fallback theme.
    let loaded = theme::load_reporting(&name, dir.as_deref());
    for msg in loaded.file.messages() {
        eprintln!("warning: {msg}");
    }
    Ctx::new(loaded.theme, Caps::detect())
        .with_cols(theme::detect_cols())
        .with_time_format(config_detail_time_format_in(file))
}

#[cfg(test)]
mod tests;
