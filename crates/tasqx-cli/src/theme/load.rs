//! Which theme wins, and what loading it had to say.

use crate::theme::builtin::{builtin, default_theme, BUILTINS, DEFAULT_THEME, FILE_BASE};
use crate::theme::rgb::Rgb;
use crate::theme::roles::Theme;
use crate::theme::user_file::{merge, parse_user_theme};

/// Resolve which theme *name* wins, by DESIGN.md §8 precedence:
/// `--theme` flag → `$TASQX_THEME` → `[theme] name` in config → default
/// ([`DEFAULT_THEME`]).
pub fn resolve_name(flag: Option<&str>, env: Option<&str>, config: Option<&str>) -> String {
    fn pick(v: Option<&str>) -> Option<&str> {
        v.map(str::trim).filter(|s| !s.is_empty())
    }
    pick(flag)
        .or_else(|| pick(env))
        .or_else(|| pick(config))
        .unwrap_or(DEFAULT_THEME)
        .to_string()
}

/// What the user's `<name>.toml` contributed to a load, and what it cost.
///
/// The two call paths need different answers to the same load, which is why the
/// severity is in the type rather than in a bare string: the render path warns
/// and renders anyway (a broken theme must never fail a task capture), while
/// `theme show` must refuse a `Rejected` outright — printing nord when the user
/// asked for `mine` is exactly the failure
/// `theme_show_rejects_an_unknown_name` was written to stop, reached through a
/// file instead of a name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileOutcome {
    /// No `<name>.toml` (or no themes dir at all): a built-in, or the default.
    /// The overwhelmingly common case — it must stay silent, or every run of
    /// every built-in theme prints a warning.
    Untouched,
    /// The file was read and merged. Each string names a piece of it that had to
    /// be dropped anyway: an `extends` naming a non-built-in, a hex value that
    /// does not parse. Empty means a clean file.
    Merged(Vec<String>),
    /// The file exists but yielded no theme at all — unreadable, or invalid
    /// TOML. The theme handed back is a fallback the user never asked for.
    Rejected(String),
}

// Both readers now live in `config_cmd/`/`context.rs` (#193, completing D46): the
// render path (`build_ctx`) warns and continues, `theme show` refuses a
// rejection the way it already refuses an unknown *name*, and `theme list`
// marks a file it could not load rather than offering it plain.
impl FileOutcome {
    /// The complaint that means "this is not the theme you asked for". `None`
    /// for `Merged`, however many pieces it dropped: the user's name, palette
    /// and roles did apply, so `theme show` is still showing their theme.
    pub fn rejection(&self) -> Option<&str> {
        match self {
            FileOutcome::Rejected(m) => Some(m),
            FileOutcome::Untouched | FileOutcome::Merged(_) => None,
        }
    }

    /// Every complaint, in file order — what the render path prints, which does
    /// not care about the severity because it continues either way.
    pub fn messages(&self) -> &[String] {
        match self {
            FileOutcome::Untouched => &[],
            FileOutcome::Merged(v) => v,
            // One rejection is still one message; `from_ref` avoids storing the
            // single-element case as a Vec that could then hold two.
            FileOutcome::Rejected(m) => std::slice::from_ref(m),
        }
    }
}

/// A theme plus what loading it had to say. `load` throws the second half away.
pub struct Loaded {
    pub theme: Theme,
    pub file: FileOutcome,
}

/// Load a theme by name: a user file `<themes_dir>/<name>.toml` wins (extending
/// its `extends` base or `nord`); otherwise a built-in; otherwise the default.
///
/// This is `load` with the diagnostics kept instead of discarded. Every failure
/// here used to be an `if let Ok` or a `filter_map` that fell through to nord at
/// exit 0 with an empty stderr: a mistyped bracket in `themes/mine.toml`
/// rendered every subsequent command in nord and never said why, even though
/// `parse_user_theme` had already formatted the line and column.
pub fn load_reporting(name: &str, themes_dir: Option<&std::path::Path>) -> Loaded {
    load_file(name, read_theme_file(name, themes_dir).as_ref())
}

/// A user's `<name>.toml` as read once: where it is and what reading it gave.
/// Split from the parse so a caller can key a cache on exactly the bytes it
/// then parses (`config edit`'s preview), with no second read in between.
pub(crate) struct ThemeFile {
    pub path: std::path::PathBuf,
    pub read: std::io::Result<String>,
}

