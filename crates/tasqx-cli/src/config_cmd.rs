//! Settings as a surface: `tasqx config`/`theme` and the interactive settings
//! screen's driver, plus the typed readers (`config_*`) the daemon and the
//! dashboard consult. The resolution rules themselves live in `config` (the
//! registry) — this module is the CLI's client of them, split out of lib.rs
//! along the seam the registry-bypass fixes had just cleaned.

use std::path::PathBuf;
use std::time::Duration;

use serde_json::{json, Value};
use tasqx_core::markdown::TimeFormat;
use tasqx_core::{remote, ApiError, ErrorCode};

use crate::backend::{db_path, store_location, Backend, BYPASSED};
use crate::command::{ConfigAction, ThemeAction};
use crate::theme::{Caps, Ctx};
use crate::{columns, config, render, sync, theme, tui, CmdOutcome, StoreLookup};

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

/// The stems of `themes/*.toml`, sorted. A missing directory is an empty list —
/// built-ins need no files.
///
/// Extracted from `theme list` when `config edit` needed the same list for its
/// picker. Two copies would have let the printed list and the interactive one
/// disagree about which themes exist, and only the interactive one can act on
/// the answer.
pub(crate) fn user_theme_names() -> Vec<String> {
    let Some(dir) = themes_dir() else {
        return Vec::new();
    };
    let mut user: Vec<String> = std::fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            if p.extension().and_then(|x| x.to_str()) == Some("toml") {
                p.file_stem().and_then(|x| x.to_str()).map(str::to_string)
            } else {
                None
            }
        })
        .collect();
    user.sort();
    user
}

/// The user's `themes/` directory: `$TASQX_CONFIG_DIR/themes` or the platform
/// config dir. Missing dir is fine — built-ins need no files.
pub(crate) fn themes_dir() -> Option<PathBuf> {
    if let Ok(d) = std::env::var("TASQX_CONFIG_DIR") {
        if !d.is_empty() {
            return Some(PathBuf::from(d).join("themes"));
        }
    }
    directories::ProjectDirs::from("dev", "tasqx", "tasqx")
        .map(|dirs| dirs.config_dir().join("themes"))
}

/// Whether a `Kind::Bool` opt-in setting — `tokens.enabled` (#17),
/// `otlp.enabled` (#18) — is on.
///
/// Both are opt-in, so every failure mode — no config dir, no file,
/// malformed TOML, wrong type — lands on off, and a fresh install neither
/// parses AI tool transcripts nor opens a local telemetry port until the user
/// asks.
pub(crate) fn config_is_enabled(key: &str) -> bool {
    let s = config::find(key).unwrap_or_else(|| panic!("{key} is a registered setting"));
    let (v, _) = config::resolve(s, None, config::toml_value(None, s).as_deref());
    v == "true"
}

/// Read `[detail] time_format` from `config.toml`.
///
/// Falls back to `Both` on every failure — no config dir, no file, malformed
/// TOML, or a value the registry would have refused had it come through
/// `config set` — matching how [`config_is_enabled`] treats its own failure
/// modes. A hand-edited `config.toml` is the one path that reaches the writer's
/// validation, so this side must not trust what it reads.
pub(crate) fn config_detail_time_format() -> TimeFormat {
    config_detail_time_format_in(&config::ConfigFile::user())
}

/// [`config_detail_time_format`] out of a file already in hand.
pub(crate) fn config_detail_time_format_in(file: &config::ConfigFile) -> TimeFormat {
    let s = config::find("detail.time_format").expect("detail.time_format is a registered setting");
    let (v, _) = config::resolve(s, None, file.value(s).as_deref());
    match v.as_str() {
        "iso" => TimeFormat::Iso,
        "relative" => TimeFormat::Relative,
        _ => TimeFormat::Both,
    }
}

/// Read `[mcp] add_status` from `config.toml` (D238): the status a
/// `tasqx_add_task` that names none is filed under. Falls back to `pending` on
/// any failure, as [`config_detail_time_format`] does.
pub(crate) fn config_mcp_add_status() -> String {
    let s = config::find("mcp.add_status").expect("mcp.add_status is a registered setting");
    let (v, _) = config::resolve(s, None, config::toml_value(None, s).as_deref());
    if v == tasqx_core::types::Status::Triage.as_str() {
        v
    } else {
        "pending".to_string()
    }
}

/// Read `[otlp] port` from `config.toml` (#18), falling back to the registered
/// default (4318). The registry already validated the range, so a parse failure
/// here can only be the default, which is a valid `u16`.
pub(crate) fn config_otlp_port() -> u16 {
    let s = config::find("otlp.port").expect("otlp.port is a registered setting");
    let (v, _) = config::resolve(s, None, config::toml_value(None, s).as_deref());
    v.parse::<u16>().unwrap_or_else(|_| {
        s.default
            .parse()
            .expect("the registered default is a valid port")
    })
}

/// `[board] port`, with `--port` over it: the port `tasqx board` binds, `0`
/// meaning a free one.
pub(crate) fn config_board_port(flag: Option<u16>) -> u16 {
    let s = config::find("board.port").expect("board.port is a registered setting");
    let flag = flag.map(|p| p.to_string());
    let (v, _) = config::resolve(s, flag.as_deref(), config::toml_value(None, s).as_deref());
    v.parse::<u16>().unwrap_or(0)
}

