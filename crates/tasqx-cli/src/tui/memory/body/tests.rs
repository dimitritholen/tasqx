//! How a doc body is laid out (D322).

use super::*;

#[test]
fn frontmatter_is_read_as_fields_not_printed_as_dashes() {
    let lines = doc_lines(
        "---\nname: vh-mcp\ndescription: \"The MCP server standard\"\n---\n# Why\nBecause.",
        60,
        true,
    );
    let text: Vec<String> = lines
        .iter()
        .map(|l| l.iter().map(|(_, t)| t.as_str()).collect())
        .collect();
    assert!(!text.iter().any(|l| l.trim() == "---"), "{text:?}");
    assert!(
        text[0].starts_with("name") && text[0].contains("vh-mcp"),
        "{text:?}"
    );
    assert!(
        text[1].contains("The MCP server standard") && !text[1].contains('"'),
        "{text:?}"
    );
    assert!(lines.iter().any(|l| l
        .iter()
        .any(|(ink, t)| *ink == Ink::Heading(1) && t == "Why")));
}

/// CRLF regression: a Windows-authored doc's fence lines end `\r\n`
/// (CI runs on Windows), and must read exactly like a Unix one rather
/// than being missed as a fence at all and printed with its dashes.
#[test]
fn a_crlf_frontmatter_fence_is_read_as_fields_too() {
    let lines = doc_lines("---\r\nname: deploy\r\n---\r\nBody.", 60, true);
    let text: Vec<String> = lines
        .iter()
        .map(|l| l.iter().map(|(_, t)| t.as_str()).collect())
        .collect();
    assert!(!text.iter().any(|l| l.trim() == "---"), "{text:?}");
    assert!(
        text[0].starts_with("name") && text[0].contains("deploy"),
        "{text:?}"
    );
}

/// A colonless line inside the fence (a YAML list item, a folded block
/// scalar's continuation) is a value with no key — read as plain text at
/// the same indent, not dropped (the review finding that caught
/// `flatten`'s own first cut silently discarding these).
#[test]
fn a_colonless_frontmatter_line_reads_as_text_not_a_dropped_line() {
    let lines = doc_lines("---\ntags:\n  - kubernetes\n---\nBody.", 60, true);
    let text: Vec<String> = lines
        .iter()
        .map(|l| l.iter().map(|(_, t)| t.as_str()).collect())
        .collect();
    assert!(
        text.iter().any(|l| l.contains("kubernetes")),
        "a colonless frontmatter line must still be rendered: {text:?}"
    );
}

#[test]
fn a_bullet_hangs_and_its_markers_are_read_not_printed() {
    let lines = doc_lines(
        "- a **strong** point with `code` that runs long enough to wrap onto a second line",
        32,
        true,
    );
    assert!(lines.len() >= 2, "{lines:?}");
    assert_eq!(lines[0][0], (Ink::Label, "• ".to_string()));
    assert!(
        lines[1][0].1.starts_with("  ") && !lines[1][0].1.starts_with("   "),
        "the second line does not hang: {lines:?}"
    );
    let flat: String = lines.iter().flatten().map(|(_, t)| t.as_str()).collect();
    assert!(!flat.contains("**") && !flat.contains('`'), "{flat}");
    assert!(lines
        .iter()
        .flatten()
        .any(|(ink, t)| *ink == Ink::Strong && t == "strong"));
    assert!(lines
        .iter()
        .flatten()
        .any(|(ink, t)| *ink == Ink::Code && t == "code"));
}

/// Markdown wrapped at 80 columns in its source is still one bullet, one
/// paragraph. Rendered on a real handoff doc, every source line started a
/// new paragraph, so a bullet's second line sat flush against the margin.
#[test]
fn a_soft_wrapped_bullet_is_one_bullet_and_hangs() {
    let lines = doc_lines(
        "- first half of a point
  and the rest of it
Next para.",
        80,
        true,
    );
    let text: Vec<String> = lines
        .iter()
        .map(|l| l.iter().map(|(_, t)| t.as_str()).collect())
        .collect();
    assert_eq!(
        text[0], "• first half of a point and the rest of it",
        "{text:?}"
    );
    assert!(text.len() >= 2 && text[1].contains("Next para"), "{text:?}");
}

/// Code next to punctuation keeps no space: `` `d9a534c`. `` is
/// `d9a534c.`, not `d9a534c .`.
#[test]
fn code_next_to_punctuation_gains_no_space() {
    let lines = doc_lines("the binary is `d9a534c`. Run `list`: done", 80, true);
    let flat: String = lines[0].iter().map(|(_, t)| t.as_str()).collect();
    assert_eq!(flat, "the binary is d9a534c. Run list: done");
}

fn text_of(lines: &[DocLine]) -> Vec<String> {
    lines
        .iter()
        .map(|l| l.iter().map(|(_, t)| t.as_str()).collect())
        .collect()
}