/// Read `<themes_dir>/<name>.toml`; `None` when there is no themes dir.
pub(crate) fn read_theme_file(
    name: &str,
    themes_dir: Option<&std::path::Path>,
) -> Option<ThemeFile> {
    let path = themes_dir?.join(format!("{name}.toml"));
    let read = std::fs::read_to_string(&path);
    Some(ThemeFile { path, read })
}

/// [`load_reporting`] on a file already read: no file system access.
pub(crate) fn load_file(name: &str, file: Option<&ThemeFile>) -> Loaded {
    // The fallback used by every early return below: the built-in of the same
    // name if there is one, else the default. Unchanged from before.
    let fallback = || Loaded {
        theme: builtin(name).unwrap_or_else(default_theme),
        file: FileOutcome::Untouched,
    };
    let Some(file) = file else {
        return fallback();
    };
    // `at` prefixes every message: a user with several theme files needs to know
    // WHICH one is being skipped, and the path is the only thing that says so.
    let at = format!("theme file {}", file.path.display());

    let src = match &file.read {
        Ok(src) => src,
        // "No such file" is how a built-in name resolves, not a problem.
        // Anything else — a directory, a permission bit, a bad symlink — is a
        // file the user meant to be read and that they will never see used.
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return fallback(),
        Err(e) => {
            return Loaded {
                theme: builtin(name).unwrap_or_else(default_theme),
                file: FileOutcome::Rejected(format!("{at}: {e}")),
            };
        }
    };

    let user = match parse_user_theme(src) {
        Ok(user) => user,
        // The toml error carries the line and column; that string was built and
        // then dropped on the floor by the old `if let Ok`.
        Err(e) => {
            return Loaded {
                theme: builtin(name).unwrap_or_else(default_theme),
                file: FileOutcome::Rejected(format!("{at}: {e}")),
            };
        }
    };

    // Everything below is a file that DID load, with pieces of it dropped.
    let mut dropped: Vec<String> = user
        .dropped
        .iter()
        .map(|what| format!("{at}: {what}"))
        .collect();

    let base_name = user
        .extends
        .clone()
        .unwrap_or_else(|| FILE_BASE.to_string());
    let base = match builtin(&base_name) {
        Some(base) => base,
        None => {
            // Say "built-in", not just "unknown": `builtin()` is the only lookup
            // here, so `extends = "myothertheme"` naming another *user* file is
            // dropped exactly the same way, and a message that merely listed the
            // known names would leave that user re-reading their own file.
            dropped.push(format!(
                "{at}: extends {base_name:?}, which is not a built-in theme (extends must name one of: {}); extended {FILE_BASE} instead",
                BUILTINS.join(", ")
            ));
            builtin(FILE_BASE).expect("the file base is a built-in")
        }
    };
    let mut merged = merge(&base, &user);

    // `merge` drops unparsable ramp entries and unresolvable role colors through
    // a filter_map and an `Option`, and neither keeps the raw string, so the
    // complaints are reconstructed here from the overlay against the *merged*
    // palette — the same palette `merge` resolved against, so this cannot
    // disagree with what actually happened.
    if let Some(list) = &user.ramp {
        for h in list.iter().filter(|h| Rgb::parse_hex(h).is_none()) {
            dropped.push(format!(
                "{at}: urgency.ramp entry {h:?} is not #rrggbb; ignored"
            ));
        }
    }
    for (role, spec) in &user.roles {
        for (key, value) in [("fg", &spec.fg), ("bg", &spec.bg)] {
            let Some(value) = value.as_deref() else {
                continue;
            };
            if Rgb::parse_hex(value).is_none() && !merged.palette.contains_key(value) {
                // Note this is worse than "ignored": `merge` writes the
                // unresolved `None` over the base role's color, so the role
                // ends up with no color at all rather than the one it
                // inherited.
                dropped.push(format!(
                    "{at}: roles.{role} {key} {value:?} is neither #rrggbb nor a [palette] key; {role} rendered without that color"
                ));
            }
        }
    }

    if user.name.is_none() {
        merged.name = name.to_string();
    }
    Loaded {
        theme: merged,
        file: FileOutcome::Merged(dropped),
    }
}

/// Load a theme by name, discarding what loading it had to say: the tests'
/// shorthand. The program itself reports (`load_reporting`), or, for
/// `config edit`'s live preview, parses one read it keyed a cache on
/// ([`load_file`]), where an `eprintln!` would corrupt the frame.
#[cfg(test)]
pub fn load(name: &str, themes_dir: Option<&std::path::Path>) -> Theme {
    load_reporting(name, themes_dir).theme
}

#[cfg(test)]
mod tests;