/// Read `[daemon] idle_timeout` from `config.toml` (D5): how long the daemon
/// may sit with no clients and no work before it exits by itself.
///
/// Off unless the user asked for it, and every failure mode lands on off — the
/// same direction [`config_is_enabled`] falls
/// in, for a sharper reason: the surprise here is not a missing toast but a
/// background process that vanishes mid-session, and nothing in a daemon's
/// output would explain it after the fact.
pub(crate) fn config_daemon_idle_timeout() -> Option<Duration> {
    let s =
        config::find("daemon.idle_timeout").expect("daemon.idle_timeout is a registered setting");
    let (v, _) = config::resolve(s, None, config::toml_value(None, s).as_deref());
    idle_timeout_from_minutes(&v)
}

/// The registry's minutes string as the daemon's `Option<Duration>`.
///
/// Split out of [`config_daemon_idle_timeout`] because it is the whole of the
/// decision and the only part testable without a config directory: `0` and
/// anything unparseable are both "never exit". Unparseable is reachable — the
/// writer's range check only covers `config set`, and a hand-edited
/// `idle_timeout = "soon"` reaches here as the default string either way.
pub(crate) fn idle_timeout_from_minutes(value: &str) -> Option<Duration> {
    let minutes = value.trim().parse::<u64>().ok()?;
    (minutes > 0).then(|| Duration::from_secs(minutes * 60))
}

/// `tasqx theme list|show|set`.
///
/// Every arm returns the facts alongside the rendering rather than printing:
/// the theme list, the resolved role→colour map, and the write receipt are all
/// things a script has a real use for — picking a theme from a menu, driving a
/// terminal's own palette from tasqx's, confirming where the value landed.
pub(crate) fn run_theme(ctx: &Ctx, action: &ThemeAction) -> CmdOutcome {
    match action {
        ThemeAction::List => theme_list(ctx),
        ThemeAction::Show { name } => theme_show(ctx, name.as_deref()),
        // Delegated, not reimplemented. `theme set X` and `config set theme.name X`
        // are two spellings of ONE write, and spelling them twice is exactly how
        // they came to disagree: validation lived in one and not the other, and
        // then `--json` landed on one and not the other. One function, one shape,
        // by construction rather than by two developers remembering.
        ThemeAction::Set { name } => set_setting("theme.name", name),
    }
}

fn theme_list(ctx: &Ctx) -> CmdOutcome {
    use crate::columns::{self, Column};
    use render::CurrentRail;

    struct Row {
        name: String,
        user: bool,
        broken: bool,
    }
    let mut rows: Vec<Row> = theme::BUILTINS
        .iter()
        .map(|name| Row {
            name: (*name).to_string(),
            user: false,
            broken: false,
        })
        .collect();
    let mut user_block = Value::Null;
    let dir = themes_dir();
    if let Some(dir) = &dir {
        let user = user_theme_names();
        if !user.is_empty() {
            // Load-and-validate each file rather than merely listing
            // its stem (#193, completing D46): a `.toml` that cannot
            // be parsed used to be offered exactly like a working
            // theme, and the first place a theme author would learn
            // otherwise was `theme show` or `--theme`, both of which
            // silently substituted a different theme under the broken
            // name.
            let mut broken = Vec::new();
            for name in &user {
                let bad = theme::load_reporting(name, Some(dir))
                    .file
                    .rejection()
                    .is_some();
                if bad {
                    broken.push(name.clone());
                }
                rows.push(Row {
                    name: name.clone(),
                    user: true,
                    broken: bad,
                });
            }
            user_block = json!({ "dir": dir.to_string_lossy(), "names": user, "broken": broken });
        }
    }

    // A table since #346, on the house style's terms: the active theme
    // is marked in the rail (rule 4) rather than by nine cells of
    // `← active`, the header is a `table.label` rather than a
    // `Built-in themes` painted as a title (rule 12), and FROM and
    // STATUS are drawn only when some row has something to put in
    // them (D51). The directory user themes come from is said once,
    // under the table, rather than on every row that came from it.
    // The LAST row of that name that loads: a user file named like a
    // built-in is the one `theme::load` uses, and user rows come after
    // the built-ins.
    let active = rows
        .iter()
        .rposition(|r| r.name == ctx.theme.name && !r.broken);
    let rail = CurrentRail::over([active.is_some()]);
    let any_user = rows.iter().any(|r| r.user);
    let any_broken = rows.iter().any(|r| r.broken);
    let name_w = rows
        .iter()
        .map(|r| render::width(&r.name))
        .max()
        .unwrap_or(0)
        .max(render::width("THEME"));
    let from_w = if any_user {
        render::width("built-in")
    } else {
        0
    };
    let status_w = if any_broken {
        render::width("parse error")
    } else {
        0
    };
    let w = columns::fit(
        &[
            Column::shrinks(name_w, name_w.min(12)),
            Column::drops(from_w, from_w),
            Column::drops(status_w, status_w),
        ],
        ctx.cols.saturating_sub(rail.width()),
    );
    let line = |cells: [(Option<&str>, &str); 3]| render::row_cells(ctx, &w, &cells);
    let mut text = format!(
        "{}{}\n",
        rail.cell(ctx, false),
        ctx.paint(
            "table.label",
            &line([(None, "THEME"), (None, "FROM"), (None, "STATUS")])
        )
    );
    for (i, r) in rows.iter().enumerate() {
        text.push_str(&rail.cell(ctx, active == Some(i)));
        text.push_str(&line([
            (None, &r.name),
            (Some("muted"), if r.user { "user" } else { "built-in" }),
            (Some("danger"), if r.broken { "parse error" } else { "" }),
        ]));
        text.push('\n');
    }
    if let (true, Some(dir)) = (any_user, &dir) {
        text.push('\n');
        // A path is ONE word to the wrapper, and the wrapper never cuts
        // a word — by contract, so that a long name keeps its meaning
        // rather than being sliced mid-token. The path therefore took a
        // line of its own and ran past the terminal whenever the config
        // dir was deeper than the screen is wide, which is the DEFAULT
        // on both Windows (`C:\Users\…\AppData\Local\…`) and macOS
        // (`/var/folders/…`): the one wrap D120 fits every table to
        // avoid. Cut from the FRONT, because the front is what every
        // path on the machine has in common (`/home/<me>/.config`,
        // `C:\Users\<me>\AppData\Roaming`) while the tail carries the
        // config dir's own name — WHICH store's themes these are. Note
        // that the leaf alone would not do it: that is `themes` for
        // every user alive, and it is the parent directly above it that
        // tells one of these apart from another. `--json` still carries
        // the whole path under `user.dir`.
        let from = render::tail_fit(&dir.to_string_lossy(), ctx.cols, ctx.caps.unicode);
        text.push_str(&render::prose(
            ctx,
            Some("muted"),
            &format!("user themes are read from {from}"),
            "",
        ));
    }
    Ok((
        json!({ "active": ctx.theme.name, "builtin": theme::BUILTINS, "user": user_block }),
        text,
    ))
}

