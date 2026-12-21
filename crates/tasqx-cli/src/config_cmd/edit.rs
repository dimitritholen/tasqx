//! `tasqx config edit`: the screen's rows, its theme and its saves.

use serde_json::{json, Value};
use tasqx_core::ApiError;

use crate::backend::Backend;
use crate::config_cmd::settings_loop::settings_loop;
use crate::config_cmd::sync_section::sync_info;
use crate::config_cmd::themes::user_theme_names;
use crate::config_cmd::values::{
    setting_flag_value, settings_rows, store_value, theme_pointer, validate_setting,
};
use crate::theme::Ctx;
use crate::{config, theme, tui, CmdOutcome};

/// `tasqx config edit` — the interactive settings screen (D26).
///
/// The three pieces this function owns are the three the state machine must not:
/// the TTY gate, the row snapshot (which reads the store and `config.toml`), and
/// the writes. Everything between them is `tui::settings`.
pub(crate) fn run_config_edit(be: &mut Backend, ctx: &Ctx, theme_flag: Option<&str>) -> CmdOutcome {
    // Refuse before a single escape byte is written. Piped, redirected or dumb
    // stdout gets a message on stderr and exit 2, not an alt screen it cannot
    // clear and a command that looks hung.
    if !tui::is_interactive(&ctx.caps) {
        return Err(ApiError::bad_request(
            "`tasqx config edit` needs an interactive terminal (stdout is piped, redirected, \
             or TERM=dumb). Use `tasqx config list` and `tasqx config set <key> <value>`.",
        ));
    }

    // The picker's candidate list. The registry says a setting HAS a closed set
    // and where it comes from; resolving it to values is this layer's job,
    // because it is a filesystem question the state machine must stay free of.
    let mut themes: Vec<String> = theme::BUILTINS.iter().map(|t| t.to_string()).collect();
    for name in user_theme_names() {
        if !themes.contains(&name) {
            themes.push(name);
        }
    }

    let rows = settings_rows(&mut |k| store_value(be, k), &themes, theme_flag)?;

    let sync = sync_info(be);
    let mut app = tui::settings::App::new(rows, sync);
    let caps = ctx.caps;
    let saved = tui::with_terminal(|term| {
        // A paste as one event, so its line breaks and tabs are never keys.
        // Not on Windows, whose console has no such event to give; there
        // `settings_loop` tells a paste by its speed. Left with the screen
        // (`tui::write_restore`).
        #[cfg(not(windows))]
        ratatui::crossterm::execute!(
            std::io::stdout(),
            ratatui::crossterm::event::EnableBracketedPaste
        )?;
        settings_loop(
            term,
            &mut tui::Crossterm,
            &mut app,
            caps,
            theme_flag,
            be,
            ctx,
        )
    })
    .map_err(|e| ApiError::internal(format!("terminal error: {e}")))?;

    // Printed after the alt screen is gone, so the user's scrollback keeps a
    // record of what the session changed — an interactive screen that leaves no
    // trace is impossible to audit afterwards.
    let text = saved_summary(&saved);
    let changed: Vec<Value> = saved
        .iter()
        .map(|(k, v)| json!({ "key": k, "value": v }))
        .collect();
    Ok((json!({ "changed": changed }), text))
}

/// The scrollback record `config edit` leaves behind after the alt screen is
/// gone — an interactive screen that leaves no trace is impossible to audit
/// afterwards.
///
/// Extracted from `run_config_edit` so the theme pointer on this path is
/// reachable from a test at all: the rest of that function needs a real
/// terminal, so the summary was the one piece of it no test could ever see.
pub(crate) fn saved_summary(saved: &[(String, String)]) -> String {
    if saved.is_empty() {
        return "no changes\n".to_string();
    }
    let mut out = String::new();
    for (k, v) in saved {
        out.push_str(&format!("{k} = {v}\n"));
        if let Some(p) = theme_pointer(k) {
            out.push_str(&format!("{p}\n"));
        }
    }
    out
}

/// One screen row for one registered setting.
///
/// Extracted from `run_config_edit`'s snapshot loop so the mapping is reachable
/// from a test. It was inline, and dropping `Home::Store` settings from that
/// loop — so `default_project` silently never reached the screen — left the
/// whole suite green: every TUI test built its rows by hand, so none of them
/// exercised the code that decides which settings a user actually sees.
pub(crate) fn build_row(
    s: &'static config::Setting,
    value: String,
    source: String,
    themes: &[String],
) -> tui::settings::Row {
    tui::settings::Row {
        setting: s,
        value,
        source,
        choices: match s.choices {
            config::Choices::Themes => themes.to_vec(),
            config::Choices::Free => Vec::new(),
            config::Choices::OneOf(values) => values.iter().map(|v| (*v).to_string()).collect(),
            // No candidates, so `begin_edit` falls to its existing "no inline
            // editor — use `tasqx config set`" branch, and the row is still
            // listed with its value and source.
            //
            // Deliberately NOT an ordered multi-select. That would be a fourth
            // interaction mode in a screen D26 kept to two, to save one
            // `tasqx config set dashboard.panels now,next,due` — and the panel
            // order is already discoverable on the dashboard itself, where the
            // numbers are drawn into the panel headings. The write path
            // validates the list either way, which is where a typo actually
            // needs catching.
            config::Choices::ManyOf(_) => Vec::new(),
        },
    }
}

