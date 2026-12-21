use super::*;
use crate::docs::generate;

/// Regression, found by driving the real page over `file://`: navigation used
/// `history.pushState`, which throws a **SecurityError** on a `file://`
/// document (its origin is `null`) — the exact transport `tasqx docs` opens.
/// The symptom was quiet and nasty: the page still switched (the toggles ran
/// first), so it *looked* fine, but the URL never updated, which meant no deep
/// links and no back button — the one thing anchors are for. Navigation is
/// hash-driven now; nothing here may reach for the History API again.
#[test]
fn navigation_does_not_use_the_history_api() {
    let doc = generate();
    assert!(
        !doc.contains("pushState"),
        "pushState throws a SecurityError on file://, which is how `tasqx docs` opens the guide"
    );
    assert!(
        !doc.contains("replaceState"),
        "replaceState throws on file:// for the same reason"
    );
    assert!(
        !doc.contains("addEventListener('hashchange'"),
        "the page switch is the stylesheet's `:target`; a script reacting to the hash \
         is a second router"
    );
}

/// The hash picks the page with no script at all: the page it names, the
/// page holding what it names, or the first page when it names neither —
/// and the sidebar marks the same page by the same rule.
#[test]
fn the_stylesheet_switches_pages_on_the_hash() {
    let doc = generate();
    assert!(
        doc.contains(".page { display: none; }"),
        "every page shows at once"
    );
    assert!(
        doc.contains(
            ".page:target, .page:has(:target), main:not(:has(:target)) > .page:first-child {"
        ),
        "a hash, a heading's hash or no hash leaves no page showing"
    );
    assert!(
        !doc.contains(".js "),
        "a rule still waits on a class only the script used to set"
    );
    for pg in PAGES.iter() {
        assert!(
            doc.contains(&format!(
                "body:has(#{id}:target, #{id} :target) nav a[data-page=\"{id}\"]",
                id = pg.id
            )),
            "the sidebar never marks `{}` as the page on screen",
            pg.id
        );
    }
    assert!(doc.contains(&format!(
        "body:not(:has(main :target)) nav a[data-page=\"{}\"]",
        PAGES[0].id
    )));
}

/// Every page in the nav exists as a section, and vice versa — a nav link to a
/// missing page is a dead end the reader finds before we do.
#[test]
fn every_nav_link_has_a_page() {
    let doc = generate();
    for pg in PAGES.iter() {
        let id = &pg.id;
        assert!(
            doc.contains(&format!("id=\"{id}\"")),
            "no section for nav page `{id}`"
        );
        assert!(
            doc.contains(&format!("href=\"#{id}\"")),
            "no nav link to page `{id}`"
        );
    }
    assert_eq!(
        doc.matches("class=\"page\"").count(),
        PAGES.len(),
        "the number of rendered pages does not match PAGES"
    );
}

/// Every page is filed under a section that exists, and every section is
/// rendered — including the empty ones.
///
/// The empty half is the point. `guides` and `objects` have no pages yet,
/// and the cheap way to write [`nav`] is to iterate the pages and emit a
/// heading when the section changes — which silently drops a section
/// nobody has filled, so the day someone adds the first Guides page the
/// heading appears out of nowhere and nothing was ever watched failing. A
/// section with no pages must render its heading and say so.
#[test]
fn every_page_is_in_a_declared_section_and_every_section_renders() {
    let nav = nav();
    for pg in PAGES.iter() {
        assert!(
            SECTIONS.iter().any(|s| s.id == pg.section),
            "page `{}` names section `{}`, which is not in SECTIONS",
            pg.id,
            pg.section
        );
    }
    for sec in SECTIONS {
        assert!(
            nav.contains(&format!("data-section=\"{}\"", sec.id)),
            "section `{}` is not rendered in the sidebar",
            sec.id
        );
        assert!(
            nav.contains(sec.title),
            "section `{}` renders no heading",
            sec.id
        );
    }
    let empty: Vec<&str> = SECTIONS
        .iter()
        .filter(|s| !PAGES.iter().any(|p| p.section == s.id))
        .map(|s| s.id)
        .collect();
    // Every section has pages since the Objects section filled (#648), so
    // this compares zero with zero until a section is declared ahead of
    // its writing again — which is when it matters.
    assert_eq!(
        nav.matches("navsec-soon").count(),
        empty.len(),
        "an empty section ({empty:?}) renders no placeholder, so its heading is \
         followed by the next section's entries"
    );
}