fn theme_show(ctx: &Ctx, name: Option<&str>) -> CmdOutcome {
    // Preview the requested theme (or the active one) at current caps.
    let preview = theme_preview(ctx, name)?;
    use crate::columns::{self, Column};
    let mut text = String::new();
    text.push_str(&format!(
        "{}\n\n",
        preview.paint("header", &format!("Theme: {}", preview.theme.name))
    ));
    // One row per role, since #346: the role's name at the terminal's
    // own colour, a sample painted in the role, the colour, and the
    // emphasis in words. It printed `████ sample text` seventeen
    // times, and under NO_COLOR and in `mono` every one of those was
    // the same grey bar, so the preview said nothing on exactly the
    // terminals where a theme author most needs to know what a role
    // does. The hex and the words say it on every terminal. The name
    // stays unpainted because painting it in its role made the faint
    // roles (`muted`, `card.frame`) the hardest rows to read (rule 1).
    //
    // Fitted by `columns::fit` like every table (rule 2). Only STYLE
    // can go: the name, the sample and the colour are the preview.
    //
    // The resolved role→colour map is built from the SAME `role_names`
    // walk that prints the rows, so the two views of one theme cannot
    // come to differ about which roles it defines.
    const SAMPLE: &str = "sample";
    const HEX: usize = 7;
    let names = preview.theme.role_names();
    let emphasis = |st: &theme::Style| {
        [
            (st.bold, "bold"),
            (st.dim, "dim"),
            (st.underline, "underline"),
        ]
        .iter()
        .filter(|(on, _)| *on)
        .map(|(_, word)| *word)
        .collect::<Vec<_>>()
        .join(" ")
    };
    let role_w = names
        .iter()
        .map(|r| render::width(r))
        .chain([render::width("urgency.ramp"), render::width("ROLE")])
        .max()
        .unwrap_or(0);
    let style_w = names
        .iter()
        .map(|r| render::width(&emphasis(&preview.theme.role(r))))
        .chain([render::width("STYLE")])
        .max()
        .unwrap_or(0);
    // A role that paints a background names the pair, `fg on bg`, so a
    // piped preview, whose sample cannot show the ground, still says it
    // (D301).
    let colour = |st: &theme::Style| match (st.fg, st.bg) {
        (fg, Some(bg)) => format!(
            "{} on {}",
            fg.map_or_else(|| "-".to_string(), |c| c.hex()),
            bg.hex()
        ),
        (Some(fg), None) => fg.hex(),
        (None, None) => "-".to_string(),
    };
    // A column no row fills is not drawn (D51, one screen over): in
    // `mono` no role has a colour, and COLOUR was seventeen rows of
    // `-` where the emphasis beside it is the whole preview.
    let hex_w = if names.iter().any(|r| {
        let st = preview.theme.role(r);
        st.fg.is_some() || st.bg.is_some()
    }) {
        names
            .iter()
            .map(|r| render::width(&colour(&preview.theme.role(r))))
            .chain([HEX, render::width("COLOUR")])
            .max()
            .unwrap_or(HEX)
    } else {
        0
    };
    let w = columns::fit(
        &[
            Column::fixed(role_w),
            Column::fixed(render::width(SAMPLE)),
            Column::fixed(hex_w),
            Column::drops(style_w, style_w),
        ],
        preview.cols,
    );
    let line = |cells: [(Option<&str>, &str); 4]| render::row_cells(&preview, &w, &cells);
    text.push_str(&preview.paint(
        "table.label",
        &line([
            (None, "ROLE"),
            (None, "SAMPLE"),
            (None, "COLOUR"),
            (None, "STYLE"),
        ]),
    ));
    text.push('\n');
    let mut roles = serde_json::Map::new();
    for role in names {
        let st = preview.theme.role(&role);
        let colour = colour(&st);
        text.push_str(&line([
            (None, &role),
            (Some(&role), SAMPLE),
            (Some("muted"), &colour),
            (Some("muted"), &emphasis(&st)),
        ]));
        text.push('\n');
        roles.insert(
            role.clone(),
            json!({
                "fg": st.fg.map(|c| c.hex()),
                "bg": st.bg.map(|c| c.hex()),
                "bold": st.bold, "dim": st.dim, "underline": st.underline,
            }),
        );
    }
    theme_ramp_line(&preview, w[0], &mut text);
    Ok((
        json!({
            "name": preview.theme.name,
            "roles": Value::Object(roles),
            "ramp": preview.theme.ramp().iter().map(|c| c.hex()).collect::<Vec<_>>(),
        }),
        text,
    ))
}