/// The theme name the NEXT frame must be painted in.
///
/// Named and extracted because the live preview is the only reason this screen
/// exists, and nothing proved the loop re-derived it. Hoisting `theme::load`
/// out of the loop body — resolving once instead of per frame, which kills the
/// preview outright — left all 362 tests green: the render test passed a theme
/// in directly, so it proved `render` honours what it is given and nothing
/// about where that came from.
pub(crate) fn frame_theme_name(app: &tui::settings::App, theme_flag: Option<&str>) -> String {
    // A `--theme` flag outranks everything, including a preview: the user asked
    // for that theme for this invocation, and previewing another would be the
    // screen disagreeing with the terminal it is drawn in.
    if let Some(f) = theme_flag.map(str::trim).filter(|f| !f.is_empty()) {
        return f.to_string();
    }
    app.preview_theme()
        .unwrap_or(theme::DEFAULT_THEME)
        .to_string()
}

/// What reading a user's theme file gave: its text, or why there is none.
type ThemeText = Result<String, std::io::ErrorKind>;

/// A theme as loaded for a frame: its name, what its user file read as (`None`
/// without a themes directory), and the theme with what loading it had to say.
pub(crate) type FrameTheme = (String, Option<ThemeText>, theme::Loaded);

/// The theme a frame is painted in, resolved again only when the name or the
/// user's `<name>.toml` changes (#36): `theme::load` reads and parses that
/// file, and the loop used to call it on every frame, every key and every
/// resize, for a theme that had not moved. The name is still re-derived per
/// frame by [`frame_theme_name`], so the preview follows the cursor.
///
/// The key holds the file's bytes, not its name alone: keyed on the name, a
/// user editing, creating or deleting the file with the screen open never saw
/// the preview change. Bytes rather than a modification time, because some
/// filesystems keep that to the second and a quick rewrite would keep it.
/// Reading one small file per event is cheap; the parse is what is skipped.
/// The file is read once, and `load` parses that same read: a second read
/// could see a later write than the one the key was taken from.
pub(crate) fn frame_theme<'a>(
    loaded: &'a mut Option<FrameTheme>,
    name: &str,
    dir: Option<&std::path::Path>,
    load: impl FnOnce(&str, Option<&theme::ThemeFile>) -> theme::Loaded,
) -> &'a theme::Loaded {
    let file = theme::read_theme_file(name, dir);
    let text = file
        .as_ref()
        .map(|f| f.read.as_ref().cloned().map_err(|e| e.kind()));
    if loaded
        .as_ref()
        .is_none_or(|(have, seen, _)| have != name || *seen != text)
    {
        let theme = load(name, file.as_ref());
        *loaded = Some((name.to_string(), text, theme));
    }
    &loaded.as_ref().expect("filled above").2
}

/// Apply one `Save` action: validate, write, re-resolve, record.
///
/// `write` is injected so a test can observe that the write actually happens.
/// Inline, this whole path could be replaced with a validate-only no-op — so
/// `config edit` changed nothing on disk — with the suite staying green at
/// 362/362. The state machine was thoroughly covered; the twelve lines that
/// turn its decision into a file were not covered at all.
pub(crate) fn apply_save(
    app: &mut tui::settings::App,
    key: &'static str,
    value: &str,
    theme_flag: Option<&str>,
    saved: &mut Vec<(String, String)>,
    mut write: impl FnMut(&'static config::Setting, &str) -> Result<(), ApiError>,
) {
    let s = config::find(key).expect("the screen only names registered settings");
    // The same validator `config set` uses. The picker can only offer valid
    // values today, but a validator applied on one write path and not the other
    // is how `theme set` and `config set` diverged once already.
    match validate_setting(key, value).and_then(|()| write(s, value)) {
        Ok(()) => {
            // Re-resolve rather than assume: a `$TASQX_THEME` or a `--theme`
            // flag still outranks the file we just wrote, and the screen has to
            // say so instead of reporting a change the user's next command will
            // not show.
            let flag = setting_flag_value(s, theme_flag);
            let (v, src) = config::resolve(s, flag, config::toml_value(None, s).as_deref());
            app.refresh(key, v, src.label(s));
            saved.retain(|(k, _)| k != key);
            saved.push((key.to_string(), value.to_string()));
        }
        Err(e) => app.report_error(e.message),
    }
}
