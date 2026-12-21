use super::*;

/// The self-containment and well-formedness guards both pass on an
/// over-escaped page — `&lt;code&gt;` is valid HTML, it just renders the tag
/// as literal text to the reader. Eleven leads shipped that way. Only a
/// check on the *rendered* text catches it.
#[test]
fn no_markup_leaks_into_the_page_as_visible_text() {
    let doc = generate();
    // Only tag names that cannot double as a prose placeholder. `<p>` is out:
    // it is the value placeholder in `--project <p>`, and `<addr>`/`<ref>`/`<n>`
    // are the same kind of thing — those must STAY escaped.
    for tag in ["code", "em", "strong", "pre"] {
        let leaked = format!("&lt;{tag}&gt;");
        assert!(
            !doc.contains(&leaked),
            "escaped <{tag}> tag renders as literal text to the reader"
        );
    }
    assert!(
        !doc.contains("&lt;a href"),
        "escaped <a href> renders as literal text"
    );
    assert!(
        doc.contains("&lt;addr&gt;"),
        "prose placeholders must stay escaped"
    );
}

/// Everything outside a `<pre>` or a `<code>`: the document's own markup,
/// with the terminal text it quotes taken out.
///
/// The distinction [`docs_page_is_self_contained`] needs. A URL the browser
/// would *act on* lives in an attribute or a tag; a URL inside a code block
/// is a character sequence the reader copies into a shell, and the browser
/// never looks at it.
fn outside_code(doc: &str) -> String {
    let mut out = String::with_capacity(doc.len());
    let mut rest = doc;
    // The *earlier* of the two openers, not the first one that happens to
    // be present: taking `<pre` when a `<code>` comes before it would copy
    // that code span into the output.
    while let Some(i) = [rest.find("<pre"), rest.find("<code")]
        .into_iter()
        .flatten()
        .min()
    {
        let (before, tail) = rest.split_at(i);
        out.push_str(before);
        let close = if tail.starts_with("<pre") {
            "</pre>"
        } else {
            "</code>"
        };
        rest = match tail.find(close) {
            Some(j) => &tail[j + close.len()..],
            // An unterminated block: keep the tail rather than hide it.
            None => break,
        };
    }
    out.push_str(rest);
    out
}

/// The whole promise of the file: it opens anywhere, offline, forever. Any
/// external reference — a CDN script, a web font, a remote image — breaks it.
///
/// **Scheme URLs are judged by where they sit, not by their spelling.** The
/// guide used to refuse the string `https://` anywhere in the document,
/// which is a proxy for the property that matters and stopped being an
/// honest one when `docs/wiki/Getting-Started.md` became a page: its install
/// commands are `curl -fsSL https://…/install.sh | sh`, and a command with
/// its scheme filed off is not a shorter command, it is a wrong one. A URL
/// inside a `<pre>`/`<code>` is text the reader copies; the file still makes
/// no request, and every *href* is checked separately by
/// [`every_link_is_an_internal_anchor`], which is the rule that keeps a link
/// from leaving the file. Outside those blocks — in an attribute, a tag or
/// the inline CSS and JS — a scheme URL is still refused.
#[test]
fn docs_page_is_self_contained() {
    let doc = generate();
    // The stripper is load-bearing, so it is checked before it is trusted:
    // an attribute must survive it and a code block must not.
    assert!(
        outside_code("<a href=\"https://cdn.example\">x</a>").contains("https://"),
        "the stripper hides an attribute — this guard would pass on a CDN link"
    );
    assert!(
        !outside_code("<pre class=\"cmd\"><code>curl https://x | sh</code></pre>")
            .contains("https://"),
        "the stripper does not remove quoted terminal text"
    );
    let chrome = outside_code(&doc);
    assert!(
        !chrome.contains("http://"),
        "contains an http:// reference outside a code block"
    );
    assert!(
        !chrome.contains("https://"),
        "contains an https:// reference outside a code block"
    );
    assert!(!doc.contains("src="), "contains src= (an external asset)");
    assert!(!doc.contains("@import"), "contains a CSS @import");
    assert!(!doc.contains("url("), "contains a CSS url() reference");
    assert!(!doc.contains("//fonts."), "contains a font host");
    assert!(
        !doc.contains("integrity="),
        "contains an SRI attr — implies a CDN"
    );
    assert!(
        !doc.contains("<link"),
        "contains a <link> (stylesheet/font/icon)"
    );
    assert!(!doc.contains("<iframe"), "contains an <iframe>");
}