fn theme_preview(ctx: &Ctx, name: Option<&str>) -> Result<Ctx, ApiError> {
    Ok(match name {
        Some(n) => {
            let resolved = theme::resolve_name(None, None, Some(n));
            // `theme::load` falls back to the default for a name it does
            // not know. That is right on the render path — a bad theme
            // must never fail a task capture — and wrong here, where
            // showing the user a theme they did not ask for is the whole
            // failure: a typo'd `gruvbux` printed nord and exited 0, and
            // nothing distinguished it from a theme that looks like nord.
            // Validated AFTER resolving so a blank argument still means
            // "the default", and through the shared validator so this
            // cannot drift from `theme set` and `config set` the way an
            // inline copy already did once.
            validate_setting("theme.name", &resolved)?;
            // `validate_setting` only checks that a `themes/<name>.toml`
            // EXISTS, not that it loads — so a broken file passed this
            // gate and `theme::load` silently substituted the fallback
            // theme, still labelled `Theme: nord` (#193, completing
            // D46's "`theme show` treats it as fatal"). `load_reporting`
            // is what actually knows the difference; refuse the same way
            // an unknown NAME is refused three lines up, rather than
            // printing another theme's data under the name that was
            // asked for.
            let loaded = theme::load_reporting(&resolved, themes_dir().as_deref());
            if let Some(reason) = loaded.file.rejection() {
                return Err(ApiError::bad_request(format!(
                    "theme {resolved:?} could not be loaded: {reason}"
                )));
            }
            Ctx::new(loaded.theme, ctx.caps).with_cols(ctx.cols)
        }
        None => Ctx::new(ctx.theme.clone(), ctx.caps).with_cols(ctx.cols),
    })
}

fn theme_ramp_line(preview: &Ctx, label_w: usize, text: &mut String) {
    // The urgency ramp as the table reads it: each band labelled with
    // the urgency it starts at (D119), from the SAMPLE column on. A
    // strip of blended samples previewed a gradient no screen draws.
    // `mono` has no anchors and still has two bands, plain and bold.
    let bands = preview.theme.ramp().len().max(2);
    let starts: Vec<(f64, String)> = (0..bands)
        .map(|i| {
            let t = i as f64 / (bands - 1) as f64;
            (t, format!("{:.0}", t * tasqx_core::urgency::DUE_WEIGHT))
        })
        .collect();
    // A swatch only where the terminal draws the band's hue. Under
    // NO_COLOR and in `mono` the three swatches were identical grey
    // blocks; there the band starts carry the emphasis each band
    // keeps (bold on top, D119(d)), which is what the gauge shows.
    // Rule 6: where no glyph degrades honestly, draw nothing.
    let hued = preview.caps.depth != theme::ColorDepth::None
        && starts
            .iter()
            .any(|(t, _)| preview.theme.ramp_style(*t).fg.is_some());
    // Block glyphs are Unicode; degrade the swatch to ASCII on the
    // legacy path so `theme show | cat` never emits mojibake.
    let swatch = if preview.caps.unicode { "█" } else { "#" }.repeat(3);
    let strip: Vec<(usize, String)> = starts
        .iter()
        .map(|(t, from)| {
            let band = preview.theme.ramp_style(*t);
            if hued {
                (
                    render::width(&swatch) + 1 + render::width(from),
                    format!(
                        "{} {}",
                        band.paint(&swatch, &preview.caps),
                        preview.paint("muted", from),
                    ),
                )
            } else {
                (render::width(from), band.paint(from, &preview.caps))
            }
        })
        .collect();
    let head = format!(
        "{}{}",
        render::cell(preview, None, "urgency.ramp", label_w),
        " ".repeat(columns::GAP)
    );
    // Measured unpainted: the escapes are not cells.
    let strip_w = strip.iter().map(|(cells, _)| cells).sum::<usize>() + 2 * (strip.len() - 1);
    let strip = strip
        .into_iter()
        .map(|(_, painted)| painted)
        .collect::<Vec<_>>()
        .join("  ");
    // The note explains the preview and is not part of it, so it is
    // the thing dropped when the line would otherwise wrap (rule 9).
    let note = format!(
        "({:.0} = as urgent as overdue)",
        tasqx_core::urgency::DUE_WEIGHT
    );
    let fits = render::width(&head) + strip_w + 2 + render::width(&note) <= preview.cols;
    text.push_str(&head);
    text.push_str(&strip);
    if fits {
        text.push_str(&format!("  {}", preview.paint("muted", &note)));
    }
    text.push('\n');
}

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
fn theme_problem(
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
    // config.rs declares `choices: Choices::Themes` precisely so callers do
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

/// `flag` carries the CLI override for the setting being reported — today only
/// `--theme`. Without it `config` reports the file value while the binary
/// renders with the flag's, so the one command whose job is naming the layer
/// that won cannot see the layer that wins most.
pub(crate) fn run_config(
    be: &mut Backend,
    ctx: &Ctx,
    action: &ConfigAction,
    theme_flag: Option<&str>,
) -> CmdOutcome {
    // The flag layer applies per setting — see `setting_flag_value`.
    let flag_for = |s: &config::Setting| -> Option<&str> { setting_flag_value(s, theme_flag) };
    match action {
        ConfigAction::Edit => run_config_edit(be, ctx, theme_flag),
        ConfigAction::Path => {
            let p = config::config_path()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_else(|| "(no config directory on this platform)".to_string());
            Ok((json!({ "path": p }), format!("{p}\n")))
        }
        ConfigAction::Store => {
            // D74: through a daemon, ask it — `core.capabilities` carries the
            // store the answering engine writes to, which is the one fact D47
            // established a client cannot compute for itself. An older daemon
            // without the field degrades to the pre-D74 output, not an error.
            let daemon_store = if be.remote_socket().is_some() {
                be.call("core.capabilities", &json!({}))
                    .ok()
                    .and_then(|v| v.get("store").and_then(Value::as_str).map(str::to_string))
            } else {
                None
            };
            Ok(store_location(
                be.remote_socket(),
                daemon_store.as_deref(),
                std::env::var("TASQX_DB").is_ok_and(|v| !v.is_empty()),
                BYPASSED.get(),
                db_path(),
            ))
        }
        ConfigAction::Get { key } => {
            let s = config::find(key).ok_or_else(|| unknown_key(key))?;
            let (value, _) = setting_value(&mut |k| store_value(be, k), s, flag_for(s))?;
            // stdout stays exactly the value, unconditionally — pinned by
            // `config_get_is_silent_about_a_well_typed_value` and
            // `a_wrong_typed_value_stays_silent_outside_config` so
            // `x=$(tasqx config get key)` keeps working. The summary — the
            // same string `config list --json` already carries per row — is
            // additive JSON only, for `--json` callers (#223).
            let text = format!("{value}\n");
            Ok((
                json!({ "key": s.key, "value": value, "summary": s.summary }),
                text,
            ))
        }
        ConfigAction::Describe { key } => {
            let s = config::find(key).ok_or_else(|| unknown_key(key))?;
            let kind = match s.kind {
                config::Kind::Str => "string",
                config::Kind::Bool => "bool",
                config::Kind::Uint => "unsigned integer",
                config::Kind::Minutes => "minutes (0 = never/off)",
            };
            let text = format!(
                "{}\n  {}\n  type: {kind}, default: {}\n",
                s.key, s.summary, s.default
            );
            Ok((
                json!({
                    "key": s.key,
                    "summary": s.summary,
                    "kind": kind,
                    "default": s.default,
                }),
                text,
            ))
        }
        ConfigAction::Set { key, value } => set_setting(key, value),
        ConfigAction::Unset { key } => {
            let s = config::find(key).ok_or_else(|| unknown_key(key))?;
            let existed = config::clear_value(None, s)?;
            let text = if existed {
                format!("{} unset; now {} (default)\n", s.key, s.default)
            } else {
                format!("{} was not set\n", s.key)
            };
            Ok((json!({ "key": s.key, "removed": existed }), text))
        }
        ConfigAction::List => {
            let mut rows = Vec::new();
            for s in config::SETTINGS {
                let (value, source) = setting_value(&mut |k| store_value(be, k), s, flag_for(s))?;
                rows.push(json!({
                    "key": s.key,
                    "value": value,
                    "source": source,
                    "default": s.default,
                    "home": match s.home {
                        config::Home::Store => "store",
                        config::Home::Toml => "config.toml",
                    },
                    "summary": s.summary,
                }));
            }
            let text = render_config_table(ctx, &rows);
            Ok((json!({ "settings": rows }), text))
        }
    }
}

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

/// How long the input must be silent before what came earlier counts as over.
/// Not zero: the Windows console answers a zero wait with "nothing" while a
/// record that is no event (a bare Shift) stands before the next key.
const QUIET: std::time::Duration = std::time::Duration::from_millis(20);

/// Keys that come faster than one in this time are pasted text, where a paste
/// arrives as keys. Nobody types a character and Enter within it.
const PASTE_GAP: std::time::Duration = std::time::Duration::from_millis(10);

/// The key that answers the disconnect question.
const YES: ratatui::crossterm::event::KeyCode = ratatui::crossterm::event::KeyCode::Char('y');

/// The screen's events, each with whether it only repeats a key that is still
/// down. Everything the terminal sends is read through here, or a release would
/// be missed.
struct Keys<'a> {
    input: &'a mut dyn tui::Input,
    /// The keys that are down. The Windows console reports a held key as one
    /// press after another and its release once, so a press of a key that
    /// never came up is the same press, repeated.
    down: std::collections::HashSet<ratatui::crossterm::event::KeyCode>,
    /// Whether this terminal reports releases. Without them `down` says nothing.
    releases: bool,
    /// The `y` that disconnects, where no release is reported or one is made
    /// up behind every press: there a pause has to tell them apart (D320).
    yes: tui::list::KeyGate,
    /// How long was waited since the last key.
    waited: std::time::Duration,
}

