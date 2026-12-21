//! The site's pages, the wiki and the guides, compiled in and rendered as
//! pages of the guide.
//!
//! `docs/wiki` and `docs/guides` are good prose that used to exist only on the
//! repository's web page, and `docs/site` holds the pages that used to be
//! built in Rust, one `push_str` at a time. They are the same thing the rest of
//! [`super`] is — pages of one self-contained HTML file — so they are
//! `include_str!`d here and rendered at *generation* time, rather than copied
//! into Rust string literals. One artifact, one source: editing a page changes
//! the site, and there is no second copy for the two to drift apart on.
//!
//! **The events are post-processed, not the HTML.** `pulldown-cmark` parses, but
//! what it would emit — `<h2>`, `<table>`, `<pre><code class="language-console">`
//! — is not this site's markup. The event stream is rewritten first, so a fence
//! becomes the site's `.snip` terminal block, a table its `table.grid` inside the
//! `.tw` scroller, and a heading an `h3`/`h4` with an id. Working on the event
//! stream rather than the produced string means no regex over HTML and no
//! second escaper: text still goes through the renderer's own escaping.
//!
//! **Every link is rewritten or the build stops.** A wiki page links to
//! `Memory.md` and `Finding-Tasks.md#tasqx-why`, which are file paths that mean
//! nothing inside a single HTML document. [`resolve`] turns each one into the
//! hash route of the page it became; a relative link naming neither a page nor a
//! known repository file is a **panic at generation time**, naming the file and
//! the link. The alternative — emitting it and hoping — is a dead link that only
//! a reader finds. External `http(s)` links cannot survive as links at all: the
//! file promises to reference nothing off itself, and `every_link_is_an_internal_anchor`
//! enforces it. They render as their own text with the URL in a `<code>` beside
//! it, which is what a reader needs and what a copy of the file keeps working.

use pulldown_cmark::{CodeBlockKind, CowStr, Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use std::collections::BTreeMap;
use std::sync::LazyLock;

use super::parts::{pre_plain, slug};
use crate::html::esc;

/// The site's own pages, in reading order: `(file, section, sidebar label)`.
///
/// Each one's id is its file name without `.md` — `filters.md` is
/// `#filters` — and those ids are **frozen**, as are the `#h-…` ids its
/// headings get ([`heading_prefix`]): they were the guide's hand-built pages
/// before they were markdown, and every link anyone shared is one of them.
/// The label is trusted markup (`&amp;`), shorter than the `# ` title the page
/// opens with.
const SITE: &[(&str, &str, &str, &str)] = &[
    (
        "overview.md",
        "get-started",
        "Overview",
        include_str!("../../../../docs/site/overview.md"),
    ),
    (
        "install.md",
        "get-started",
        "Install &amp; quickstart",
        include_str!("../../../../docs/site/install.md"),
    ),
    (
        "filters.md",
        "using",
        "Filter grammar",
        include_str!("../../../../docs/site/filters.md"),
    ),
];

/// Site pages that were folded into a wiki page (#699), so the sidebar lists one
/// page per topic: `(old page id, wiki file it joined)`.
///
/// The old ids are **frozen** like every page id: each is rendered as an empty
/// anchor at the top of the page it joined, and the stylesheet's
/// `.page:has(:target)` shows that page for a link to it. The sidebar lists the
/// wiki page alone.
const MERGED_PAGES: &[(&str, &str)] = &[
    ("scheduling", "Dates-Reminders-and-Recurrence.md"),
    ("reminders", "Dates-Reminders-and-Recurrence.md"),
    ("daemon", "Dashboard-and-Live-View.md"),
    ("data", "Import-and-Export.md"),
    ("themes", "Settings-and-Themes.md"),
];

/// The `#h-…` heading ids of those pages, frozen by D226:
/// `(old id, wiki file, slug of the heading that now carries it)`.
///
/// A heading whose slug appears here also carries the old id, as an empty
/// anchor inside it, so a shared link scrolls to the same words it always did.
const MERGED_HEADINGS: &[(&str, &str, &str)] = &[
    (
        "h-the-four-date-fields",
        "Dates-Reminders-and-Recurrence.md",
        "the-four-date-fields",
    ),
    (
        "h-what-you-can-write",
        "Dates-Reminders-and-Recurrence.md",
        "what-you-can-write",
    ),
    (
        "h-the-rules-that-resolve-ambiguity",
        "Dates-Reminders-and-Recurrence.md",
        "the-rules-that-resolve-ambiguity",
    ),
    (
        "h-a-leading-hyphen-needs-no-escaping",
        "Dates-Reminders-and-Recurrence.md",
        "a-leading-hyphen-needs-no-escaping",
    ),
    (
        "h-estimates",
        "Dates-Reminders-and-Recurrence.md",
        "estimates",
    ),
    (
        "h-recurrence",
        "Dates-Reminders-and-Recurrence.md",
        "recurrence",
    ),
    (
        "h-missed-occurrences-collapse",
        "Dates-Reminders-and-Recurrence.md",
        "missed-occurrences-collapse",
    ),
    (
        "h-month-end--precisely",
        "Dates-Reminders-and-Recurrence.md",
        "month-end--precisely",
    ),
    (
        "h-the-two-forms",
        "Dates-Reminders-and-Recurrence.md",
        "the-two-forms",
    ),
    (
        "h-who-delivers-them",
        "Dates-Reminders-and-Recurrence.md",
        "who-delivers-them",
    ),
    (
        "h-it-fires-exactly-once",
        "Dates-Reminders-and-Recurrence.md",
        "it-fires-exactly-once",
    ),
    (
        "h-delivery-never-fails",
        "Dates-Reminders-and-Recurrence.md",
        "delivery-never-fails",
    ),
    (
        "h-firing-one-by-hand",
        "Dates-Reminders-and-Recurrence.md",
        "firing-one-by-hand",
    ),
    (
        "h-one-shot-or-daemon-",
        "Dashboard-and-Live-View.md",
        "one-shot-or-daemon-",
    ),
    (
        "h-socket-addresses",
        "Dashboard-and-Live-View.md",
        "socket-addresses",
    ),
    ("h-running-it", "Dashboard-and-Live-View.md", "running-it"),
    ("h-watch", "Dashboard-and-Live-View.md", "tasqx-watch"),
    ("h-export", "Import-and-Export.md", "tasqx-export"),
    (
        "h-filtered-exports-and-dependency-edges",
        "Import-and-Export.md",
        "filtered-exports-and-dependency-edges",
    ),
    (
        "h-what-a-document-carries",
        "Import-and-Export.md",
        "what-a-document-carries",
    ),
    ("h-import", "Import-and-Export.md", "tasqx-import"),
    (
        "h-a-field-the-schema-does-not-name-is-rejected",
        "Import-and-Export.md",
        "a-field-the-schema-does-not-name-is-rejected",
    ),
    (
        "h-a-dangling-edge-is-rejected--not-repaired",
        "Import-and-Export.md",
        "a-dangling-edge-is-rejected--not-repaired",
    ),
    ("h-recipes", "Import-and-Export.md", "recipes"),
    ("h-themes", "Settings-and-Themes.md", "themes"),
    (
        "h-reports",
        "Reports-and-Charts.md",
        "grouping-and-what-counts",
    ),
    ("h-charts", "Reports-and-Charts.md", "chart-samples"),
    (
        "h-the-html-report",
        "Reports-and-Charts.md",
        "the-html-report",
    ),
];

/// The wiki, in reading order — the order the sidebar lists them under
/// "Using tasqx" and the order prev/next walks.
///
/// Literal paths, one per file, because `include_str!` takes a literal: there
/// is no glob that could quietly stop covering a file. The guard
/// [`tests::every_markdown_file_is_embedded_or_deliberately_not`] lists the
/// directory at test time and fails on anything here that is not on disk, or on
/// disk and not here.
const WIKI: &[(&str, &str)] = &[
    (
        "Getting-Started.md",
        include_str!("../../../../docs/wiki/Getting-Started.md"),
    ),
    (
        "Projects.md",
        include_str!("../../../../docs/wiki/Projects.md"),
    ),
    (
        "Adding-and-Editing-Tasks.md",
        include_str!("../../../../docs/wiki/Adding-and-Editing-Tasks.md"),
    ),
    (
        "Finding-Tasks.md",
        include_str!("../../../../docs/wiki/Finding-Tasks.md"),
    ),
    (
        "Working-on-Tasks.md",
        include_str!("../../../../docs/wiki/Working-on-Tasks.md"),
    ),
    (
        "Dependencies.md",
        include_str!("../../../../docs/wiki/Dependencies.md"),
    ),
    (
        "Dates-Reminders-and-Recurrence.md",
        include_str!("../../../../docs/wiki/Dates-Reminders-and-Recurrence.md"),
    ),
    (
        "Dashboard-and-Live-View.md",
        include_str!("../../../../docs/wiki/Dashboard-and-Live-View.md"),
    ),
    (
        "Reports-and-Charts.md",
        include_str!("../../../../docs/wiki/Reports-and-Charts.md"),
    ),
    ("Memory.md", include_str!("../../../../docs/wiki/Memory.md")),
    ("Notes.md", include_str!("../../../../docs/wiki/Notes.md")),
    (
        "AI-Agents-and-Automation.md",
        include_str!("../../../../docs/wiki/AI-Agents-and-Automation.md"),
    ),
    (
        "Import-and-Export.md",
        include_str!("../../../../docs/wiki/Import-and-Export.md"),
    ),
    (
        "Syncing-Between-Machines.md",
        include_str!("../../../../docs/wiki/Syncing-Between-Machines.md"),
    ),
    (
        "Settings-and-Themes.md",
        include_str!("../../../../docs/wiki/Settings-and-Themes.md"),
    ),
    (
        "Shell-Completion.md",
        include_str!("../../../../docs/wiki/Shell-Completion.md"),
    ),
];

/// The guides, in reading order: the ones a person runs first, then the ones
/// about driving tasqx from an agent.
const GUIDES: &[(&str, &str)] = &[
    (
        "feature-development.md",
        include_str!("../../../../docs/guides/feature-development.md"),
    ),
    (
        "personal-gtd.md",
        include_str!("../../../../docs/guides/personal-gtd.md"),
    ),
    (
        "standup-reporting.md",
        include_str!("../../../../docs/guides/standup-reporting.md"),
    ),
    (
        "ai-agent-workflow.md",
        include_str!("../../../../docs/guides/ai-agent-workflow.md"),
    ),
    (
        "agent-starter-prompt.md",
        include_str!("../../../../docs/guides/agent-starter-prompt.md"),
    ),
    (
        "self-improving-agent.md",
        include_str!("../../../../docs/guides/self-improving-agent.md"),
    ),
    (
        "token-accounting.md",
        include_str!("../../../../docs/guides/token-accounting.md"),
    ),
    (
        "writing-a-connector.md",
        include_str!("../../../../docs/guides/writing-a-connector.md"),
    ),
];

/// One wiki page's markdown, by file name — what `tasqx manual` renders its
/// topics from, so the terminal and the site read the same file.
///
/// Panics on a name that is not in [`WIKI`]: the manual's topic table names
/// literals, so a miss is a typo there.
pub(crate) fn wiki_source(file: &str) -> &'static str {
    WIKI.iter()
        .find(|(f, _)| *f == file)
        .map(|(_, src)| *src)
        .unwrap_or_else(|| panic!("`{file}` is not a page of docs/wiki"))
}

