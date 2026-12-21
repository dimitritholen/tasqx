//! The built-in themes: a palette row each.

use crate::theme::roles::Theme;
use crate::theme::template::{from_template, Palette, Surfaces};

/// The palette rows, in [`BUILTINS`] order.
const PALETTES: [(&str, Palette); 7] = [
    (
        // The approved terminal study (terminal-style.md, "Dark slate and
        // mint"), hex for hex.
        "slate",
        Palette {
            bg: "#101b22",
            fg: "#ebeff0",
            accent: "#80e3ce",
            warn: "#f4cf82",
            danger: "#ffb49a",
            muted: "#a7bac5",
            // Projects in sky, tags in lilac (task #153): with both in the
            // muted grey, a dashboard row's facts read as one grey line.
            hues: Some(["#8cc8f0", "#c4b2f5", "#80e3ce"]),
            heat: Some(["#077665", "#2f9986", "#5cbfab", "#89ecd6"]),
            surfaces: Some(Surfaces {
                canvas: ("#ebeff0", "#101b22"),
                selected: ("#0c2424", "#9ce7d4"),
                context: ("#c1e8e3", "#1a353d"),
                keys: ("#d8e2e7", "#1d2c37"),
                key: "#80e3ce",
                quiet: "#a7bac5",
                frame: "#5d7380",
            }),
        },
    ),
    (
        // Slate's roles on an off-white ground (task #34): the mint darkened
        // to read on white, the selected band kept as slate's.
        "slate-light",
        Palette {
            bg: "#f8f9f7",
            fg: "#172321",
            accent: "#0c685b",
            warn: "#8a5a00",
            danger: "#b23a1e",
            muted: "#53635f",
            hues: Some(["#1d5d92", "#6b44a8", "#0c685b"]),
            heat: Some(["#4c9b8c", "#277a6c", "#055a4f", "#003b32"]),
            surfaces: Some(Surfaces {
                canvas: ("#172321", "#f8f9f7"),
                selected: ("#0c2424", "#9ce7d4"),
                context: ("#1f3d3a", "#dcefe9"),
                keys: ("#26343a", "#e3e9ec"),
                key: "#0c685b",
                quiet: "#53635f",
                frame: "#7d8c88",
            }),
        },
    ),
    (
        "nord",
        Palette {
            bg: "#2e3440",
            fg: "#d8dee9",
            accent: "#88c0d0",
            warn: "#ebcb8b",
            danger: "#c5656c",
            muted: "#9aa5bb",
            hues: Some(["#81a1c1", "#b48ead", "#a3be8c"]),
            heat: Some(["#6e8758", "#8aa474", "#aac593", "#ceebb7"]),
            surfaces: None,
        },
    ),
    (
        "gruvbox",
        Palette {
            bg: "#282828",
            fg: "#ebdbb2",
            accent: "#83a598",
            warn: "#fabd2f",
            danger: "#fb4934",
            muted: "#a89984",
            hues: Some(["#83a598", "#d3869b", "#b8bb26"]),
            heat: Some(["#77780a", "#94970f", "#b7b923", "#dce157"]),
            surfaces: None,
        },
    ),
    (
        "dracula",
        Palette {
            bg: "#282a36",
            fg: "#f8f8f2",
            accent: "#8be9fd",
            warn: "#f1fa8c",
            danger: "#ff5555",
            muted: "#8c9cce",
            hues: Some(["#bd93f9", "#ff79c6", "#50fa7b"]),
            heat: Some(["#048936", "#05ac45", "#1fd15a", "#52fc7c"]),
            surfaces: None,
        },
    ),
    (
        "solarized",
        Palette {
            bg: "#002b36",
            fg: "#839496",
            accent: "#268bd2",
            warn: "#b58900",
            danger: "#e8504c",
            muted: "#839496",
            hues: Some(["#268bd2", "#8a8ed8", "#859900"]),
            heat: Some(["#6a7a01", "#849800", "#a3b93a", "#c6de62"]),
            surfaces: None,
        },
    ),
    (
        "mono",
        Palette {
            bg: "#000000",
            fg: "#ffffff",
            accent: "#ffffff",
            warn: "#ffffff",
            danger: "#ffffff",
            muted: "#808080",
            hues: None,
            heat: None,
            surfaces: None,
        },
    ),
];

/// Return a built-in theme by name, or None.
pub fn builtin(name: &str) -> Option<Theme> {
    PALETTES
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(n, p)| from_template(n, p))
}

/// Every built-in theme name, in a stable order (for `theme list`).
pub const BUILTINS: [&str; 7] = [
    "slate",
    "slate-light",
    "nord",
    "gruvbox",
    "dracula",
    "solarized",
    "mono",
];

/// The default when nothing selects a theme: slate (D301; nord until then).
pub const DEFAULT_THEME: &str = "slate";

/// What a user theme file extends when it names no `extends`, or names one
/// that is not a built-in: nord, the default those files were written
/// against. A file tuned on nord's colours keeps them when the default moves
/// (D301).
pub const FILE_BASE: &str = "nord";

/// The compiled-in default theme ([`DEFAULT_THEME`]), always available with
/// zero files.
pub fn default_theme() -> Theme {
    builtin(DEFAULT_THEME).expect("the default is a built-in")
}

#[cfg(test)]
mod tests;