impl<'a> Keys<'a> {
    fn new(input: &'a mut dyn tui::Input) -> Self {
        Keys {
            releases: input.windows_console(),
            input,
            down: std::collections::HashSet::new(),
            yes: tui::list::KeyGate::new(YES),
            waited: std::time::Duration::ZERO,
        }
    }

    fn next(
        &mut self,
        timeout: Option<std::time::Duration>,
    ) -> std::io::Result<Option<(ratatui::crossterm::event::Event, bool)>> {
        use ratatui::crossterm::event::Event;
        let asked = self.input.now();
        let event = self.input.next(timeout)?;
        self.waited += self.input.now().saturating_duration_since(asked);
        Ok(event.map(|event| {
            let again = matches!(&event, Event::Key(key) if self.repeats(key));
            (event, again)
        }))
    }

    /// Take note of `key`; whether it only repeats a press seen before.
    fn repeats(&mut self, key: &ratatui::crossterm::event::KeyEvent) -> bool {
        use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind};
        // Shift can change while a letter is down; it is the same key.
        let code = match key.code {
            KeyCode::Char(c) => KeyCode::Char(c.to_ascii_lowercase()),
            code => code,
        };
        let waited = std::mem::take(&mut self.waited);
        self.yes.hear(&KeyEvent { code, ..*key }, waited);
        let held = match key.kind {
            KeyEventKind::Release => {
                self.releases = true;
                self.down.remove(&code);
                false
            }
            KeyEventKind::Repeat => true,
            KeyEventKind::Press => !self.down.insert(code) && self.releases,
        };
        held || (code == YES && self.yes.repeated())
    }
}