/// Markdown files that exist and are deliberately **not** pages, with the
/// reason. Named rather than skipped silently, so the guard below still fails
/// the day a new file lands with nobody having decided anything about it.
const NOT_A_PAGE: &[(&str, &str)] = &[(
    "Home.md",
    "The wiki's front page is a table of contents for a site that has no \
     sidebar: forty rows of `command → page` links, plus four paragraphs \
     (task references, `--json`, exit codes, nothing is destroyed) that the \
     Commands page already documents from the code rather than from prose. \
     Here the sidebar lists every page and the reference pages are generated, \
     so rendering it would be a second, hand-maintained index of the same \
     guide — the drift this file exists to refuse.",
)];

/// A page of the guide whose body came from a markdown file.
pub(super) struct MdPage {
    /// The hash route: `wiki-finding-tasks`, `guide-token-accounting`.
    pub(super) id: String,
    /// The [`super::pages::SECTIONS`] entry it is filed under.
    pub(super) section: &'static str,
    /// The file's `# ` heading, raw (the caller escapes it).
    pub(super) title: String,
    /// The sidebar entry, as markup: [`SITE`]'s label, or the title escaped.
    pub(super) label: String,
    /// The rendered body, **without** the title: [`super::chrome::page_open`] emits the
    /// `h2`, so a page has exactly one.
    pub(super) body: String,
}

/// Every markdown page, rendered once.
///
/// Rendering parses every embedded file, and does it once per process rather
/// than once per [`super::pages::PAGES`] lookup — `page_open` and the sidebar both walk the
/// table, and `generate` is called by three tests on top of the binary.
pub(super) static PAGES: LazyLock<Vec<MdPage>> = LazyLock::new(build);

