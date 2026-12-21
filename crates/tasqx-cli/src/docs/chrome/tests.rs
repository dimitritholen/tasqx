use super::*;
use crate::docs::pages::reading_order;
use crate::docs::tests::{attribute, doc, page};

/// The sidebar is the table of contents: every page once, in reading order.
#[test]
fn the_sidebar_lists_every_page_in_reading_order() {
    let nav = nav();
    let rows = attribute(&nav, "<a class=\"navrow\" href=\"#");
    let pages: Vec<&str> = reading_order().iter().map(|(id, _)| *id).collect();
    let listed: Vec<&str> = rows.into_iter().filter(|id| pages.contains(id)).collect();
    assert_eq!(listed, pages);
    let written = attribute(doc(), "<section class=\"page\" id=\"");
    assert_eq!(written, pages);
}

#[test]
fn every_page_links_the_one_before_it_and_the_one_after() {
    let order = reading_order();
    for (at, (id, _)) in order.iter().enumerate() {
        let page = page(id);
        let link =
            |class: &str, to: usize| format!("<a class=\"{class}\" href=\"#{}\">", order[to].0);
        assert_eq!(page.contains("class=\"previous\""), at > 0, "`{id}`");
        assert_eq!(
            page.contains("class=\"next\""),
            at + 1 < order.len(),
            "`{id}`"
        );
        assert!(
            at == 0 || page.contains(&link("previous", at - 1)),
            "`{id}`"
        );
        assert!(
            at + 1 == order.len() || page.contains(&link("next", at + 1)),
            "`{id}`"
        );
    }
}

/// Without the script there is no search, so its button starts hidden. The menu
/// needs none.
#[test]
fn what_needs_the_script_is_hidden_without_it() {
    let bar = header();
    assert!(bar.contains("<button class=\"find\"") && bar.contains(" hidden>"));
    assert!(bar.contains("<details class=\"menu\"><summary"));
    assert!(
        !doc().contains("class=\"copy\" type"),
        "a copy button that does nothing"
    );
}

/// A name for what a picture or a sign alone says.
#[test]
fn every_part_of_the_bar_has_a_name() {
    let bar = header();
    for name in [
        "Search the documentation",
        "Menu",
        "tasqx documentation, start",
    ] {
        assert!(bar.contains(&format!("aria-label=\"{name}\"")), "{name}");
    }
}

/// `#h-cli-add` named the heading when all commands were one page.
#[test]
fn a_reference_page_keeps_the_id_of_its_old_heading() {
    let html = section(["cli-add", "Commands", "tasqx add"], "", "");
    assert!(html.contains("<h1 id=\"h-cli-add\">tasqx add</h1>"));
    assert!(section(["filters", "Reference", "Filters"], "", "").contains("<h1>Filters</h1>"));
}