/// Drop everything typed before now: keys pressed at a screen that has since
/// changed are no answer to what it says. Whether a Ctrl-C was among them,
/// which leaves whatever it was pressed at.
fn drop_typed(keys: &mut Keys) -> std::io::Result<bool> {
    use ratatui::crossterm::event::Event;
    let mut leave = false;
    while let Some((event, _)) = keys.next(Some(QUIET))? {
        if let Event::Key(key) = event {
            leave |= tui::settings::interrupts(&key);
        }
    }
    Ok(leave)
}

/// The next event, however long it takes. `since` moves to its arrival when it
/// was waited for, and stays when it was already there.
fn next_event(
    keys: &mut Keys,
    since: &mut std::time::Instant,
) -> std::io::Result<Option<(ratatui::crossterm::event::Event, bool)>> {
    if let Some(event) = keys.next(Some(std::time::Duration::ZERO))? {
        return Ok(Some(event));
    }
    let event = keys.next(None)?;
    *since = keys.input.now();
    Ok(event)
}

/// The text a run of key presses spells when it was pasted: characters with a
/// key among them that is a command when typed. `None` for a run that is only
/// characters, which types the same either way, and for one with a key no
/// text holds.
fn pasted_text(run: &[ratatui::crossterm::event::KeyEvent]) -> Option<String> {
    use ratatui::crossterm::event::KeyCode;
    let mut text = String::new();
    let (mut words, mut commands) = (false, false);
    for key in run {
        let c = match key.code {
            KeyCode::Char(c) if !tui::ctrl_chord(key) => {
                words = true;
                text.push(c);
                continue;
            }
            KeyCode::Char(c) if c.is_ascii() => char::from(c as u8 & 0x1f),
            KeyCode::Enter => '\n',
            KeyCode::Tab => '\t',
            KeyCode::Esc => '\x1b',
            // Backspace too: a terminal takes it out of a paste, and a person
            // correcting themselves types it right before the next letter.
            _ => return None,
        };
        commands = true;
        text.push(c);
    }
    (words && commands).then_some(text)
}

/// Draw, read one key, fold it in, perform whatever the state machine asked for.
///
/// A key counts only at the screen it was pressed at. What was typed before the
/// disconnect question was drawn, or while another program was being waited
/// for, is dropped; so is a held key's repeat where the key acts (D323).
///
/// The theme is reloaded from `app.preview_theme()` on EVERY frame, which is
/// what makes the preview live: moving the picker changes what that returns, so
/// the next frame is painted in the candidate theme before anything is written.
#[allow(clippy::too_many_arguments)]
pub(crate) fn settings_loop<T: tui::Term>(
    term: &mut ratatui::Terminal<T>,
    input: &mut dyn tui::Input,
    app: &mut tui::settings::App,
    caps: Caps,
    theme_flag: Option<&str>,
    be: &mut Backend,
    ctx: &Ctx,
) -> std::io::Result<Vec<(String, String)>> {
    use ratatui::crossterm::event::{Event, KeyEventKind};

    let dir = themes_dir();
    let mut saved: Vec<(String, String)> = Vec::new();
    let mut loaded: Option<FrameTheme> = None;
    let mut candidate: Option<FrameTheme> = None;
    let mut keys = Keys::new(input);
    // Keys read ahead while looking for a paste, still to be answered.
    let mut ahead = std::collections::VecDeque::new();
    // The earliest the next key can have come: when nothing was left to read.
    let mut since = keys.input.now();
    // Whether what is typed so far was typed at an earlier screen, and whether
    // the last frame already held the question.
    let (mut stale, mut asked) = (false, false);
    loop {
        // The candidate is checked before the frame, not after Enter: one that
        // cannot be drawn says so and leaves the screen in the saved theme.
        // Its one read serves the reason and the preview.
        let tried = app.candidate_theme().map(str::to_string);
        let tried = tried.as_deref().map(|name| {
            let theme = frame_theme(&mut candidate, name, dir.as_deref(), theme::load_file);
            (name, theme)
        });
        app.candidate_problem(
            tried.and_then(|(name, theme)| theme_problem(name, theme, dir.as_deref())),
        );
        let name = frame_theme_name(app, theme_flag);
        let active = match tried {
            Some((tried, theme)) if tried == name => theme,
            _ => frame_theme(&mut loaded, &name, dir.as_deref(), theme::load_file),
        };
        let active = &active.theme;
        let drawn = term.draw(|f| tui::settings::render(app, active, &caps, f))?;
        let warned = tui::drew_warning(drawn.area);

        let asking = app.is_asking();
        if stale || (asking && !asked) {
            ahead.clear();
            if drop_typed(&mut keys)? {
                return Ok(saved);
            }
        }
        (stale, asked) = (false, asking);

        let key = match ahead.pop_front() {
            Some(key) => key,
            None => match next_event(&mut keys, &mut since)? {
                Some((Event::Key(key), again)) => {
                    if again && app.acts_once(&key) {
                        app.still_held(&key);
                        continue;
                    }
                    key
                }
                Some((Event::Paste(text), _)) => {
                    if !warned {
                        app.paste(&text);
                    }
                    continue;
                }
                // A resize just redraws.
                _ => continue,
            },
        };
        // Under the floor only the warning is drawn, so only the way out is
        // answered: any other key would act on rows nobody can see. Decided
        // by the frame that was drawn, not by a size read before it: a resize
        // in between would gate the keys on a screen nobody saw.
        if warned {
            if tui::leaves(&key) {
                return Ok(saved);
            }
            continue;
        }
        if app.is_typing()
            && keys.input.windows_console()
            && ahead.is_empty()
            && !tui::settings::interrupts(&key)
            && key.kind == KeyEventKind::Press
        {
            let mut run = vec![key];
            let mut last = since;
            while let Some((event, again)) = keys.next(Some(PASTE_GAP))? {
                if let Event::Key(key) = event {
                    let again = again && app.acts_once(&key);
                    if key.kind == KeyEventKind::Press && !again {
                        run.push(key);
                        last = keys.input.now();
                    }
                }
            }
            // Keys that waited while this was busy are read all at once, however
            // slowly they were typed. So what counts is how many came in all the
            // time they can have come in, not the gaps between reading them.
            let gaps = u32::try_from(run.len() - 1).unwrap_or(u32::MAX);
            let fast = last.duration_since(since) < PASTE_GAP.saturating_mul(gaps);
            since = keys.input.now();
            if let Some(text) = pasted_text(&run).filter(|_| fast) {
                app.paste(&text);
                continue;
            }
            ahead.extend(run.drain(1..));
        }
        let action = app.on_key(key);
        // These three wait on another program, and a sync on the remote: say
        // so before the wait, or the screen reads as frozen. What is typed
        // meanwhile is typed at a screen that cannot answer.
        stale = matches!(
            action,
            Some(
                tui::settings::Action::SyncNow
                    | tui::settings::Action::SyncDescribe { .. }
                    | tui::settings::Action::SyncSubmit { .. }
                    | tui::settings::Action::SyncDisconnect
            )
        );
        if stale {
            term.draw(|f| tui::settings::render(app, active, &caps, f))?;
        }
        match action {
            Some(tui::settings::Action::Quit) => return Ok(saved),
            Some(tui::settings::Action::Save { key, value }) => {
                apply_save(app, key, &value, theme_flag, &mut saved, |s, v| {
                    config::write_value(None, s, v).map(|_| ())
                });
            }
            Some(tui::settings::Action::SyncListConnectors) => {
                let path = std::env::var_os("PATH").unwrap_or_default();
                app.sync_names_found(remote::list_on(&path));
            }
            Some(tui::settings::Action::SyncDescribe { name }) => {
                match describe_connector(be, &name) {
                    Ok(fields) => app.sync_form_ready(name, fields),
                    Err(e) => app.sync_describe_failed(e.message),
                }
            }
            Some(tui::settings::Action::SyncSubmit {
                name,
                values,
                secret,
                passphrase,
            }) => match submit_sync_setup(be, &name, values, &secret, passphrase) {
                Ok(info) => app.sync_setup_ok(info),
                // Only the connector's own refusal is `bad_request` here
                // (`sync::apply_setup`), and only it can be about a field.
                Err(e) => app.sync_setup_failed(e.message, e.code == ErrorCode::BadRequest),
            },
            Some(tui::settings::Action::SyncNow) => match sync_now_line(be, ctx) {
                Ok(one_line) => app.sync_now_done(sync_info(be), one_line),
                Err(e) => app.sync_now_failed(e.message),
            },
            Some(tui::settings::Action::SyncAsk) => app.ask_disconnect(sync_info(be)),
            Some(tui::settings::Action::SyncDisconnect) => match disconnect_sync(be) {
                Ok(()) => app.sync_disconnected(),
                Err(e) => app.sync_disconnect_failed(sync_info(be), e.message),
            },
            None => {}
        }
    }
}

