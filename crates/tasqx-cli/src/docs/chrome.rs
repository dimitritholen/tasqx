//! What surrounds a page's text: the top bar, the sidebar, a page's heading and
//! its previous and next links.

use super::logo;
use super::pages::{Branch, Page, GROUPS, PAGES};
use crate::html::esc;

#[cfg(test)]
mod tests;

const MAGNIFIER: &str = "<svg viewBox=\"0 0 16 16\" aria-hidden=\"true\">\
    <circle cx=\"7\" cy=\"7\" r=\"4.5\"/><path d=\"M10.5 10.5 14 14\"/></svg>";

/// The bar at the top. The menu is a disclosure, which opens and closes without
/// the script and leaves the address alone; the stylesheet shows the sidebar
/// while it is open. The search needs the script, which shows its button.
pub(super) fn header() -> String {
    format!(
        "<a class=\"skip\" href=\"#main\">Skip to the text</a>\
         <header class=\"bar\">\
           <a class=\"home\" href=\"#overview\" aria-label=\"tasqx documentation, start\">{logo}</a>\
           <button class=\"find\" type=\"button\" aria-label=\"Search the documentation\" hidden>\
             {MAGNIFIER}<span>Search the documentation</span><kbd>Ctrl K</kbd></button>\
           <span class=\"version\">Version {version}</span>\
           <details class=\"menu\"><summary aria-label=\"Menu\">\
             <svg viewBox=\"0 0 16 16\" aria-hidden=\"true\"><path d=\"M2 4.5h12M2 8h12M2 11.5h12\"/></svg></summary></details>\
         </header>",
        logo = logo::lockup(),
        version = esc(env!("CARGO_PKG_VERSION")),
    )
}

pub(super) fn nav() -> String {
    let mut out = String::from("<nav id=\"nav\" aria-label=\"Documentation\">");
    for group in GROUPS {
        out.push_str(&format!(
            "<details open><summary>{}</summary>",
            esc(group.title)
        ));
        for page in PAGES.iter().filter(|p| p.group == group.id) {
            out.push_str(&row(&page.id, &page.label));
            out.push_str(&subtree(page));
        }
        out.push_str("</details>");
    }
    out.push_str("</nav>");
    out
}

fn row(id: &str, label: &str) -> String {
    format!("<a class=\"navrow\" href=\"#{id}\">{label}</a>")
}

/// The rows of a page's children. The stylesheet shows them while the reader is
/// in that part of the guide ([`super::style::current_rules`]).
fn subtree(page: &Page) -> String {
    if page.children.is_empty() {
        return String::new();
    }
    let rows: String = page.children.iter().map(branch_rows).collect();
    format!("<div class=\"sub\" id=\"nav-{}\">{rows}</div>", page.id)
}

fn branch_rows(branch: &Branch) -> String {
    let rows: String = branch
        .pages
        .iter()
        .map(|leaf| row(&leaf.id, &esc(&leaf.label)))
        .collect();
    match &branch.heading {
        Some((id, title)) => format!("{}<div class=\"sub\">{rows}</div>", row(id, &esc(title))),
        None => rows,
    }
}

/// One page of the document. `data-in` is the part of the guide it is in, which
/// the search shows next to its title. The title of a reference page has an id,
/// from when each was a heading of one long page.
pub(super) fn section([id, place, title]: [&str; 3], body: &str, foot: &str) -> String {
    let heading_id = match id.split_once('-') {
        Some(("cli" | "api" | "mcp", _)) => format!(" id=\"h-{id}\""),
        _ => String::new(),
    };
    format!(
        "<section class=\"page\" id=\"{id}\" data-in=\"{}\"><div class=\"cols\"><div class=\"text\">\
         <h1{heading_id}>{}</h1>{body}{foot}</div></div></section>\n",
        esc(place),
        esc(title)
    )
}

/// The links to the pages before and after `at` in the reading order.
pub(super) fn neighbours(order: &[(&str, &str)], at: usize) -> String {
    let link = |name: &str, (id, title): &(&str, &str)| {
        format!(
            "<a class=\"{}\" href=\"#{id}\"><span>{name}</span>{}</a>",
            name.to_lowercase(),
            esc(title)
        )
    };
    let before = at.checked_sub(1).and_then(|i| order.get(i));
    let mut links = String::new();
    links.extend(before.map(|p| link("Previous", p)));
    links.extend(order.get(at + 1).map(|p| link("Next", p)));
    format!("<nav class=\"pn\" aria-label=\"Previous and next page\">{links}</nav>")
}
