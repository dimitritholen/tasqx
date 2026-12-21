//! `tasqx docs`: the user guide, as ONE self-contained HTML file.
//!
//! One document with its stylesheet, its script, its logo and its icon inside,
//! and no request to anywhere: it opens from a temp path, a USB stick or a
//! machine without a network the same way. Light and dark follow
//! `prefers-color-scheme`. Every string that could contain markup goes through
//! [`crate::html::esc`].
//!
//! **Many pages without a server.** Each page is a `<section>` with a frozen
//! id. The stylesheet shows the one the address names, or the one holding the
//! heading it names, or the start page, so every page can be linked
//! (`docs.html#filters`) and the back button works with no script involved.
//!
//! **Nothing is said twice.** The pages of prose are the repository's own
//! markdown ([`markdown`]). The reference has one page per command, MCP tool,
//! API method and object, each built from the table the program itself reads:
//! clap and [`cmddoc`], the MCP roster, `tasqx_core::PARAMS` and
//! `response_docs`. A command, option, tool or method added without its text
//! fails the build. Screens are captured from the real binary, never typed.

pub mod ansi_html;
mod api_ref;
mod chrome;
mod cli_ref;
pub mod cmddoc;
mod finish;
pub mod fixtures;
mod generated;
mod grid;
mod ids;
mod json;
mod logo;
pub(crate) mod manual;
mod markdown;
mod mcp_ref;
mod methods;
mod obj_ref;
pub(crate) mod open;
mod pages;
mod params;
mod parts;
mod refs;
mod search;
mod style;
mod term;
#[cfg(test)]
mod tests;
mod verbs;

pub(crate) use markdown::wiki_source;
pub(crate) use style::screen_page;

/// Render the whole guide as one self-contained HTML string.
pub fn generate() -> String {
    let page = format!(
        "<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
         <title>tasqx documentation</title>\n\
         <meta name=\"description\" content=\"{description}\">\n\
         <link rel=\"icon\" href=\"{icon}\">\n<style>\n{css}</style>\n</head>\n<body>\n\
         {header}\n<div class=\"shell\">{nav}\n<main id=\"main\" tabindex=\"-1\">\n{pages}</main></div>\n\
         {search}\n<script>\n{script}\n</script>\n</body>\n</html>\n",
        description = "How to use tasqx, a local task manager for you and your coding agent.",
        icon = *logo::FAVICON,
        css = style::css(),
        header = chrome::header(),
        nav = chrome::nav(),
        pages = all_pages(),
        search = search::DIALOG,
        script = style::script(),
    );
    ids::add_moved(&page)
}

/// Every page in reading order. The pages under one page share a box with it,
/// which is how the stylesheet knows which part of the sidebar to open.
fn all_pages() -> String {
    let order = pages::reading_order();
    let mut at = 0;
    let mut next = |place: &str, id: &str, title: &str, body: &str| {
        let foot = chrome::neighbours(&order, at);
        at += 1;
        chrome::section([id, place, title], body, &foot)
    };
    let mut out = String::new();
    for page in pages::PAGES.iter() {
        let place = pages::group_title(page.group);
        out.push_str(&format!("<div id=\"part-{}\">\n", page.id));
        out.push_str(&next(place, &page.id, &page.title, &page.body));
        for leaf in page.children.iter().flat_map(|b| &b.pages) {
            out.push_str(&next(&page.title, &leaf.id, &leaf.title, &leaf.body));
        }
        out.push_str("</div>\n");
    }
    out
}