/// The Sync section as it stands on disk right now: the connector's name,
/// its last synced version (short) and how long ago that was, and whether a
/// passphrase is set up — the same three files `tasqx sync --status` reads
/// (`<store>.sync.json`, `<store>.sync.key`), through the same helpers.
///
/// `store_path` fails for a store the daemon cannot name a file for (an
/// in-memory store, or a pre-D74 daemon): there is no file to have set up, and
/// `c` says so when it is pressed. A file that is there and cannot be read is
/// reported as that, never as "not set up" (D323).
fn sync_info(be: &mut Backend) -> tui::settings::SyncInfo {
    let Ok(store) = sync::store_path(be) else {
        return tui::settings::SyncInfo::default();
    };
    let key_file = std::fs::symlink_metadata(sync::key_path(&store)).is_ok();
    let without_state = |problem| tui::settings::SyncInfo {
        problem,
        key_file,
        ..Default::default()
    };
    let state = match sync::read_state(&sync::state_path(&store)) {
        Ok(Some(state)) => state,
        Ok(None) => return without_state(None),
        Err(e) => return without_state(Some(e.message)),
    };
    let (encrypted, problem) = match sync::read_key(&sync::key_path(&store)) {
        Ok(key) => (key.is_some(), None),
        Err(e) => (false, Some(e.message)),
    };
    let now = crate::clock::now();
    let synced_relative = state
        .synced_at
        .as_deref()
        .and_then(|t| t.parse::<jiff::Timestamp>().ok())
        .map(|at| render::day_ago(at, now));
    tui::settings::SyncInfo {
        target: sync_target(&store, &state.connector),
        connector: Some(state.connector),
        version: state.version.as_deref().map(sync::short_version),
        synced_relative,
        encrypted,
        problem,
        key_file,
    }
}

/// Where the connector keeps this store's snapshots, for the two whose
/// settings file tasqx knows: the folder of `dir`, the bucket and the object
/// key of `r2`. Read from `remotes/<name>/config.json`, which holds no secret,
/// and only these fields of it. The protocol (D198) has no verb that asks, so
/// any other connector's is `None`, as is a file that does not say.
fn sync_target(store: &std::path::Path, name: &str) -> Option<String> {
    let file = remote::state_dir(store, name).ok()?.join("config.json");
    let read = || -> Option<Value> { serde_json::from_slice(&std::fs::read(&file).ok()?).ok() };
    let said = |config: &Value, key: &str| {
        let text = render::san(config.get(key)?.as_str()?);
        (!text.is_empty()).then_some(text)
    };
    match name {
        "dir" => said(&read()?, "path"),
        "r2" => {
            let config = read()?;
            Some(format!(
                "bucket {}, object key {}, account {}",
                said(&config, "bucket")?,
                said(&config, "object_key")?,
                said(&config, "account_id")?
            ))
        }
        _ => None,
    }
}

