//! `tasqx theme`, its list, and the folder a user's own themes are in.

use std::path::PathBuf;

use serde_json::{json, Value};

use crate::command::ThemeAction;
use crate::config_cmd::theme_show::theme_show;
use crate::config_cmd::values::set_setting;
use crate::theme::Ctx;
use crate::{render, theme, CmdOutcome};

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