fn build() -> Vec<MdPage> {
    let ids = id_map();
    let mut out = Vec::with_capacity(SITE.len() + WIKI.len() + GUIDES.len());
    for (file, section, label, src) in SITE {
        let id = site_id(file).to_string();
        let (title, body) = render(&id, file, src, &ids);
        out.push(MdPage {
            id,
            section,
            title,
            label: (*label).to_string(),
            body,
        });
    }
    for (section, prefix, table) in [("using", "wiki", WIKI), ("guides", "guide", GUIDES)] {
        for (file, src) in table {
            let id = page_id(prefix, file);
            let (title, mut body) = render(&id, file, src, &ids);
            // A page that absorbed site pages answers to their old ids.
            for (old, _) in MERGED_PAGES.iter().filter(|(_, f)| *f == *file) {
                body.insert_str(0, &format!("<span id=\"{old}\"></span>"));
            }
            out.push(MdPage {
                id,
                section,
                label: esc(&title),
                title,
                body,
            });
        }
    }
    out
}

/// File name → the id of the page it became. Built before any rendering,
/// because a page links forward as often as back.
fn id_map() -> BTreeMap<&'static str, String> {
    let mut map = BTreeMap::new();
    for (file, ..) in SITE {
        map.insert(*file, site_id(file).to_string());
    }
    for (prefix, table) in [("wiki", WIKI), ("guide", GUIDES)] {
        for (file, _) in table {
            map.insert(*file, page_id(prefix, file));
        }
    }
    map
}

/// `filters.md` → `filters`: a [`SITE`] page's id is its file name.
fn site_id(file: &str) -> &str {
    file.strip_suffix(".md")
        .unwrap_or_else(|| panic!("`{file}` is not a markdown file"))
}

fn is_site(page_id: &str) -> bool {
    SITE.iter().any(|(file, ..)| site_id(file) == page_id)
}

/// What a heading's slug is prefixed with to make its id: `h-` on a [`SITE`]
/// page, whose headings shipped as `#h-…` and are frozen; the page id and
/// `--` everywhere else, so two pages may both carry a `## tasqx why`.
fn heading_prefix(page_id: &str) -> String {
    if is_site(page_id) {
        "h-".to_string()
    } else {
        format!("{page_id}--")
    }
}

/// `("wiki", "Finding-Tasks.md")` → `wiki-finding-tasks`.
fn page_id(prefix: &str, file: &str) -> String {
    let stem = file
        .strip_suffix(".md")
        .unwrap_or_else(|| panic!("`{file}` is not a markdown file"));
    format!("{prefix}-{}", stem.to_ascii_lowercase())
}

// ============================================================================
// Rendering
// ============================================================================