/// Task #76: numbers, nesting and checkboxes are what a runbook says, so
/// they are read as they were written. Every step used to be a flat `•`.
#[test]
fn steps_keep_their_numbers_their_nesting_and_their_boxes() {
    let body = "1. Freeze the branch.\n2. Export:\n   - pick the season\n     - not XLSX\n\n   and check it\n3) Compare\n- [x] done\n- [ ] not yet\n";
    assert_eq!(
        text_of(&doc_lines(body, 60, true)),
        [
            "1. Freeze the branch.",
            "2. Export:",
            "   • pick the season",
            "     • not XLSX",
            "",
            "   and check it",
            "3) Compare",
            "[x] done",
            "[ ] not yet",
        ]
    );
}

/// A step's second line hangs under its text, whatever its number's width.
#[test]
fn a_wrapped_step_hangs_under_its_text() {
    let lines = doc_lines("10. Tag the release and tell the ticket office", 24, true);
    assert_eq!(
        text_of(&lines),
        [
            "10. Tag the release and",
            "    tell the ticket",
            "    office"
        ]
    );
}

/// Bodies with something in them the light reader has to pass on as it
/// stands, or would once cut, drop or misread.
fn awkward() -> Vec<String> {
    [
        // A key and a number wider than the screen.
        format!(
            "---\n{}: canary\nkind: note\n---\n\nprose",
            "field".repeat(13)
        ),
        format!("{}. first\nsecond", "1".repeat(80)),
        // A fence inside a longer fence, and words after a closing one.
        "````python\n# comment\n```\n# C#\n```python\nraw\n````\nOutside".into(),
        "```\ncode\n``` tail\nmore\n```\nout".into(),
        "~~~ruby\n# unclosed\nputs :canary\n".into(),
        "## C#\n### Trailing ###\n##\n#42 is a task\n".into(),
        "Setext A\n========\nSetext B\n--------\ntext\n\n---\n\n===\n".into(),
        "1. Outer\n   - Inner\n         code    with columns\n\n    - not a list\n".into(),
        "<div class=\"x\">HTML</div>\n\n[Link](https://example.com/a_b_c)\n".into(),
        "a ` b `` c ** d * e ***f*** *g **h** i* 2*3*4 C:\\dir\\\nnext\n".into(),
        "> quoted\n> - one\n> - two\n>\n> ```\n> code\n".into(),
        format!("{} tail", "\u{644}\u{627}".repeat(60)),
        format!("{}\n", "\u{1f469}\u{200d}\u{1f4bb}".repeat(40)),
        format!("| a | {} |\n", "V".repeat(200)),
    ]
    .into()
}

