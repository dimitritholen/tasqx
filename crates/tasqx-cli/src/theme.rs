//! Semantic, role-based theming + graceful terminal degradation (DESIGN.md §8).
//!
//! Styles attach to *roles* (`header`, `project`, `overdue`, `urgency.ramp`…),
//! never to per-command literal colors. Seven themes ship compiled into the
//! binary ([`BUILTINS`]: `slate`, the default, and `slate-light` paint their
//! own ground; `nord`, `gruvbox`, `dracula`, `solarized` and `mono` draw on the
//! terminal's); a user file `~/.config/tasqx/themes/NAME.toml` may `extends` a
//! built-in and partially override it. Every colour a screen draws is a role
//! here: the `surface.*` roles ([`SURFACE_ROLES`]) carry the backgrounds.
//!
//! The *same* render pipeline adapts to the terminal's capability: truecolor →
//! 24-bit, 256-color → nearest xterm-256, basic → ANSI 16, `NO_COLOR` → emphasis
//! only (no color), piped/dumb → zero ANSI (script-safe). Unicode box-drawing
//! degrades to ASCII on the same signal.

mod builtin;
mod caps;
mod cols;
mod console;
mod ctx;
mod load;
mod rgb;
mod roles;
mod style;
mod template;
#[cfg(test)]
mod test_support;
mod user_file;

#[cfg(test)]
pub use builtin::{builtin, default_theme};
pub use builtin::{BUILTINS, DEFAULT_THEME};
pub use caps::{draws_braille, Caps, ColorDepth};
pub use cols::{detect_cols, detect_stderr_cols};
pub(crate) use console::stdout_takes_vt;
pub use ctx::Ctx;
#[cfg(test)]
pub use load::load;
pub(crate) use load::{load_file, read_theme_file, ThemeFile};
pub use load::{load_reporting, resolve_name, FileOutcome, Loaded};
pub use rgb::Rgb;
pub use roles::Theme;
pub use style::Style;
#[cfg(test)]
pub use user_file::{merge, parse_user_theme};