/// Every `href` must be an in-page anchor. This is the rule `report --html`
/// enforces by having no links at all; the guide has links, so it has to check
/// them one by one instead.
#[test]
fn every_link_is_an_internal_anchor() {
    let doc = generate();
    for (i, _) in doc.match_indices("href=\"") {
        let rest = &doc[i + 6..];
        let end = rest.find('"').expect("an href must be terminated");
        let target = &rest[..end];
        assert!(
            target.starts_with('#'),
            "external link `{target}` — the guide must not reference anything off-file"
        );
        assert!(target.len() > 1, "empty anchor href");
    }
}

/// Every anchor lands on an id that is really in the document.
///
/// [`every_link_is_an_internal_anchor`] proves a link stays inside the
/// file; this proves it arrives somewhere. The two are different failures
/// and only one of them was checked. It matters most for the pages built
/// from `docs/wiki`: those links were written as `Finding-Tasks.md#tasqx-why`
/// against GitHub's heading anchors and are rewritten by
/// [`markdown`] into `#wiki-finding-tasks--tasqx-why` — a rewrite whose
/// failure mode is silent, because a hash naming nothing simply leaves the
/// reader where they were. A renamed heading breaks it, and renaming a
/// heading is an ordinary edit to a prose file.
#[test]
fn every_anchor_resolves_to_an_id_in_the_document() {
    let doc = generate();
    let mut ids: Vec<&str> = Vec::new();
    for (i, _) in doc.match_indices("id=\"") {
        let rest = &doc[i + 4..];
        let end = rest.find('"').expect("an id must be terminated");
        ids.push(&rest[..end]);
    }
    let mut checked = 0usize;
    let mut dangling: Vec<&str> = Vec::new();
    for (i, _) in doc.match_indices("href=\"#") {
        let rest = &doc[i + 7..];
        let end = rest.find('"').expect("an href must be terminated");
        let target = &rest[..end];
        checked += 1;
        if !ids.contains(&target) {
            dangling.push(target);
        }
    }
    dangling.sort_unstable();
    dangling.dedup();
    assert!(
        dangling.is_empty(),
        "anchors pointing at no id in the document: {dangling:?}"
    );
    // Floor: the scan must see the cross-page links the wiki pages carry,
    // or a change to the markup leaves this walking an empty document.
    assert!(
        checked > 120,
        "only {checked} anchors scanned — this guard is checking almost nothing"
    );
}

/// Exactly one well-formed document, with its CSS and JS inline.
#[test]
fn docs_page_is_one_well_formed_document() {
    let doc = generate();
    assert!(doc.starts_with("<!doctype html>"));
    assert!(doc.trim_end().ends_with("</html>"));
    assert_eq!(doc.matches("<html").count(), 1);
    assert_eq!(doc.matches("</html>").count(), 1);
    assert_eq!(doc.matches("<style>").count(), 1, "CSS is inline, once");
    assert_eq!(doc.matches("<script>").count(), 1, "JS is inline, once");
    assert_eq!(doc.matches("<script").count(), 1, "no second script tag");
}

/// Both colour schemes, same as the report.
#[test]
fn docs_page_has_both_color_schemes() {
    let doc = generate();
    assert!(doc.contains(":root {"), "light scheme root vars");
    assert!(
        doc.contains("@media (prefers-color-scheme: dark)"),
        "dark scheme"
    );
    assert!(doc.matches("--bg:").count() >= 2, "--bg for both schemes");
}