/// Nothing in a body is lost and nothing runs past the edge: every letter
/// and digit comes back in order, at every width a screen gives a doc.
#[test]
fn every_word_of_an_awkward_body_is_on_a_line_that_fits() {
    let words = |s: &str| -> String {
        s.chars()
            .filter(|c| c.is_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect()
    };
    for body in awkward() {
        for width in [38, 48, 78, 118] {
            let lines = text_of(&doc_lines(&body, width, true));
            assert_eq!(words(&lines.concat()), words(&body), "{width}: {lines:#?}");
            for l in &lines {
                assert!(task_row::cells(l) <= width, "{width}: {l:?}");
            }
        }
    }
}

/// A fence closes only on its own kind, as long and bare.
#[test]
fn a_fence_closes_on_one_as_long() {
    let lines = doc_lines(&awkward()[2], 60, true);
    let code: Vec<&str> = lines
        .iter()
        .filter(|l| l[0].0 == Ink::Code)
        .map(|l| l[0].1.as_str())
        .collect();
    assert_eq!(code, ["# comment", "```", "# C#", "```python", "raw"]);
    assert!(text_of(&lines).contains(&"Outside".to_string()));
}

/// Both spellings of a heading, and a name that ends in the mark.
#[test]
fn headings_keep_their_words_and_an_underlined_line_is_one() {
    let of = |body: &str| doc_lines(body, 60, true)[0].clone();
    assert_eq!(of("## C#"), [(Ink::Heading(2), "C#".to_string())]);
    assert_eq!(of("## Done ##"), [(Ink::Heading(2), "Done".to_string())]);
    assert_eq!(of("Title\n====="), [(Ink::Heading(1), "Title".to_string())]);
    assert_eq!(of("Part\n-----"), [(Ink::Heading(2), "Part".to_string())]);
    assert_eq!(of("=====\n"), [(Ink::Text, "=====".to_string())]);
}

/// Code indented under a step keeps its columns, and so does a line that
/// only looks like a list item.
#[test]
fn indented_code_is_read_before_a_list_marker() {
    let lines = doc_lines(&awkward()[7], 60, true);
    let code: Vec<String> = lines
        .iter()
        .filter(|l| l.first().is_some_and(|(i, _)| *i == Ink::Code))
        .map(|l| l[0].1.clone())
        .collect();
    assert_eq!(code, ["         code    with columns"]);
    let lines = doc_lines("Run:\n\n    - not  a list\n", 60, true);
    assert_eq!(lines[2], [(Ink::Code, "    - not  a list".to_string())]);
}

/// A megabyte of markers with no partner, of tabs, and of steps. Reading
/// one of these took time in the square of its length, minutes for the
/// first: a test run that seems to hang here is this test failing.
#[test]
fn a_large_body_is_laid_out_in_one_pass() {
    const MB: usize = 1_000_000;
    for unit in [
        "*word ",
        "**word ",
        "` a `` b ``` c ",
        "\tab",
        "1. Check the ferry.\n",
    ] {
        let body = unit.repeat(MB / unit.len());
        assert!(doc_lines(&body, 54, true).len() > MB / 200, "{unit:?}");
    }
}

/// A run of more than three asterisks is no marker, and is shown as it stands.
/// Taken off two at a time it overflowed the stack, and read the paragraph
/// again for every pair.
#[test]
fn a_long_run_of_asterisks_is_text() {
    let read = |s: &str| text_of(&doc_lines(s, 54, true)).concat();
    assert_eq!(read("a ****b**** **c** d"), "a ****b**** c d");
    for n in [50_000, 500_000] {
        let stars = "*".repeat(n);
        let said = read(&format!("Start {stars}marker text{stars} ending"));
        let words = said.replace(' ', "");
        assert_eq!(words, format!("Start{stars}markertext{stars}ending"));
    }
}

/// The underline of a heading runs on between its words.
#[test]
fn a_heading_is_one_run() {
    let lines = doc_lines("### Check the offline copy", 60, true);
    assert!(
        lines[0].iter().all(|(i, _)| *i == Ink::Heading(3)),
        "{lines:?}"
    );
}

/// `#42` at the start of a line is a task, not a heading.
#[test]
fn a_hash_without_a_space_is_not_a_heading() {
    assert_eq!(
        text_of(&doc_lines("#42 is late", 60, true)),
        ["#42 is late"]
    );
}

/// The reader shows a doc whole: a code line or a link longer than the
/// screen goes on under itself. Both used to end in an ellipsis.
#[test]
fn nothing_in_a_body_is_cut() {
    let url = format!("https://example.com/{}", "a".repeat(80));
    let code = format!("    --out {}", "b".repeat(60));
    let body = format!(
        "See {url} first.\n\n```sh\n{code}\n```\n\n| a | {} |\n",
        "c".repeat(60)
    );
    let lines = text_of(&doc_lines(&body, 40, true));
    let flat: String = lines.iter().map(|l| l.trim()).collect();
    assert!(flat.contains(&url), "{lines:?}");
    assert!(flat.contains(&"b".repeat(60)), "{lines:?}");
    assert!(flat.contains(&"c".repeat(60)), "{lines:?}");
    assert!(lines.iter().all(|l| render::width(l) <= 40), "{lines:?}");
    assert!(
        lines.iter().any(|l| l.starts_with("    --out")),
        "{lines:?}"
    );
}

/// Indented code, a table and a quote keep their lines apart.
#[test]
fn a_table_a_quote_and_indented_code_keep_their_shape() {
    let body = "Intro\n\n    let a = 1;\n\tlet b = 2;\n\n| Pier | Who |\n|---|---|\n| East | Noor |\n\n> Roll back\n> first.\n";
    assert_eq!(
        text_of(&doc_lines(body, 60, true)),
        [
            "Intro",
            "",
            "    let a = 1;",
            "    let b = 2;",
            "",
            "| Pier | Who |",
            "|---|---|",
            "| East | Noor |",
            "",
            "│ Roll back first.",
        ]
    );
}

/// Markers go only where they are markers: arithmetic and a lone `**`
/// stay as typed.
#[test]
fn only_paired_markers_are_taken_out() {
    let read = |s: &str| text_of(&doc_lines(s, 80, true)).join("");
    assert_eq!(read("the *release* shift"), "the release shift");
    assert_eq!(read("2*3*4 and 2**3 and `a*b`"), "2*3*4 and 2**3 and a*b");
    assert_eq!(read("**`tasqx`** runs"), "tasqx runs");
    assert_eq!(read("an `open tick"), "an `open tick");
}

/// The preview is the first paragraph, not the steps after it, and a heading
/// only where there is nothing else.
#[test]
fn a_doc_leads_with_its_first_paragraph() {
    let body = "# Deploy checklist\n\nRun this first.\n\n1. Tag it.\n";
    assert_eq!(lead_of(body), "Run this first.");
    assert_eq!(lead_of("# Only a heading\n"), "Only a heading");
}