/// The sidebar is the reading order, and prev/next walks the same line.
/// A page emitted in a different order than PAGES declares would give a
/// JavaScript-less reader one order and the Next link another.
#[test]
fn pages_are_emitted_in_sidebar_order() {
    let doc = generate();
    let mut at = 0usize;
    for pg in PAGES.iter() {
        let needle = format!("<section class=\"page\" id=\"{}\">", pg.id);
        let found = doc[at..]
            .find(&needle)
            .unwrap_or_else(|| panic!("page `{}` is out of PAGES order, or missing", pg.id));
        at += found + needle.len();
    }
    // Prev/next: every page but the first names its predecessor, and every
    // page but the last names its successor.
    for (i, pg) in PAGES.iter().enumerate() {
        let foot = page_close(&pg.id);
        assert_eq!(
            foot.contains("class=\"prev\""),
            i > 0,
            "page `{}` has the wrong prev link",
            pg.id
        );
        assert_eq!(
            foot.contains("class=\"next\""),
            i + 1 < PAGES.len(),
            "page `{}` has the wrong next link",
            pg.id
        );
        if i > 0 {
            assert!(
                foot.contains(&format!("href=\"#{}\"", PAGES[i - 1].id)),
                "page `{}` does not link back to `{}`",
                pg.id,
                PAGES[i - 1].id
            );
        }
    }
}

/// The search has no index to fall out of date: it queries the document.
#[test]
fn the_sidebar_search_reads_the_document_itself() {
    let doc = generate();
    assert!(
        doc.contains("'.page h3, .page h4, .page [data-param]'"),
        "the search does not scan headings and parameter rows"
    );
    assert!(
        doc.contains("id=\"navq\""),
        "no search input in the sidebar"
    );
    assert!(
        doc.contains("data-param=\""),
        "nothing carries data-param, so half the search matches nothing"
    );
    // Nothing may be fetched to make it work.
    assert!(!doc.contains("fetch("), "the search fetches something");
    assert!(
        !doc.contains("XMLHttpRequest"),
        "the search fetches something"
    );
}

/// The top bar cannot wrap, and on a small phone it sheds its subtitle.
///
/// Measured on a real 390px viewport, not a 390-wide crop of one: headless
/// Chrome on macOS clamps `--window-size` to 500px, so a screenshot at 390
/// is a 500px layout with the right edge cut off and *looks* broken while
/// the layout is fine. Driven over CDP with the metrics overridden, the
/// document's `scrollWidth` equals `innerWidth` on every page — but at
/// 320px the brand wrapped to three lines and spilled out of the bar,
/// because the bar has a FIXED height that `nav`'s and `.ref-code`'s
/// sticky offsets are measured from. Anything in it that can wrap moves
/// the whole page's idea of where the viewport starts.
#[test]
fn the_top_bar_cannot_wrap_out_of_its_own_height() {
    let doc = generate();
    assert!(
        doc.contains("header.top { position: sticky; top: 0; z-index: 40; height: 3.25rem;"),
        "the bar's height is what the sticky offsets below it are measured from"
    );
    let (_, brand) = doc.split_once(".brand {").expect("no brand rule");
    let brand = &brand[..brand.find('}').expect("unterminated brand rule")];
    assert!(
        brand.contains("white-space: nowrap"),
        "the brand can wrap and push itself out of a fixed-height bar: {brand}"
    );
    assert!(
        brand.contains("text-overflow: ellipsis") && brand.contains("min-width: 0"),
        "a nowrap brand that cannot shrink overflows instead: {brand}"
    );
    let (_, small) = doc
        .split_once("@media (max-width: 30rem) {")
        .expect("no small-phone breakpoint");
    assert!(
        small.contains(".brand .muted { display: none; }"),
        "the bar keeps its subtitle where there is no room for it"
    );
}

/// Under 60rem the sidebar is a drawer, and the button that opens it is
/// only visible there.
#[test]
fn the_sidebar_becomes_a_reachable_drawer_on_a_phone() {
    let doc = generate();
    let (_, narrow) = doc
        .split_once("@media (max-width: 60rem) {")
        .expect("no narrow breakpoint");
    assert!(
        doc.contains("#navtoggle { display: none;"),
        "the drawer button shows on a wide screen too"
    );
    assert!(
        narrow.contains("#navtoggle { display: block; }"),
        "nothing opens the drawer under 60rem"
    );
    assert!(
        narrow.contains("nav.open { display: block; }"),
        "the drawer has no open state"
    );
    assert!(
        narrow.contains(".ref-code { position: static; }"),
        "the sticky code column stays sticky in one column, where it overlaps"
    );
    assert!(
        doc.contains("<button id=\"navtoggle\""),
        "no drawer button in the top bar"
    );
}