/// Wide content must scroll inside its own box. Both mechanisms must be present
/// or a long table drags the whole page sideways on a phone.
#[test]
fn wide_content_scrolls_in_its_own_container() {
    let doc = generate();
    assert!(
        doc.contains(".tw { overflow-x: auto;"),
        "table wrapper scrolls"
    );
    assert!(doc.contains("overflow-x: auto"), "pre blocks scroll");
    // Every table is wrapped in the scroller.
    assert_eq!(
        doc.matches("<table class=\"grid\">").count(),
        doc.matches("<div class=\"tw\">").count(),
        "a table is not wrapped in a scroll container"
    );
}

/// The page must be substantial — a guard against a refactor quietly rendering
/// an empty shell that still passes every structural assertion above.
#[test]
fn docs_page_has_real_content() {
    let doc = generate();
    assert!(
        doc.len() > 40_000,
        "the guide is suspiciously small: {} bytes",
        doc.len()
    );
    assert!(
        doc.matches("class=\"snip\"").count() >= 25,
        "too few worked examples"
    );
}

/// Both reference pages use the two-column template, more than once each.
/// One use is an accident; two is the template being the shape of the page.
#[test]
fn both_reference_pages_use_the_two_column_template() {
    for (name, page) in [("api", page_api()), ("mcp", page_mcp())] {
        assert!(
            page.matches("<section class=\"ref\"").count() >= 2,
            "the {name} page uses the reference template {} time(s)",
            page.matches("<section class=\"ref\"").count()
        );
        assert!(
            page.contains("class=\"tabstrip\""),
            "the {name} page has no code tabs"
        );
    }
}

/// Every id the document defines is unique.
///
/// Not pedantry: the sidebar search jumps with `getElementById`, `:target`
/// is the no-JavaScript page fallback, and both silently pick the first of
/// a pair. A second `id="api"` would send half the guide's links to the
/// wrong place with every structural guard still green.
#[test]
fn every_id_in_the_document_is_unique() {
    let doc = generate();
    let mut seen: Vec<&str> = Vec::new();
    let mut dupes: Vec<&str> = Vec::new();
    for (i, _) in doc.match_indices("id=\"") {
        let rest = &doc[i + 4..];
        let end = rest.find('"').expect("an id must be terminated");
        let id = &rest[..end];
        if seen.contains(&id) {
            dupes.push(id);
        } else {
            seen.push(id);
        }
    }
    assert!(dupes.is_empty(), "duplicate ids: {dupes:?}");
    assert!(seen.len() > 20, "suspiciously few ids: {}", seen.len());
}

/// Light or dark is the reader's system preference and nothing else: one
/// palette per scheme, and no stored override to emit a third copy of a
/// palette for.
#[test]
fn the_palette_follows_the_system_scheme_alone() {
    let doc = generate();
    assert!(doc.contains("@media (prefers-color-scheme: dark)"));
    assert!(!doc.contains("data-theme"), "a theme override is back");
    assert_eq!(doc.matches("color-scheme: dark;").count(), 1);
    assert_eq!(doc.matches("color-scheme: light;").count(), 1);
}

/// Every reach for `localStorage` is inside a `try`.
///
/// On a `file://` document — how this guide is opened — a browser set to
/// block site data throws on the *property access*, before any method is
/// called. An unguarded read at the top of the script takes the whole page
/// down to a blank screen, and the feature it was serving is a remembered
/// tab. Two call sites, both wrapped, and nothing else may touch it.
#[test]
fn stored_preferences_never_take_the_page_down() {
    let js = SCRIPT;
    assert_eq!(
        js.matches("localStorage").count(),
        2,
        "localStorage is reached outside readStore/writeStore"
    );
    assert!(js.contains("try { return window.localStorage.getItem"));
    assert!(js.contains("try { window.localStorage.setItem"));
    // Both helpers swallow the failure rather than rethrowing it.
    assert!(
        js.matches("catch (e)").count() >= 2,
        "a storage helper rethrows"
    );
}