/// Render one file: its `# ` title, and the body HTML under it.
fn render(
    page_id: &str,
    file: &str,
    src: &str,
    ids: &BTreeMap<&'static str, String>,
) -> (String, String) {
    let mut opts = Options::empty();
    opts.insert(Options::ENABLE_TABLES);
    let events: Vec<Event> = Parser::new_ext(src, opts).collect();

    let mut out: Vec<Event> = Vec::with_capacity(events.len());
    let mut title: Option<String> = None;
    // The `# ` heading is the page title and is dropped from the body; while
    // this is set, inline text is collected into `title` instead of emitted.
    let mut in_title = false;
    let mut heading_tags: Vec<&'static str> = Vec::new();
    // What to emit when a link closes: `</a>` for a rewritten one, the URL for
    // an external one, nothing for a link that became plain text.
    let mut link_closers: Vec<String> = Vec::new();
    // The open table's column headers, and where a body cell is: each `<td>`
    // carries its header as `data-label`, which is what a phone shows once
    // the row stacks into a card, and each `<th>`/`<td>` pair carries a
    // matching id/`headers` for assistive tech (the builders' `table_owned`
    // does both the same way — PR #61 review). `page_id` already makes the
    // id unique to this page, so a per-page counter is enough to make it
    // unique to this table too.
    let mut labels: Vec<String> = Vec::new();
    let mut header_ids: Vec<String> = Vec::new();
    let mut table_n = 0usize;
    let mut in_body = false;
    let mut col = 0usize;

    // A site page opens on a lead paragraph, the way the hand-built pages it
    // replaced did: the first block under the title, if it is a paragraph.
    let mut lead = is_site(page_id);
    let mut in_lead = false;

    // The screen a `<!-- fixture: NAME -->` comment names for the next fence.
    let mut fixture: Option<String> = None;

    let mut i = 0;
    while i < events.len() {
        // The title is collected, not emitted: everything between `# ` and its
        // end belongs to the page's `h2`, which `page_open` draws.
        if in_title {
            match &events[i] {
                Event::Text(t) | Event::Code(t) => {
                    title.as_mut().expect("a title is open").push_str(t);
                }
                Event::End(TagEnd::Heading(_)) => in_title = false,
                _ => {}
            }
            i += 1;
            continue;
        }
        match &events[i] {
            Event::Start(Tag::Paragraph) if lead => {
                lead = false;
                in_lead = true;
                out.push(html("<p class=\"lead\">".to_string()));
            }
            Event::End(TagEnd::Paragraph) if in_lead => {
                in_lead = false;
                out.push(html("</p>".to_string()));
            }
            Event::Start(Tag::Heading { level, .. }) => {
                if *level != HeadingLevel::H1 {
                    lead = false;
                }
                if *level == HeadingLevel::H1 {
                    assert!(
                        title.is_none(),
                        "{file}: a second `# ` heading — the first one is the page title, \
                         so the rest of the file must start at `## `"
                    );
                    title = Some(String::new());
                    in_title = true;
                } else {
                    let end = heading_end(&events, i, file);
                    let text = inline_text(&events[i + 1..end]);
                    let anchor = format!("{}{}", heading_prefix(page_id), slug(&text));
                    let tag = shifted(*level);
                    // `unique` is applied to the whole id, not the slug, so two
                    // pages may both have a "tasqx why" heading.
                    let anchor = unique(anchor, &out);
                    out.push(html(format!("<{tag} id=\"{anchor}\">")));
                    // The `#h-…` ids this heading inherited from a site page
                    // that merged into this one: empty anchors, same place.
                    let slug = slug(&text);
                    for (old, ..) in MERGED_HEADINGS
                        .iter()
                        .filter(|(_, f, s)| *f == file && *s == slug)
                    {
                        out.push(html(format!("<span id=\"{old}\"></span>")));
                    }
                    heading_tags.push(tag);
                }
            }
            Event::End(TagEnd::Heading(_)) => {
                let tag = heading_tags.pop().expect("headings are balanced");
                out.push(html(format!("</{tag}>")));
            }

            Event::Start(Tag::Link { dest_url, .. }) => match resolve(file, page_id, dest_url, ids)
            {
                Target::Anchor(href) => {
                    out.push(html(format!("<a href=\"{href}\">")));
                    link_closers.push("</a>".to_string());
                }
                Target::External(url) => {
                    link_closers.push(format!(" (<code>{}</code>)", esc(&url)));
                }
                Target::Text => link_closers.push(String::new()),
            },
            Event::End(TagEnd::Link) => {
                let close = link_closers.pop().expect("links are balanced");
                if !close.is_empty() {
                    out.push(html(close));
                }
            }

            Event::Start(Tag::CodeBlock(kind)) => {
                lead = false;
                let lang = match kind {
                    CodeBlockKind::Fenced(info) => {
                        info.split(',').next().unwrap_or("").trim().to_string()
                    }
                    CodeBlockKind::Indented => String::new(),
                };
                let (text, next) = code_text(&events, i, file);
                out.push(html(match fixture.take() {
                    Some(name) => fixture_block(&name, &text),
                    None => code_block(&lang, &text),
                }));
                i = next;
                continue;
            }

            // The site's table: the wrapper is what scrolls, so a wide table
            // never takes the page sideways. Only the outer tags are replaced —
            // the rows keep the renderer's own escaping.
            Event::Start(Tag::Table(_)) => {
                lead = false;
                out.push(html("<div class=\"tw\"><table class=\"grid\">".to_string()));
            }
            Event::End(TagEnd::Table) => {
                in_body = false;
                out.push(html("</tbody></table></div>".to_string()));
            }
            Event::Start(Tag::TableHead) => {
                labels.clear();
                let mut start = 0;
                for (j, ev) in events.iter().enumerate().skip(i + 1) {
                    match ev {
                        Event::Start(Tag::TableCell) => start = j + 1,
                        Event::End(TagEnd::TableCell) => {
                            labels.push(inline_text(&events[start..j]).trim().to_string());
                        }
                        Event::End(TagEnd::TableHead) => break,
                        _ => {}
                    }
                }
                let table_id = format!("{page_id}-tbl{table_n}");
                table_n += 1;
                header_ids = (0..labels.len())
                    .map(|n| format!("{table_id}-h{n}"))
                    .collect();
                col = 0;
                out.push(events[i].clone());
            }
            Event::End(TagEnd::TableHead) => {
                in_body = true;
                out.push(events[i].clone());
            }
            Event::Start(Tag::TableRow) => {
                col = 0;
                out.push(events[i].clone());
            }
            Event::Start(Tag::TableCell) if in_body => {
                let label = labels.get(col).map(String::as_str).unwrap_or_default();
                let hid = header_ids.get(col).map(String::as_str).unwrap_or_default();
                out.push(html(format!(
                    "<td data-label=\"{}\" headers=\"{hid}\">",
                    esc(label)
                )));
            }
            Event::End(TagEnd::TableCell) if in_body => {
                col += 1;
                out.push(html("</td>".to_string()));
            }
            Event::Start(Tag::TableCell) => {
                let hid = header_ids.get(col).map(String::as_str).unwrap_or_default();
                out.push(html(format!("<th id=\"{hid}\">")));
            }
            Event::End(TagEnd::TableCell) => {
                col += 1;
                out.push(html("</th>".to_string()));
            }

            Event::Start(Tag::BlockQuote(_)) => {
                lead = false;
                let (kind, tag, next) = callout_kind(&events, i);
                out.push(html(callout_open(kind, tag)));
                if next > i + 1 {
                    // The `**Note**` marker was consumed; the paragraph that
                    // carried it is the callout's own first paragraph.
                    out.push(Event::Start(Tag::Paragraph));
                    if let Some(Event::Text(t)) = events.get(next) {
                        out.push(Event::Text(CowStr::from(t.trim_start().to_string())));
                        i = next + 1;
                        continue;
                    }
                }
                i = next;
                continue;
            }
            Event::End(TagEnd::BlockQuote(_)) => out.push(html("</div>".to_string())),

            Event::Start(Tag::Image { dest_url, .. }) => panic!(
                "{file}: the image `{dest_url}` cannot be rendered — the guide is one file \
                 with no external requests, so it carries no images. Capture the terminal \
                 into a code fence instead."
            ),

            // Raw HTML in a source file is shown, not run: this document is
            // assembled from trusted builders and a markdown file is the one
            // input that a hand could put a `<script>` in.
            // The one comment that is read: `<!-- generated: NAME -->` is a
            // block the page cannot hold as text — a table or a grammar
            // rendered from the code it documents — and [`super::generated::generated`]
            // builds it. GitHub shows nothing there; an unknown name stops the
            // build, like an unresolved link.
            Event::Html(s) if s.trim().starts_with(GENERATED) => {
                lead = false;
                let name = s.trim()[GENERATED.len()..].trim_end_matches("-->").trim();
                out.push(html(super::generated::generated(name).unwrap_or_else(
                    || panic!("{file}: no generated block named `{name}`"),
                )));
            }
            // `<!-- fixture: NAME -->` above a ```console session: the site
            // shows the captured screen NAME in place of the typed output;
            // GitHub shows the typed excerpt. [`fixture_block`] draws it, and
            // `every_fixture_excerpt_is_in_its_capture` (tests/wiki/fixture_excerpts.rs) keeps
            // the excerpt a piece of the capture.
            Event::Html(s) if s.trim().starts_with(FIXTURE) => {
                fixture = Some(
                    s.trim()[FIXTURE.len()..]
                        .trim_end_matches("-->")
                        .trim()
                        .to_string(),
                );
            }
            Event::Html(s) | Event::InlineHtml(s) => out.push(Event::Text(s.clone())),

            other => out.push(other.clone()),
        }
        i += 1;
    }

    assert!(
        fixture.is_none(),
        "{file}: a `fixture:` comment with no code fence after it"
    );
    let mut body = String::new();
    pulldown_cmark::html::push_html(&mut body, out.into_iter());
    let title = title.unwrap_or_else(|| {
        panic!("{file}: no `# ` heading — the page title and its sidebar label come from it")
    });
    (title, body)
}

/// The marker of a [`super::generated::generated`] block.
const GENERATED: &str = "<!-- generated:";

/// The marker of a fence whose output is a captured screen.
const FIXTURE: &str = "<!-- fixture:";

/// A marked fence: its `$ ` lines, if any, are the command, and the typed
/// output gives way to the captured screen `name`. A fence with no command
/// (a `text` block, or a bare line of output) renders the capture alone.
fn fixture_block(name: &str, text: &str) -> String {
    let cmd: Vec<&str> = text.lines().filter_map(|l| l.strip_prefix("$ ")).collect();
    if cmd.is_empty() {
        return super::term::term_screen_bare(name);
    }
    super::term::term_screen(&cmd.join("\n"), name)
}

