//! What surrounds a page's text: the top bar, the sidebar, a page's title and
//! its previous and next links.

use super::markdown;
use super::pages::{PAGES, SECTIONS};
use crate::html::esc;

#[cfg(test)]
mod tests;

/// The top bar: the drawer toggle, the brand and the version.
///
/// Light or dark is the reader's system preference (`prefers-color-scheme` in
/// [`css`]), with no switch of its own to remember a second answer.
pub(super) fn header() -> String {
    format!(
        "<header class=\"top\">\
           <button id=\"navtoggle\" type=\"button\" aria-label=\"Toggle navigation\" \
             aria-expanded=\"false\">Menu</button>\
           <div class=\"brand\">tasqx <span class=\"muted\">user guide</span></div>\
           <div class=\"ver muted\">v{}</div>\
         </header>",
        esc(env!("CARGO_PKG_VERSION"))
    )
}

/// The sidebar: a search box, then one block per [`SECTIONS`] entry.
///
/// A section with no pages renders its heading and says so, rather than being
/// skipped. That is the point of declaring it — the reader can see that a
/// Guides section is coming, and the day a page lands under it nothing about
/// this function changes.
pub(super) fn nav() -> String {
    let mut tree = String::new();
    for sec in SECTIONS {
        let mut links = String::new();
        for pg in PAGES.iter().filter(|p| p.section == sec.id) {
            // `label` is a literal above and already entity-safe; ids are literals too.
            links.push_str(&format!(
                "<a href=\"#{id}\" data-page=\"{id}\">{label}</a>",
                id = pg.id,
                label = pg.label,
            ));
        }
        if links.is_empty() {
            links.push_str("<div class=\"navsec-soon\">Coming soon</div>");
        }
        tree.push_str(&format!(
            "<div class=\"navsec\" data-section=\"{id}\">\
               <div class=\"navsec-h\">{title}</div>{links}\
             </div>",
            id = sec.id,
            title = esc(sec.title),
        ));
    }
    format!(
        "<nav id=\"nav\" aria-label=\"Guide\">\
           <div class=\"navsearch\">\
             <input id=\"navq\" type=\"search\" autocomplete=\"off\" \
               placeholder=\"Search the guide\" aria-label=\"Search the guide\">\
           </div>\
           <div id=\"navhits\" class=\"navhits\" hidden></div>\
           <div id=\"navtree\">{tree}</div>\
         </nav>"
    )
}

/// Open a page section, titled from its [`PAGES`] row.
///
/// The title used to be passed in beside the id, which meant every page's `h2`
/// existed twice — once here, once in the table the sidebar and the prev/next
/// links read — with nothing comparing them. One source, and a page id that is
/// not in the table is a panic rather than an untitled section: both are bugs
/// in this file, and only one of them is visible.
pub(super) fn page_open(id: &str) -> String {
    let title = PAGES
        .iter()
        .find(|p| p.id == id)
        .unwrap_or_else(|| panic!("page `{id}` is not in PAGES"))
        .title
        .as_str();
    format!(
        "<section class=\"page\" id=\"{id}\"><h2>{}</h2>",
        esc(title)
    )
}

/// Close a page, appending prev/next links derived from [`PAGES`].
pub(super) fn page_close(id: &str) -> String {
    let idx = PAGES.iter().position(|p| p.id == id);
    let mut links = String::new();
    if let Some(i) = idx {
        if i > 0 {
            let p = &PAGES[i - 1];
            links.push_str(&format!(
                "<a class=\"prev\" href=\"#{id}\"><span class=\"pn-k\">Previous</span>\
                 <span class=\"pn-l\">{label}</span></a>",
                id = p.id,
                label = p.label,
            ));
        }
        if i + 1 < PAGES.len() {
            let n = &PAGES[i + 1];
            links.push_str(&format!(
                "<a class=\"next\" href=\"#{id}\"><span class=\"pn-k\">Next</span>\
                 <span class=\"pn-l\">{label}</span></a>",
                id = n.id,
                label = n.label,
            ));
        }
    }
    format!("<div class=\"pagenav\">{links}</div></section>")
}

/// A page whose body came from a markdown file: the same shell every other
/// page gets, around HTML [`markdown`] already built.
pub(super) fn page_markdown(md: &markdown::MdPage) -> String {
    let mut s = page_open(&md.id);
    s.push_str(&md.body);
    s.push_str(&page_close(&md.id));
    s
}