/// `c` (connect), once a name is chosen: the connector's own fields, the same
/// `describe` reply `tasqx sync setup` reads before it asks for them.
fn describe_connector(be: &mut Backend, name: &str) -> Result<Vec<remote::Field>, ApiError> {
    let store = sync::store_path(be)?;
    let connector = sync::connector_at(&store, name)?;
    Ok(sync::describe(&connector)?.fields)
}

/// `s` (sync now): the first line `tasqx sync` prints, rendered without
/// color. The line lands in a ratatui span, which draws an SGR escape as
/// literal text (`[1msynced[0m`), so the terminal's caps must not reach it.
fn sync_now_line(be: &mut Backend, ctx: &Ctx) -> Result<String, ApiError> {
    let plain = Ctx::new(ctx.theme.clone(), Caps::PLAIN).with_cols(ctx.cols);
    let (_json, text) = sync::run(be, &plain)?;
    Ok(text.lines().next().unwrap_or("synced").to_string())
}

/// The form's submit: the SAME write `tasqx sync setup` performs
/// (`sync::apply_setup`), never a second implementation of it. Which fields are
/// `secret` comes with the form, as the connector described them when it was
/// filled in; it is not asked to describe itself again.
fn submit_sync_setup(
    be: &mut Backend,
    name: &str,
    values: remote::Values,
    secret: &[String],
    passphrase: String,
) -> Result<tui::settings::SyncInfo, ApiError> {
    let store = sync::store_path(be)?;
    let connector = sync::connector_at(&store, name)?;
    sync::apply_setup(&store, name, &connector, secret, values, passphrase)?;
    Ok(sync_info(be))
}

/// `d` (disconnect), confirmed: remove `<store>.sync.json` and
/// `<store>.sync.key`. The remote itself is never touched — the confirm text
/// says so, and there is nothing here that could reach it: no connector is
/// even resolved.
///
/// The passphrase goes first and a failure stops it there, so the record that
/// names the connection is the last thing left: what was not finished is still
/// on the SYNC line, and `d` finishes it.
fn disconnect_sync(be: &mut Backend) -> Result<(), ApiError> {
    let store = sync::store_path(be)?;
    for path in [sync::key_path(&store), sync::state_path(&store)] {
        if let Err(e) = std::fs::remove_file(&path) {
            if e.kind() != std::io::ErrorKind::NotFound {
                return Err(ApiError::internal(format!(
                    "sync: cannot remove {}: {e}",
                    path.display()
                )));
            }
        }
    }
    Ok(())
}

/// One row per setting: key, value, and which layer supplied it. The source
/// column is the point — the question behind a surprising setting is always
/// "which layer won", and a bare value cannot answer it.
pub(crate) fn render_config_table(ctx: &Ctx, rows: &[Value]) -> String {
    use crate::columns::{self, Column};

    // Widths come from the rows about to be printed (D51's rule, one table
    // over), then from the terminal (#352). They were plain `18` and `22`, and
    // both were guesses about data the renderer was holding: the registry grew
    // a `daemon.idle_timeout` (19 cells), which overflowed the key column and
    // shoved SOURCE one cell right on that row alone. That is the misalignment
    // `the_config_table_stays_aligned_when_a_value_is_not_ascii` exists to
    // catch, arriving from the column that was never suspected. Then the table
    // was sized to its content and never to the terminal, so a long value
    // wrapped the row on a narrow one.
    //
    // A key and a value are the data the reader came for, so neither is cut
    // while the terminal can hold it, and the value keeps a wide floor.
    // SOURCE is where a setting came from, which matters less than what it
    // is, and it is what goes first. `config get <key>` prints a cut value
    // whole.
    let field = |r: &Value, name: &str| r[name].as_str().unwrap_or("").to_string();
    // The empty value renders as `(unset)`, which is what has to fit.
    let shown = |r: &Value| {
        let v = field(r, "value");
        if v.is_empty() {
            "(unset)".to_string()
        } else {
            v
        }
    };
    let widest = |f: &dyn Fn(&Value) -> String, label: &str| {
        rows.iter()
            .map(|r| render::width(&f(r)))
            .max()
            .unwrap_or(0)
            .max(render::width(label))
    };
    let key_w = widest(&|r| field(r, "key"), "SETTING");
    let val_w = widest(&shown, "VALUE");
    let src_w = widest(&|r| field(r, "source"), "SOURCE");
    let w = columns::fit(
        &[
            Column::shrinks(key_w, key_w.min(12)),
            Column::shrinks(val_w, val_w.min(24)),
            Column::drops(src_w, src_w),
        ],
        ctx.cols,
    );
    let line = |cells: [(Option<&str>, String); 3]| render::row_cells(ctx, &w, &cells);

    let mut out = ctx.paint(
        "table.label",
        &line([
            (None, "SETTING".into()),
            (None, "VALUE".into()),
            (None, "SOURCE".into()),
        ]),
    );
    out.push('\n');
    for r in rows {
        // `render::cell` measures terminal CELLS, not chars, so a value
        // carrying CJK or an emoji — an editor path, a project name — does
        // not shove the SOURCE column sideways.
        out.push_str(&line([
            (None, field(r, "key")),
            (None, shown(r)),
            (Some("muted"), field(r, "source")),
        ]));
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests;
