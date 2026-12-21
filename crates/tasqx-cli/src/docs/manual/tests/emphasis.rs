//! Headings, rules, dimming and escape bytes: how the manual is painted.

use super::{at, below_examples, colour, every_page, no_color, plain};
use crate::docs::cmddoc::{self, Topic};
use crate::docs::manual::{command_section, render, toc, topic_section};
use crate::test_common::strip_sgr;
use crate::theme::{Caps, ColorDepth, Ctx};

/// House style rule 7: no rules. The TOC drew one under `TASQX MANUAL`
/// and every topic drew one under its title.
#[test]
fn the_manual_draws_no_rules() {
    for ctx in [plain(), at(100)] {
        for (name, page) in every_page(&ctx) {
            for line in page.lines() {
                let t = line.trim();
                assert!(
                    !(t.chars().count() >= 3 && t.chars().all(|c| c == '─' || c == '-')),
                    "{name} draws a rule: {line:?}"
                );
            }
        }
    }
}

/// A page has two levels of heading, and they must look it in RENDERED
/// BYTES in every built-in theme and under `NO_COLOR`, not only in the
/// roles asked for: `mono` draws `accent` and `header` alike as `ESC[1m`,
/// so a test of roles passed while TASQX MANUAL, TOPICS and COMMANDS were
/// three identical bold lines in capitals.
///
/// Also: a section heading is set apart from what it heads without
/// colour, flush over indented content or a blank line ahead of prose;
/// no row carries paint of its own; a topic's title keeps its own case.
///
/// Rewritten twice from this change's first cut, which asserted `header`
/// on every heading; the intent (a heading is painted as one and keeps a
/// weight without colour) is kept, and the comparison moved from roles to
/// bytes.
#[test]
fn section_headings_sit_one_step_under_the_page_title() {
    let truecolor = Caps {
        depth: ColorDepth::Truecolor,
        ansi: true,
        unicode: true,
    };
    let mut ctxs: Vec<(String, Ctx)> = crate::theme::BUILTINS
        .iter()
        .map(|n| {
            (
                n.to_string(),
                Ctx::new(crate::theme::builtin(n).unwrap(), truecolor),
            )
        })
        .collect();
    ctxs.push(("NO_COLOR".to_string(), no_color()));
    for (theme, ctx) in &ctxs {
        let add = command_section(ctx, cmddoc::find("add").unwrap());
        let completion = topic_section(ctx, Topic::Completion);
        let toc = toc(ctx);
        // The escapes a line opens with, before its first visible text.
        let sgr = |line: &str, text: &str| -> String {
            line[..line.find(text).expect("text on its line")].to_string()
        };
        for (page, title, sections) in [
            (&toc, "TASQX MANUAL", &["TOPICS", "COMMANDS"][..]),
            (&add, "tasqx add", &["USAGE", "EXAMPLES", "NOTES"][..]),
            (
                &completion,
                "Shell completion",
                &["BEFORE YOU SWITCH IT ON"][..],
            ),
        ] {
            let lines: Vec<&str> = page.lines().collect();
            let title_line = lines[0];
            assert!(
                strip_sgr(title_line).starts_with(title),
                "{theme}: {title} is not the page's first line:\n{page}"
            );
            let title_sgr = sgr(title_line, title);
            assert!(
                !title_sgr.is_empty(),
                "{theme}: {title} carries no emphasis"
            );
            for section in sections {
                let at = lines
                    .iter()
                    .position(|l| strip_sgr(l) == *section)
                    .unwrap_or_else(|| panic!("{theme}: no {section} heading:\n{page}"));
                assert_ne!(
                    sgr(lines[at], section),
                    title_sgr,
                    "{theme}: {section} is drawn exactly like the title {title}"
                );
                // Set apart without colour (rule 7): flush over content
                // that is indented, or a blank line ahead of prose at the
                // heading's own margin.
                let next = lines[at + 1];
                let set_apart = if next.trim().is_empty() {
                    lines
                        .get(at + 2)
                        .is_some_and(|l| !l.is_empty() && !l.starts_with(' '))
                } else {
                    next.starts_with("  ")
                };
                assert!(
                    set_apart,
                    "{theme}: {section} is not set apart from what it heads:\n{page}"
                );
            }
        }
        let rows = toc
            .lines()
            .filter(|l| l.starts_with("  "))
            .chain(add.lines().filter(|l| l.contains("See also:")))
            .chain(completion.lines().filter(|l| l.contains("Commands:")));
        for row in rows {
            assert!(!row.contains('\x1b'), "{theme}: a row is painted: {row:?}");
        }
    }
}

/// House style rule 1: what is read is not dimmed. The TOC dimmed its
/// topic titles while printing its command summaries at full weight, and
/// every command page dimmed its notes, which are the page's prose.
#[test]
fn what_is_read_is_not_dimmed() {
    let ctx = colour(Ctx::MAX_COLS);
    let toc = toc(&ctx);
    // In order, not by name: `projects` and `daemon` are a topic AND a
    // command, so a lookup by name finds the wrong row for one of them.
    let rows: Vec<&str> = toc.lines().filter(|l| l.starts_with("  ")).collect();
    let expected: Vec<(&str, &str)> = Topic::ALL
        .iter()
        .map(|t| (t.slug(), t.title()))
        .chain(cmddoc::COMMAND_REF.iter().map(|d| (d.verb, d.summary)))
        .collect();
    assert_eq!(rows.len(), expected.len(), "one TOC row per entry:\n{toc}");
    for (row, (name, text)) in rows.iter().zip(expected) {
        assert_eq!(
            strip_sgr(row).split_whitespace().next(),
            Some(name),
            "TOC rows out of order:\n{toc}"
        );
        assert!(
            row.ends_with(text),
            "the TOC paints {name:?}'s description instead of leaving it at the \
             foreground: {row:?}"
        );
    }
    for d in cmddoc::COMMAND_REF {
        let page = command_section(&ctx, d);
        for n in d.notes {
            let head = n.split_whitespace().take(3).collect::<Vec<_>>().join(" ");
            let line = below_examples(&page)
                .into_iter()
                .find(|l| l.contains(&head))
                .unwrap_or_else(|| panic!("{}: note {head:?} not found", d.verb));
            assert!(
                !line.contains('\x1b'),
                "{}: a note is painted, where it is the page's prose: {line:?}",
                d.verb
            );
        }
    }
}

#[test]
fn plain_caps_emit_no_escape_bytes() {
    for arg in [None, Some("init"), Some("filters")] {
        let s = render(&plain(), arg).unwrap();
        assert!(!s.contains('\x1b'), "plain render leaked ANSI for {arg:?}");
    }
}
