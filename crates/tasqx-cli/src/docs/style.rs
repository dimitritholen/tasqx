//! The inline stylesheet and script, and the page that is one screen.

use super::pages::PAGES;
use crate::html::esc;

#[cfg(test)]
mod tests;

/// The light palette, and the default one: a browser with no colour preference
/// still gets a complete set of variables.
pub(super) const LIGHT_VARS: &str = include_str!("style/light.css");

/// The dark palette: the answer to `prefers-color-scheme: dark`, and the
/// backdrop of [`screen_page`].
pub(super) const DARK_VARS: &str = include_str!("style/dark.css");

const TERMINAL: &str = include_str!("style/terminal.css");

/// Everything that is not a colour, in the order the rules build on each other.
const RULES: [&str; 9] = [
    include_str!("style/base.css"),
    include_str!("style/layout.css"),
    include_str!("style/text.css"),
    TERMINAL,
    include_str!("style/tables.css"),
    include_str!("style/start.css"),
    include_str!("style/search.css"),
    include_str!("style/narrow.css"),
    include_str!("style/print.css"),
];

/// The script, in one scope of its own.
///
/// It is not the page switch: that is the stylesheet's `:target`, so a page, a
/// deep link and the back button work with the script off or broken. Navigation
/// never touches `history.pushState`: this file is opened over `file://`, whose
/// origin is `null`, where `pushState` throws.
const SCRIPTS: [&str; 5] = [
    include_str!("style/search.js"),
    include_str!("style/site.js"),
    include_str!("style/session.js"),
    include_str!("style/nav.js"),
    include_str!("style/find.js"),
];

pub(super) fn css() -> String {
    format!(
        ":root {{\n{LIGHT_VARS}}}\n@media screen and (prefers-color-scheme: dark) {{\n:root {{\n{DARK_VARS}}}\n}}\n{}{}",
        RULES.concat(),
        current_rules(),
    )
}

pub(super) fn script() -> String {
    format!("(() => {{\n{}}})();", SCRIPTS.concat())
}

/// The sidebar's state: the row of the page on screen, and the rows under it.
/// One selector per page, because CSS cannot compare a link's target to the id
/// of whatever is on screen.
///
/// The script does both itself, so these are for a browser without one. A guard
/// on a class is not enough: the browser still tries each selector on each row,
/// and that was half of the time the guide took to open.
fn current_rules() -> String {
    let row = |state: String, id: &str| format!("body{state} .navrow[href=\"#{id}\"]");
    let mut marked = vec![row(":not(:has(main :target))".into(), "overview")];
    let mut opened = Vec::new();
    for page in PAGES.iter() {
        let id = &page.id;
        let state = format!(":has(#{id}:target, #{id} :target, #part-{id} :target)");
        if !page.children.is_empty() {
            opened.push(format!("body{state} #nav-{id}"));
        }
        marked.push(row(state, id));
    }
    format!(
        "@media (scripting: none) {{\n{} {{ background: var(--sel); color: var(--onsel); font-weight: 600; }}\n\
         {} {{ display: block !important; }}\n}}\n",
        marked.join(",\n"),
        opened.join(",\n"),
    )
}

/// One captured screen as a standalone page: the site's terminal styling on a
/// dark ground, and nothing else.
///
/// This is the page `scripts/snap.sh` rasterises when a screen is wanted as a
/// picture, so the picture comes from the renderer the site uses rather than
/// from a second one that disagrees with the bytes the binary printed. The
/// overrides size the page to the screen: it has no window to fill, and a
/// scroll container in a screenshot is a cropped screen.
///
/// `None` when nothing was captured under `name`; the caller lists
/// [`crate::docs::fixtures::names`] and exits 2.
pub(crate) fn screen_page(name: &str) -> Option<String> {
    let screen = crate::docs::fixtures::screen(name)?;
    Some(format!(
        "<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n\
         <title>tasqx: {}</title>\n<style>\n:root {{\n{DARK_VARS}}}\n{}{TERMINAL}\n\
         html, body {{ background: var(--term); }}\n\
         body {{ width: max-content; }}\n\
         .term {{ margin: 0; border: 0; border-radius: 0; }}\n\
         .term .out {{ width: max-content; overflow: visible; }}\n\
         </style>\n</head>\n<body>\n<div class=\"term\">{}</div>\n</body>\n</html>\n",
        esc(name),
        RULES[0],
        super::term::out_block(&crate::docs::ansi_html::render(screen)),
    ))
}
