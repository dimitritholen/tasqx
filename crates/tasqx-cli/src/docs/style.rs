//! The inline stylesheet and script, and the page that is one screen.

use super::api_ref;
use super::pages::PAGES;
use crate::html::esc;

/// The light palette, and the default one: `:root` carries it, so a browser
/// with no colour preference and a document with no stored theme still gets a
/// complete set of variables.
pub(super) const LIGHT_VARS: &str = r#"color-scheme: light;
--accent: #4c6ef5; --accent2: #1c7ed6; --warn: #b58900; --danger: #bf616a;
--bg: #ffffff; --fg: #1a1d23; --muted: #6b7280; --card: #f6f7f9; --line: #e3e6ea;
--code-bg: #f2f4f7; --term-bg: #23262d; --term-fg: #d8dee9;
--rail: #fbfbfc; --hover: #f0f2f5; --shadow: rgba(16, 20, 30, 0.10);
--badge-bg: #eceff3; --badge-fg: #55607a;
--pill-req: #9a5b00; --pill-req-bg: #fdf1dd;
--pill-opt: #5a6474; --pill-opt-bg: #eef0f3;
"#;

/// The dark palette. Used twice — as the `prefers-color-scheme` answer, and as
/// [`screen_page`]'s terminal backdrop — from one place, because a palette
/// maintained in two copies is a palette that disagrees with itself the first
/// time a token is added.
pub(super) const DARK_VARS: &str = r#"color-scheme: dark;
--accent: #88c0d0; --accent2: #81a1c1; --warn: #ebcb8b; --danger: #bf616a;
--bg: #22262e; --fg: #d8dee9; --muted: #8b93a3; --card: #2b3039; --line: #3a4150;
--code-bg: #2b3039; --term-bg: #1b1e24; --term-fg: #d8dee9;
--rail: #1e222a; --hover: #2f3540; --shadow: rgba(0, 0, 0, 0.35);
--badge-bg: #333a46; --badge-fg: #a6b0c0;
--pill-req: #ebcb8b; --pill-req-bg: #3a3527;
--pill-opt: #9aa4b4; --pill-opt-bg: #2f3540;
"#;

/// Everything that is not a colour.
///
/// The type is tuned to be read for an hour: a 15px base at 1.55, headings with
/// tight tracking, prose capped at 46rem (a measure, not a window width) while
/// the reference grid uses the whole 78rem shell. Sizes are in `rem` so a
/// reader who has raised their browser's font size gets a bigger guide.
pub(super) const RULES: &str = include_str!("style/site.css");

pub(super) fn css() -> String {
    // A system-font stack: no web font can be requested, so none can be missing.
    //
    // Two palettes: `:root` is light, and the media query is the reader's
    // system preference.
    let mut s = String::new();
    s.push_str(":root {\n");
    s.push_str(LIGHT_VARS);
    s.push_str("}\n@media (prefers-color-scheme: dark) {\n:root {\n");
    s.push_str(DARK_VARS);
    s.push_str("}\n}\n");
    s.push_str(RULES);
    // The sidebar marks the page on screen: the one the hash is in, or the
    // first one when it is in none. One selector per page, because CSS cannot
    // compare a link's `data-page` to the id of whatever is targeted.
    let first = &PAGES[0].id;
    let mut on: Vec<String> = vec![format!(
        "body:not(:has(main :target)) nav a[data-page=\"{first}\"]"
    )];
    on.extend(PAGES.iter().map(|p| {
        format!(
            "body:has(#{id}:target, #{id} :target) nav a[data-page=\"{id}\"]",
            id = p.id
        )
    }));
    s.push_str(&on.join(",\n"));
    s.push_str(
        " {\n  background: var(--hover); border-left-color: var(--accent);\n  \
         color: var(--accent); font-weight: 600; }\n",
    );
    // The JSON blocks the API reference renders carry their own four colours
    // and a height cap; they live beside the code that emits the spans (#647).
    s.push_str(api_ref::CSS);
    s
}

/// One captured screen as a standalone page: the site's terminal styling, a
/// dark background, and nothing else — no header, no sidebar, no script.
///
/// This is the page `scripts/snap.sh` rasterises when a screen is wanted as a
/// picture, so the picture comes from the SAME renderer the site reads, rather
/// than from a second toolchain: `freeze` ignored SGR 39 and drew bold at normal weight,
/// so a picture taken that way disagreed with the bytes the binary printed
/// (D149, and the two defects `ansi_html` has a unit test for).
///
/// The stylesheet is the site's own consts and no copy of them: [`DARK_VARS`]
/// for the palette — always the dark one, because a terminal is dark in both
/// site themes — and [`RULES`] for `pre.term`. Three overrides follow them,
/// and only these three: the page IS the screen, so it carries `--term-bg`,
/// is sized to its content (a screenshot has no window to fill), and does not
/// scroll — a scroll container in a screenshot is a cropped screen.
///
/// `None` when nothing was captured under `name`; the caller lists
/// [`crate::docs::fixtures::names`] and exits 2.
pub(crate) fn screen_page(name: &str) -> Option<String> {
    let screen = crate::docs::fixtures::screen(name)?;
    Some(format!(
        "<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n\
         <title>tasqx — {}</title>\n<style>\n:root {{\n{DARK_VARS}}}\n{RULES}\n\
         /* The page IS the screen: content-sized, unscrolled, nothing around it. */\n\
         html, body {{ background: var(--term-bg); }}\n\
         body {{ margin: 0; width: max-content; }}\n\
         pre.term {{ width: max-content; overflow: visible; padding: 0.9rem 1.1rem; }}\n\
         </style>\n</head>\n<body>\n{}\n</body>\n</html>\n",
        esc(name),
        crate::docs::ansi_html::render(screen),
    ))
}

/// Not the page switch: that is the stylesheet's `:target`, so a page, a deep
/// link and the back button work with the script off or broken. Navigation
/// never touches `history.pushState` — this file is opened over `file://`,
/// whose origin is `null`, and `pushState` throws a SecurityError there. Each
/// `<a>` does its ordinary default thing and sets the hash.
///
/// `localStorage` is reached through `readStore`/`writeStore` and nothing else.
/// On a `file://` document with a null origin, or under a privacy setting that
/// refuses storage, merely *touching* `window.localStorage` throws — so a
/// remembered tab must never be able to take the page down with it.
///
/// The search index is the document: `querySelectorAll` over the headings and
/// parameter rows already in the file. There is nothing to build, nothing to
/// fetch, and nothing that can disagree with what is on the page.
pub(super) const SCRIPT: &str = include_str!("style/site.js");