/// An already-built fragment of the site's own markup, handed to the renderer
/// as-is. Everything reaching this is built by [`super`]'s escaping helpers.
fn html(s: String) -> Event<'static> {
    Event::Html(CowStr::from(s))
}

/// The index of the `End(Heading)` that closes the heading opened at `i`.
fn heading_end(events: &[Event], i: usize, file: &str) -> usize {
    events[i + 1..]
        .iter()
        .position(|e| matches!(e, Event::End(TagEnd::Heading(_))))
        .map(|p| i + 1 + p)
        .unwrap_or_else(|| panic!("{file}: an unterminated heading"))
}

/// The text of a run of inline events, for a heading's anchor.
fn inline_text(events: &[Event]) -> String {
    let mut out = String::new();
    for ev in events {
        match ev {
            Event::Text(t) | Event::Code(t) => out.push_str(t),
            Event::SoftBreak | Event::HardBreak => out.push(' '),
            _ => {}
        }
    }
    out
}

/// Keep an id unique within the page by appending `-1`, `-2`, … the way GitHub
/// does. Two `## tasqx why` headings on one page would otherwise give the
/// document two `id="…"` of the same name, and every jump would pick the first.
fn unique(anchor: String, out: &[Event]) -> String {
    let taken = |a: &str| {
        let needle = format!(" id=\"{a}\">");
        out.iter()
            .any(|e| matches!(e, Event::Html(h) if h.ends_with(&needle)))
    };
    if !taken(&anchor) {
        return anchor;
    }
    (1..)
        .map(|n| format!("{anchor}-{n}"))
        .find(|a| !taken(a))
        .expect("an unbounded range always yields a free name")
}

/// `##` was the file's second level and the page's `h2` is its title, so every
/// level moves down one to land on the site's type scale.
fn shifted(level: HeadingLevel) -> &'static str {
    match level {
        HeadingLevel::H1 => "h2",
        HeadingLevel::H2 => "h3",
        HeadingLevel::H3 => "h4",
        HeadingLevel::H4 => "h5",
        HeadingLevel::H5 | HeadingLevel::H6 => "h6",
    }
}

/// The text of the code block opened at `i`, and the index just past its end.
fn code_text(events: &[Event], i: usize, file: &str) -> (String, usize) {
    let mut text = String::new();
    let mut j = i + 1;
    loop {
        match events.get(j) {
            Some(Event::Text(t)) => text.push_str(t),
            Some(Event::End(TagEnd::CodeBlock)) => return (text, j + 1),
            Some(other) => panic!("{file}: unexpected {other:?} inside a code fence"),
            None => panic!("{file}: an unterminated code fence"),
        }
        j += 1;
    }
}

/// A fence, as the site draws it: `console` is a terminal, everything else is a
/// plain block labelled with its language.
fn code_block(lang: &str, text: &str) -> String {
    let text = text.trim_end_matches('\n');
    match lang {
        "console" => console_block(text),
        "" => pre_plain(text),
        other => pre_lang(other, text),
    }
}

/// A ```console fence as one or more of the site's command blocks.
///
/// The wiki writes a fence two ways. Most are commands to run, one per line and
/// no prompt, which is one snippet with no output. A few show a session: a
/// `$ ` line is the command, the lines under it are what it printed. A second
/// `$ ` line after output starts a new block rather than appending to the first
/// command, because the output between them belongs to the command above it.
fn console_block(text: &str) -> String {
    let lines: Vec<&str> = text.split('\n').collect();
    if !lines.iter().any(|l| l.starts_with("$ ")) {
        return super::term::snippet(text, "");
    }
    let mut out = String::new();
    let mut cmd: Vec<&str> = Vec::new();
    let mut output: Vec<&str> = Vec::new();
    for line in lines {
        match line.strip_prefix("$ ") {
            Some(rest) => {
                if !output.is_empty() {
                    flush(&mut out, &mut cmd, &mut output);
                }
                cmd.push(rest);
            }
            None => output.push(line),
        }
    }
    flush(&mut out, &mut cmd, &mut output);
    out
}

fn flush(out: &mut String, cmd: &mut Vec<&str>, output: &mut Vec<&str>) {
    let printed = output.join("\n");
    let printed = printed.trim_matches('\n');
    if cmd.is_empty() {
        // Output with no command above it: terminal text, not a session.
        if !printed.is_empty() {
            out.push_str(&super::term::term_block(&esc(printed)));
        }
    } else {
        out.push_str(&super::term::snippet(&cmd.join("\n"), printed));
    }
    cmd.clear();
    output.clear();
}

/// [`super::parts::pre_plain`] with the fence's language on it, so a JSON block is not
/// silently the same thing as a block of output.
fn pre_lang(lang: &str, text: &str) -> String {
    format!(
        "<pre class=\"plain\" data-lang=\"{}\"><code>{}</code></pre>",
        esc(lang),
        esc(text),
    )
}

/// The opening half of [`super::parts::note`] (or its `warn`/`Careful` twin), for a blockquote
/// whose own paragraphs are the body. Kept identical to them by
/// [`tests::a_callout_opens_the_same_way_the_pages_own_callouts_do`].
fn callout_open(kind: &str, tag: &str) -> String {
    format!("<div class=\"callout {kind}\"><span class=\"tag\">{tag}</span>")
}

/// Which callout a blockquote becomes, and the index of the next event to
/// render.
///
/// A blockquote is the markdown for an aside, and the site draws asides as
/// callouts. `> **Warning** …` (or `**Careful**`) is the louder one; anything
/// else is a note. A leading marker is consumed — it is the label the callout
/// already prints — which is what moves the returned index past it.
fn callout_kind(events: &[Event], i: usize) -> (&'static str, &'static str, usize) {
    const NOTE: (&str, &str) = ("note", "Note");
    let plain = (NOTE.0, NOTE.1, i + 1);
    let marked = matches!(
        (
            events.get(i + 1),
            events.get(i + 2),
            events.get(i + 3),
            events.get(i + 4),
        ),
        (
            Some(Event::Start(Tag::Paragraph)),
            Some(Event::Start(Tag::Strong)),
            Some(Event::Text(_)),
            Some(Event::End(TagEnd::Strong)),
        )
    );
    if !marked {
        return plain;
    }
    let Some(Event::Text(word)) = events.get(i + 3) else {
        unreachable!("the shape was matched above");
    };
    let word = word.trim().trim_end_matches([':', '.', '!']).to_lowercase();
    match word.as_str() {
        "warning" | "careful" => ("warn", "Careful", i + 5),
        "note" => (NOTE.0, NOTE.1, i + 5),
        _ => plain,
    }
}

// ============================================================================
// Links
// ============================================================================

