use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use super::render::render;
use super::sources::{Source, NOT_A_PAGE};
use super::*;
use crate::docs::generated::generated;
use crate::docs::parts::pre_plain;

fn docs_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs")
}

fn on_disk(folder: &str) -> Vec<String> {
    let files = std::fs::read_dir(docs_dir().join(folder)).expect("the folder exists");
    files
        .map(|f| {
            f.expect("a readable entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .filter(|name| name.ends_with(".md"))
        .map(|name| format!("{folder}/{name}"))
        .collect()
}

/// A file nobody compiled in is a page the guide silently does not have.
#[test]
fn every_markdown_file_is_a_page_or_deliberately_not() {
    let pages = SOURCES.iter().map(|s| s.file);
    let declared: BTreeSet<&str> = pages.chain(NOT_A_PAGE.iter().map(|(f, _)| *f)).collect();
    let files: Vec<String> = ["wiki", "guides", "site"]
        .into_iter()
        .flat_map(on_disk)
        .collect();
    assert_eq!(declared, files.iter().map(String::as_str).collect());
    assert!(files.len() > 20, "only {} files found", files.len());
}

#[test]
fn the_compiled_text_is_the_file_on_disk() {
    for s in SOURCES {
        let disk = std::fs::read_to_string(docs_dir().join(s.file)).expect("a readable file");
        assert_eq!(disk, s.text, "{}", s.file);
    }
}

fn page_of(file: &'static str, text: &'static str) -> (String, String) {
    render(&Source {
        id: "x",
        group: "guide",
        label: "",
        file,
        text,
    })
}

/// The body of `text` under a title, as a page of the wiki.
fn body(text: &str) -> String {
    let text: &'static str = Box::leak(format!("# T\n\nThe lead.\n\n{text}\n").into_boxed_str());
    page_of("wiki/X.md", text).1
}

fn assert_has(html: &str, wanted: &[&str]) {
    for want in wanted {
        assert!(html.contains(want), "no {want} in {html}");
    }
}

#[test]
fn the_title_leaves_the_body_and_the_first_paragraph_leads() {
    let (title, body) = page_of("wiki/X.md", "# Finding tasks\n\nFirst.\n\nSecond.\n");
    assert_eq!(title, "Finding tasks");
    assert_eq!(body.trim(), "<p class=\"lead\">First.</p>\n<p>Second.</p>");
}

/// Shipped addresses are made this way, in the wiki and in `docs/site`.
#[test]
fn a_heading_keeps_the_id_it_shipped_with() {
    let body = body("## tasqx report --outcomes\n\n### Deeper, still\n\n### Deeper, still");
    assert_has(
        &body,
        &[
            "<h2 id=\"wiki-x--tasqx-report---outcomes\">tasqx report --outcomes</h2>",
            "<h3 id=\"wiki-x--deeper--still\">Deeper, still</h3>",
            "<h3 id=\"wiki-x--deeper--still-1\">",
        ],
    );
    let (_, body) = page_of("site/x.md", "# T\n\nLead.\n\n## Work it, finish it\n");
    assert_has(
        &body,
        &["<h2 id=\"h-work-it--finish-it\">Work it, finish it</h2>"],
    );
}

#[test]
fn a_link_between_files_is_a_link_between_pages() {
    for (dest, href) in [
        ("Memory.md", "#wiki-memory"),
        (
            "Finding-Tasks.md#tasqx-why",
            "#wiki-finding-tasks--tasqx-why",
        ),
        ("filters.md#the-grammar", "#h-the-grammar"),
        ("#tasqx-use", "#wiki-x--tasqx-use"),
        ("../guides/ai-agent-workflow.md", "#guide-ai-agent-workflow"),
        (
            "docs/guides/ai-agent-workflow.md",
            "#guide-ai-agent-workflow",
        ),
        ("../../README.md", "#overview"),
        ("https://github.com/o/r", "https://github.com/o/r"),
        (
            "../../.claude/skills/retro/SKILL.md",
            "https://github.com/dimitritholen/tasqx/blob/main/.claude/skills/retro/SKILL.md",
        ),
    ] {
        assert_has(
            &body(&format!("[a]({dest})")),
            &[&format!("<a href=\"{href}\">a</a>")],
        );
    }
    let (_, body) = page_of("site/x.md", "# T\n\n[a](#cli-dashboard)\n");
    assert_has(&body, &["href=\"#cli-dashboard\""]);
}

/// Nothing dangles in silence: a link nobody decided about stops the build.
#[test]
#[should_panic(expected = "names neither a page of the guide")]
fn an_unknown_link_stops_the_build() {
    body("[gone](Nowhere.md)");
}

#[test]
#[should_panic(expected = "deliberately not a page")]
fn a_link_to_a_file_that_is_no_page_says_why() {
    body("[home](Home.md)");
}

#[test]
#[should_panic(expected = "cannot be shown")]
fn an_image_stops_the_build() {
    body("![shot](../img/dash.png)");
}

#[test]
#[should_panic(expected = "no captured screen named")]
fn an_unknown_screen_stops_the_build() {
    body("<!-- fixture: nope -->\n```console\n$ x\n```");
}

#[test]
#[should_panic(expected = "no generated block named `nope`")]
fn an_unknown_generated_block_stops_the_build() {
    body("<!-- generated: nope -->");
}

#[test]
fn commands_in_a_fence_are_one_block() {
    let html = body("```console\ntasqx init work\ntasqx add Buy milk\n```");
    assert_eq!(html.matches("<pre class=\"cmd\"").count(), 1, "{html}");
    assert_eq!(html.matches("<span class=\"ln\">").count(), 2, "{html}");
    assert!(
        !html.contains("<pre class=\"out"),
        "invented output: {html}"
    );
}

/// The page draws the prompt, so that copying a command does not copy it.
#[test]
fn a_session_is_a_block_per_command_with_its_output() {
    let html = body("```console\n$ tasqx why 42\n#42  Ship it\n\n$ tasqx next\n#42\n```");
    assert_eq!(html.matches("<pre class=\"cmd\"").count(), 2, "{html}");
    assert_eq!(html.matches("<pre class=\"out").count(), 2, "{html}");
    assert!(
        html.contains("#42  Ship it") && !html.contains("$ tasqx"),
        "{html}"
    );
}

#[test]
fn any_other_fence_is_a_plain_block() {
    assert_has(
        &body("```json\n{\"a\": 1}\n```"),
        &[&pre_plain("{\"a\": 1}")],
    );
    assert_has(
        &body("```\nPROJECT  CLOSED\n```"),
        &[&pre_plain("PROJECT  CLOSED")],
    );
}

/// A fixture comment swaps the typed output for the capture, once. Without a
/// command in the fence the capture stands alone.
#[test]
fn a_fixture_comment_renders_the_capture_for_the_next_fence_only() {
    let fence = "```console\n$ tasqx list\ntyped excerpt\n```";
    let html = body(&format!("<!-- fixture: list -->\n{fence}\n\n{fence}"));
    assert_eq!(html.matches("typed excerpt").count(), 1, "{html}");
    assert_eq!(html.matches("class=\"slim").count(), 1, "{html}");
    let html = body("<!-- fixture: list -->\n```text\ntyped excerpt\n```");
    assert!(
        !html.contains("typed excerpt") && !html.contains("class=\"cmd\""),
        "{html}"
    );
}

#[test]
fn a_table_is_the_grid_with_the_names_a_phone_shows() {
    let html = body("| A | B | C |\n|---|---|---|\n| 1 | 2 | 3 |").replace('\n', "");
    assert_has(
        &html,
        &[
            "<table class=\"grid\"><thead><tr><th>A</th><th>B</th><th>C</th></tr></thead>",
            "<tr><td>1</td><td data-label=\"B\">2</td><td>3</td></tr></tbody></table>",
        ],
    );
}

#[test]
fn a_quotation_is_a_note() {
    assert_has(
        &body("> Mind the gap."),
        &["class=\"note\"", "Mind the gap."],
    );
}

/// The files are edited by hand, and this is the one input that is no builder.
#[test]
fn raw_html_in_a_file_is_text() {
    let html = body("<script>alert(1)</script>");
    assert!(
        !html.contains("<script>") && html.contains("&lt;script&gt;"),
        "{html}"
    );
}

#[test]
fn a_comment_can_ask_for_a_block_and_open_a_box() {
    let html = body("<!-- generated: filter-grammar -->");
    assert_has(&html, &[&generated("filter-grammar").expect("a block")]);
    let html = body("<!-- open: start -->\n\nIn it.\n\n<!-- close -->");
    assert_has(&html, &["<div class=\"start\">", "<p>In it.</p>", "</div>"]);
}

/// A step of the home page's session: the capture, then a note in plain words
/// under it, inside the list item it belongs to.
#[test]
fn a_captured_step_keeps_its_note_under_it() {
    let step = "1. <!-- fixture: first-init -->\n   ```console\n   $ tasqx init work\n   ```\n\n   A note.";
    let html = body(&format!(
        "<!-- open: session -->\n\n{step}\n\n<!-- close -->"
    ));
    let item = html.split_once("<li>").expect("a step").1;
    let (term, rest) = item
        .split_once("<p>A note.</p>")
        .expect("a note in the step");
    assert!(html.contains("<div class=\"session\">\n<ol>"), "{html}");
    assert_eq!(term.matches("class=\"term\"").count(), 1, "{term}");
    assert!(rest.trim_start().starts_with("</li>"), "{rest}");
}

#[test]
#[should_panic(expected = "a box is left open")]
fn a_box_nobody_closes_stops_the_build() {
    body("<!-- open: start -->");
}

#[test]
#[should_panic(expected = "wiki/X.md: no box named `strat`; the boxes are start,")]
fn a_box_nobody_defined_stops_the_build() {
    body("<!-- open: strat -->\n\n<!-- close -->");
}

#[test]
#[should_panic(expected = "wiki/X.md: a `close` comment with no open box")]
fn a_close_without_an_open_box_stops_the_build() {
    body("<!-- close -->");
}

#[test]
fn every_page_renders_with_a_title_and_a_body() {
    let pages = pages();
    assert_eq!(pages.len(), SOURCES.len());
    for page in pages {
        assert!(!page.title.trim().is_empty(), "{} has no title", page.id);
        assert!(
            page.body.len() > 200,
            "{} has {} bytes",
            page.id,
            page.body.len()
        );
    }
}