/// Every cell of every `table.grid` the site renders — the builders' and
/// the markdown pages' alike — names its column in `data-label` (for the
/// stacked phone layout) and in `headers` (for assistive tech, which
/// keeps a visually hidden `thead` instead of a `display: none` one — PR
/// #61 review). A cell without either is a bare value with no name.
#[test]
fn every_grid_cell_is_labelled_with_its_column_header() {
    fn text(html: &str) -> String {
        let mut out = String::new();
        let mut tag = false;
        for c in html.chars() {
            match c {
                '<' => tag = true,
                '>' => tag = false,
                _ if !tag => out.push(c),
                _ => {}
            }
        }
        out.trim().to_string()
    }
    let doc = generate();
    let mut cells = 0usize;
    let mut all_th_ids: Vec<&str> = Vec::new();
    for table in doc.split("<table class=\"grid\">").skip(1) {
        let table = table.split("</table>").next().expect("a closed table");
        let (head, body) = table.split_once("</thead>").expect("a table head");
        let mut headers: Vec<String> = Vec::new();
        let mut th_ids: Vec<&str> = Vec::new();
        for th in head.split("<th ").skip(1) {
            let (open, rest) = th.split_once('>').expect("a closed th open tag");
            let id = open
                .split_once("id=\"")
                .and_then(|(_, r)| r.split('"').next())
                .unwrap_or_else(|| panic!("a th with no id: <th {open}>"));
            th_ids.push(id);
            headers.push(text(rest.split("</th>").next().unwrap_or(rest)));
        }
        all_th_ids.extend(&th_ids);
        for row in body.split("<tr>").skip(1) {
            for (i, td) in row.split("<td").skip(1).enumerate() {
                let label = td
                    .split_once("data-label=\"")
                    .filter(|(before, _)| !before.contains('>'))
                    .and_then(|(_, rest)| rest.split('"').next())
                    .unwrap_or_else(|| panic!("an unlabelled cell under {headers:?}: <td{td}"));
                assert!(!label.is_empty(), "an empty label under {headers:?}");
                // A backtick span a builder forgot to run through
                // `describe`/`md` shows up as a literal backtick.
                assert!(
                    !td.contains('`'),
                    "a raw backtick in a cell under {headers:?}: <td{td}"
                );
                assert_eq!(
                    Some(label),
                    headers.get(i).map(String::as_str),
                    "cell {i} is labelled for the wrong column: <td{td}"
                );
                let headers_attr = td
                    .split_once("headers=\"")
                    .filter(|(before, _)| !before.contains('>'))
                    .and_then(|(_, rest)| rest.split('"').next())
                    .unwrap_or_else(|| {
                        panic!("a cell with no headers attribute under {headers:?}: <td{td}")
                    });
                assert_eq!(
                    Some(headers_attr),
                    th_ids.get(i).copied(),
                    "cell {i}'s headers attribute names the wrong th: <td{td}"
                );
                cells += 1;
            }
        }
    }
    assert!(cells > 500, "only {cells} grid cells checked");
    let unique: std::collections::HashSet<&&str> = all_th_ids.iter().collect();
    assert_eq!(
        unique.len(),
        all_th_ids.len(),
        "duplicate th ids across the site"
    );
    let (_, narrow) = doc
        .split_once("@media (max-width: 60rem) {")
        .expect("no narrow breakpoint");
    assert!(
        narrow.contains("table.grid td::before { content: attr(data-label);"),
        "a stacked cell does not show its label"
    );
    assert!(
        !narrow.contains("table.grid thead { display: none;"),
        "the header row is display:none, not just visually hidden, so a screen reader loses it too"
    );
}