/// Where a markdown link ends up.
enum Target {
    /// An in-page anchor, including the leading `#`.
    Anchor(String),
    /// Off the file: the text stays, the URL rides beside it in a `<code>`.
    External(String),
    /// A file in the repository with no page here: the link text, unlinked.
    Text,
}

/// Files in the repository that a guide links to and that are not pages of this
/// guide. Each one's link text already names the path, so dropping the link
/// costs a reader nothing; inventing a page for it would cost them a wrong one.
const REPO_FILES_WITHOUT_A_PAGE: &[&str] = &[
    "../../.claude/skills/tasqx-workflow/SKILL.md",
    "../../.claude/skills/retro/SKILL.md",
];

fn resolve(file: &str, page_id: &str, dest: &str, ids: &BTreeMap<&'static str, String>) -> Target {
    if dest.starts_with("http://") || dest.starts_with("https://") {
        return Target::External(dest.to_string());
    }
    if let Some(anchor) = dest.strip_prefix('#') {
        // A site page's ids are the document's own (`h-…`, `cli-dashboard`),
        // so its anchor is one already. Anywhere else a heading's id carries
        // the page id, so the link must too.
        return Target::Anchor(if is_site(page_id) {
            dest.to_string()
        } else {
            format!("#{page_id}--{anchor}")
        });
    }
    let (path, anchor) = match dest.split_once('#') {
        Some((p, a)) => (p, Some(a)),
        None => (dest, None),
    };
    let name = path.rsplit('/').next().unwrap_or(path);
    if let Some(id) = ids.get(name) {
        return Target::Anchor(match anchor {
            Some(a) => format!("#{}{a}", heading_prefix(id)),
            None => format!("#{id}"),
        });
    }
    if name == "README.md" {
        // The README's job here is the Overview page's job there.
        return Target::Anchor("#overview".to_string());
    }
    if let Some((_, why)) = NOT_A_PAGE.iter().find(|(f, _)| *f == name) {
        panic!(
            "{file}: the link `{dest}` points at `{name}`, which is deliberately not a \
             page of this guide: {why}"
        );
    }
    if REPO_FILES_WITHOUT_A_PAGE.contains(&path) {
        return Target::Text;
    }
    panic!(
        "{file}: the link `{dest}` names neither a page of the guide nor a file in \
         REPO_FILES_WITHOUT_A_PAGE. Add the target to WIKI/GUIDES, or name it there \
         with the reason it has no page — a link that is emitted unresolved is a dead \
         one only a reader finds."
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    use std::fs;
    use std::path::{Path, PathBuf};

    fn docs_dir(which: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../docs")
            .join(which)
    }

    fn on_disk(which: &str) -> BTreeSet<String> {
        let names: BTreeSet<String> = fs::read_dir(docs_dir(which))
            .expect("the docs directory exists")
            .map(|e| e.expect("a readable dir entry").path())
            .filter(|p| p.extension().is_some_and(|x| x == "md"))
            .map(|p| {
                p.file_name()
                    .expect("a file has a name")
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        // Floor: an empty listing must not read as "everything is embedded".
        // `docs/site` keeps only the pages with no wiki twin (#699).
        let floor = if which == "site" { 3 } else { 7 };
        assert!(
            names.len() >= floor,
            "docs/{which} holds only {} markdown files — where did the rest go?",
            names.len()
        );
        names
    }

    /// The whole point of a compiled-in table: it can go stale, and a file
    /// nobody embedded is a page the site silently does not have.
    ///
    /// Both directions. A file on disk that is neither embedded nor named in
    /// [`NOT_A_PAGE`] fails, and so does a table row whose file is gone — the
    /// second one is a compile error first (`include_str!`), but only for as
    /// long as the row keeps naming the same path.
    #[test]
    fn every_markdown_file_is_embedded_or_deliberately_not() {
        let mut declared: BTreeSet<String> = WIKI.iter().map(|(f, _)| (*f).to_string()).collect();
        for (f, _) in NOT_A_PAGE {
            declared.insert((*f).to_string());
        }
        assert_eq!(
            declared,
            on_disk("wiki"),
            "docs/wiki and the WIKI/NOT_A_PAGE tables disagree"
        );
        let guides: BTreeSet<String> = GUIDES.iter().map(|(f, _)| (*f).to_string()).collect();
        assert_eq!(
            guides,
            on_disk("guides"),
            "docs/guides and the GUIDES table disagree"
        );
        let site: BTreeSet<String> = SITE.iter().map(|(f, ..)| (*f).to_string()).collect();
        assert_eq!(
            site,
            on_disk("site"),
            "docs/site and the SITE table disagree"
        );
    }

    /// Every file on disk is embedded verbatim — the table's second column is
    /// the file, not a paraphrase of it that an edit could leave behind.
    #[test]
    fn the_embedded_text_is_the_file_on_disk() {
        let site: Vec<(&str, &str)> = SITE.iter().map(|(f, _, _, src)| (*f, *src)).collect();
        for (which, table) in [("wiki", WIKI), ("guides", GUIDES), ("site", &site[..])] {
            for (file, src) in table {
                let path = docs_dir(which).join(file);
                let disk = fs::read_to_string(&path).expect("the embedded file is readable");
                assert_eq!(&disk, *src, "{file} is embedded from somewhere else");
            }
        }
    }

    #[test]
    fn a_page_id_is_the_file_name() {
        assert_eq!(page_id("wiki", "Finding-Tasks.md"), "wiki-finding-tasks");
        assert_eq!(
            page_id("wiki", "AI-Agents-and-Automation.md"),
            "wiki-ai-agents-and-automation"
        );
        assert_eq!(
            page_id("guide", "token-accounting.md"),
            "guide-token-accounting"
        );
    }

    /// A heading's id is the site's one slug. The wiki's own links are written
    /// against GitHub's scheme, which agrees with it wherever a heading carries
    /// no punctuation but spaces and dashes — every heading a link names today;
    /// `every_anchor_resolves_to_an_id_in_the_document` is what catches the
    /// first link that names one that does not.
    #[test]
    fn heading_ids_are_the_sites_one_slug() {
        let (_, body) = render_one(
            "wiki-x",
            "# T\n\n## tasqx report --outcomes\n\n## Work it, one task at a time\n",
        );
        assert!(
            body.contains("id=\"wiki-x--tasqx-report---outcomes\""),
            "{body}"
        );
        assert!(
            body.contains("id=\"wiki-x--work-it--one-task-at-a-time\""),
            "{body}"
        );
    }

    fn render_one(id: &str, src: &str) -> (String, String) {
        let ids = id_map();
        render(id, "test.md", src, &ids)
    }

    #[test]
    fn the_title_is_the_h1_and_it_leaves_the_body() {
        let (title, body) = render_one("wiki-x", "# Finding Tasks\n\nProse.\n");
        assert_eq!(title, "Finding Tasks");
        assert!(
            !body.contains("Finding Tasks"),
            "the title is in the body: {body}"
        );
        assert!(body.contains("<p>Prose.</p>"));
    }

    /// `##` is the page's first *section*, and the page's `h2` is its title —
    /// so the levels move down one or the sections compete with the title.
    #[test]
    fn heading_levels_shift_down_one_and_carry_a_prefixed_id() {
        let (_, body) = render_one("wiki-x", "# T\n\n## tasqx why\n\n### Deeper\n");
        assert!(
            body.contains("<h3 id=\"wiki-x--tasqx-why\">tasqx why</h3>"),
            "{body}"
        );
        assert!(
            body.contains("<h4 id=\"wiki-x--deeper\">Deeper</h4>"),
            "{body}"
        );
    }

    /// Two headings of the same name on one page would give the document two
    /// ids alike, and every jump would land on the first.
    #[test]
    fn a_repeated_heading_gets_a_distinct_id() {
        let (_, body) = render_one("wiki-x", "# T\n\n## tasqx why\n\n## tasqx why\n");
        assert!(body.contains("id=\"wiki-x--tasqx-why\""), "{body}");
        assert!(body.contains("id=\"wiki-x--tasqx-why-1\""), "{body}");
    }

    #[test]
    fn a_link_to_another_page_becomes_that_pages_hash_route() {
        let (_, body) = render_one("wiki-x", "# T\n\nSee [Memory](Memory.md).\n");
        assert!(
            body.contains("<a href=\"#wiki-memory\">Memory</a>"),
            "{body}"
        );
    }

    #[test]
    fn a_link_to_a_heading_carries_the_pages_prefix() {
        let (_, body) = render_one("wiki-x", "# T\n\n[why](Finding-Tasks.md#tasqx-why)\n");
        assert!(
            body.contains("<a href=\"#wiki-finding-tasks--tasqx-why\">why</a>"),
            "{body}"
        );
    }

    /// `../guides/…`, `../wiki/…`, `docs/wiki/…`: the directory prefix is the
    /// repository's layout, which the one-file guide does not have.
    #[test]
    fn a_link_through_a_directory_finds_the_same_page() {
        for dest in [
            "../guides/ai-agent-workflow.md",
            "docs/guides/ai-agent-workflow.md",
            "ai-agent-workflow.md",
        ] {
            let (_, body) = render_one("wiki-x", &format!("# T\n\n[a]({dest})\n"));
            assert!(
                body.contains("href=\"#guide-ai-agent-workflow\""),
                "{dest} → {body}"
            );
        }
    }

    #[test]
    fn a_link_inside_the_page_is_prefixed_too() {
        let (_, body) = render_one("wiki-projects", "# T\n\n[use](#tasqx-use)\n");
        assert!(
            body.contains("href=\"#wiki-projects--tasqx-use\""),
            "{body}"
        );
    }

    #[test]
    fn the_readme_becomes_the_overview_page() {
        let (_, body) = render_one("wiki-x", "# T\n\n[README](../../README.md)\n");
        assert!(body.contains("href=\"#overview\""), "{body}");
    }

    /// The file references nothing off itself, so an external link cannot stay
    /// a link. The reader still gets the address.
    #[test]
    fn an_external_link_becomes_text_with_its_url_beside_it() {
        let (_, body) = render_one(
            "wiki-x",
            "# T\n\n[MCP](https://modelcontextprotocol.io) is it.\n",
        );
        assert!(!body.contains("<a "), "an external href survived: {body}");
        assert!(
            body.contains("MCP (<code>https://modelcontextprotocol.io</code>)"),
            "{body}"
        );
    }

    #[test]
    fn a_repo_file_with_no_page_keeps_its_text_and_loses_its_link() {
        let (_, body) = render_one(
            "guide-x",
            "# T\n\n[`SKILL.md`](../../.claude/skills/tasqx-workflow/SKILL.md)\n",
        );
        assert!(!body.contains("<a "), "{body}");
        assert!(body.contains("<code>SKILL.md</code>"), "{body}");
    }

    /// Nothing dangles silently: a relative link nobody decided about stops the
    /// build, naming the file and the link.
    #[test]
    #[should_panic(expected = "names neither a page of the guide")]
    fn an_unknown_relative_link_is_a_build_time_panic() {
        render_one("wiki-x", "# T\n\n[gone](Nowhere.md)\n");
    }

    /// A link to a file that was *decided* against says so, rather than
    /// reading as a file nobody has embedded yet.
    #[test]
    #[should_panic(expected = "deliberately not a page")]
    fn a_link_to_a_file_that_is_not_a_page_says_why() {
        render_one("wiki-x", "# T\n\n[home](Home.md)\n");
    }

    #[test]
    #[should_panic(expected = "carries no images")]
    fn an_image_is_a_build_time_panic() {
        render_one("wiki-x", "# T\n\n![shot](../img/dash.png)\n");
    }

    /// A ```console fence of bare commands is one command block, prompt drawn
    /// by the page rather than typed into the file.
    #[test]
    fn a_console_fence_of_commands_is_one_snippet() {
        let html = console_block("tasqx init work\ntasqx add Buy milk");
        assert_eq!(html.matches("class=\"snip\"").count(), 1, "{html}");
        assert!(
            html.contains("tasqx init work\ntasqx add Buy milk"),
            "{html}"
        );
        assert!(!html.contains("class=\"out\""), "invented output: {html}");
    }

    /// A session — `$ cmd` then what it printed — is the command block with its
    /// output, and a second command after output starts a second block.
    #[test]
    fn a_console_session_splits_into_command_and_output() {
        let html = console_block("$ tasqx why 42\n#42  Ship it\n\n$ tasqx next\n#42");
        assert_eq!(html.matches("class=\"snip\"").count(), 2, "{html}");
        assert!(
            html.contains("<pre class=\"cmd\"><code>tasqx why 42</code></pre>"),
            "{html}"
        );
        assert!(html.contains("#42  Ship it"), "{html}");
        assert!(
            !html.contains("$ tasqx"),
            "the prompt is drawn, not copied: {html}"
        );
    }

    #[test]
    fn a_fenced_language_labels_a_plain_block() {
        let html = code_block("json", "{\"a\": 1}\n");
        assert!(html.contains("data-lang=\"json\""), "{html}");
        assert!(html.contains("class=\"plain\""), "{html}");
        assert!(html.contains("{&quot;a&quot;: 1}"), "escaped: {html}");
    }

    #[test]
    fn an_unlabelled_fence_is_a_plain_block() {
        let html = code_block("", "PROJECT  CLOSED\nwork  4\n");
        assert_eq!(html, pre_plain("PROJECT  CLOSED\nwork  4"));
    }

    /// A table is the site's grid inside the scroller, or a wide one takes the
    /// whole page sideways on a phone.
    #[test]
    fn a_table_is_the_sites_grid_in_its_own_scroller() {
        let (_, body) = render_one("wiki-x", "# T\n\n| A | B |\n|---|---|\n| 1 | 2 |\n");
        assert!(
            body.contains("<div class=\"tw\"><table class=\"grid\">"),
            "{body}"
        );
        assert_eq!(
            body.matches("<div class=\"tw\">").count(),
            body.matches("<table").count()
        );
        assert!(body.contains("</tbody></table></div>"), "{body}");
        // The id is page-scoped so it stays unique across the whole
        // single-file site (PR #61 review); `headers` on the body cell below
        // points back at it for assistive tech.
        assert!(body.contains("<th id=\"wiki-x-tbl0-h0\">A</th>"), "{body}");
        assert!(
            body.contains("<td data-label=\"A\" headers=\"wiki-x-tbl0-h0\">1</td>"),
            "{body}"
        );
    }

    #[test]
    fn a_blockquote_is_a_callout() {
        let (_, body) = render_one("wiki-x", "# T\n\n> Mind the gap.\n");
        assert!(body.contains("<div class=\"callout note\">"), "{body}");
        assert!(body.contains("Mind the gap."), "{body}");
    }

    #[test]
    fn a_marked_blockquote_takes_its_tone_and_drops_the_marker() {
        let (_, body) = render_one("wiki-x", "# T\n\n> **Warning** it bites.\n");
        assert!(body.contains("<div class=\"callout warn\">"), "{body}");
        assert!(!body.contains("<strong>"), "the marker survived: {body}");
        assert!(body.contains("it bites."), "{body}");
    }

    /// Two spellings of one piece of markup drift. This one is checked against
    /// the page's own callout builder rather than restated.
    #[test]
    fn a_callout_opens_the_same_way_the_pages_own_callouts_do() {
        assert!(super::super::parts::note("x").starts_with(&callout_open("note", "Note")));
    }

    /// Raw HTML in a source file is shown as text, never as markup: these files
    /// are hand-edited, and this is the one input to the document that is not a
    /// builder in `docs.rs`.
    #[test]
    fn raw_html_in_a_file_is_rendered_as_text() {
        let (_, body) = render_one("wiki-x", "# T\n\n<script>alert(1)</script>\n");
        assert!(!body.contains("<script>"), "{body}");
        assert!(body.contains("&lt;script&gt;"), "{body}");
    }

    /// Every page renders, has a title, and is not empty — the cheapest check
    /// that every real file still parses.
    #[test]
    fn every_page_renders_with_a_title_and_a_body() {
        assert_eq!(PAGES.len(), SITE.len() + WIKI.len() + GUIDES.len());
        for p in PAGES.iter() {
            assert!(!p.title.trim().is_empty(), "{} has no title", p.id);
            assert!(
                p.body.len() > 200,
                "{} rendered {} bytes",
                p.id,
                p.body.len()
            );
            assert!(
                p.id.starts_with("wiki-") || p.id.starts_with("guide-") || is_site(&p.id),
                "unexpected page id {}",
                p.id
            );
        }
    }

    /// A site page's headings keep the `#h-…` ids they shipped with, its
    /// first paragraph is its lead, and its `#` links are the document's own.
    #[test]
    fn a_site_page_keeps_its_frozen_anchors_and_its_lead() {
        let (_, body) = render_one(
            "filters",
            "# T\n\nThe lead.\n\n## Work it, finish it\n\nProse, [the dashboard](#cli-dashboard).\n",
        );
        assert!(body.contains("<p class=\"lead\">The lead.</p>"), "{body}");
        assert!(
            body.contains("<h3 id=\"h-work-it--finish-it\">Work it, finish it</h3>"),
            "{body}"
        );
        assert!(
            body.contains("<p>Prose, "),
            "only the first paragraph leads: {body}"
        );
        assert!(body.contains("href=\"#cli-dashboard\""), "{body}");
    }

    /// A wiki page has no lead: its first paragraph renders as it always did.
    #[test]
    fn a_wiki_page_has_no_lead() {
        let (_, body) = render_one("wiki-x", "# T\n\nFirst.\n");
        assert!(body.contains("<p>First.</p>"), "{body}");
    }

    /// The marker comment becomes the block the code builds; any other
    /// comment is text, like any other raw HTML.
    #[test]
    fn a_generated_comment_becomes_its_block() {
        let (_, body) = render_one("wiki-x", "# T\n\n<!-- generated: filter-grammar -->\n");
        assert!(
            body.contains(&pre_plain(tasqx_core::filter::GRAMMAR)),
            "{body}"
        );
    }

    /// A fixture comment swaps the typed output for the capture, once.
    #[test]
    fn a_fixture_comment_renders_the_capture_for_the_next_fence_only() {
        let (_, body) = render_one(
            "wiki-x",
            "# T\n\n<!-- fixture: list -->\n```console\n$ tasqx list\ntyped excerpt\n```\n\n\
             ```console\n$ tasqx next\nplain\n```\n",
        );
        assert!(body.contains("pre class=\"term\""), "{body}");
        assert!(!body.contains("typed excerpt"), "{body}");
        assert!(body.contains("<pre class=\"out\"><code>plain"), "{body}");
    }

    /// A marked fence with no `$ ` line renders the capture with no command.
    #[test]
    fn a_fixture_fence_without_a_command_renders_the_capture_alone() {
        let (_, body) = render_one(
            "wiki-x",
            "# T\n\n<!-- fixture: list -->\n```text\ntyped excerpt\n```\n",
        );
        assert!(body.contains("pre class=\"term\""), "{body}");
        assert!(
            !body.contains("typed excerpt") && !body.contains("class=\"cmd\""),
            "{body}"
        );
    }

    #[test]
    #[should_panic(expected = "no captured screen named \"nope\"")]
    fn an_unknown_fixture_is_a_build_time_panic() {
        render_one(
            "wiki-x",
            "# T\n\n<!-- fixture: nope -->\n```console\n$ x\n```\n",
        );
    }

    #[test]
    #[should_panic(expected = "no generated block named `nope`")]
    fn an_unknown_generated_block_is_a_build_time_panic() {
        render_one("wiki-x", "# T\n\n<!-- generated: nope -->\n");
    }

    /// A link to a site page's heading lands on its `#h-…` id.
    #[test]
    fn a_link_to_a_site_pages_heading_uses_its_frozen_id() {
        let (_, body) = render_one("wiki-x", "# T\n\nSee [it](filters.md#the-grammar).\n");
        assert!(body.contains("href=\"#h-the-grammar\""), "{body}");
    }
}
