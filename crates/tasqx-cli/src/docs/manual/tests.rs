//! The contexts and pages the manual's tests share, and how a page is opened.

use super::*;
use crate::test_common::strip_sgr;
use crate::theme::{default_theme, Caps, ColorDepth, Ctx};

mod emphasis;
mod fit;
mod topic_text;
mod usage_and_examples;

fn plain() -> Ctx {
    Ctx::new(default_theme(), Caps::PLAIN)
}

#[test]
fn toc_lists_topics_and_commands() {
    let s = render(&plain(), None).unwrap();
    assert!(s.contains("TASQX MANUAL"), "{s}");
    assert!(s.contains("Getting started"));
    assert!(s.contains("init"));
    assert!(s.contains("tasqx manual"), "footer points at itself");
}

/// Plain bytes, Unicode glyphs, laid out for `cols`. What a UTF-8 terminal
/// with its colour switched off would draw, so widths can be measured.
fn at(cols: usize) -> Ctx {
    let caps = Caps {
        depth: ColorDepth::None,
        ansi: false,
        unicode: true,
    };
    Ctx::new(default_theme(), caps).with_cols(cols)
}

/// `NO_COLOR` on a real terminal: emphasis kept, every hue gone.
fn no_color() -> Ctx {
    let caps = Caps {
        depth: ColorDepth::None,
        ansi: true,
        unicode: true,
    };
    Ctx::new(default_theme(), caps)
}

fn colour(cols: usize) -> Ctx {
    let caps = Caps {
        depth: ColorDepth::Truecolor,
        ansi: true,
        unicode: true,
    };
    Ctx::new(default_theme(), caps).with_cols(cols)
}

/// The table of contents, every topic and every command page, by name.
/// Topics are rendered directly rather than through [`render`], so a topic
/// whose name a command shadows is still judged.
fn every_page(ctx: &Ctx) -> Vec<(String, String)> {
    let mut pages = vec![("toc".to_string(), toc(ctx))];
    for t in Topic::ALL {
        pages.push((format!("topic {}", t.slug()), topic_section(ctx, t)));
    }
    for d in cmddoc::COMMAND_REF {
        pages.push((format!("command {}", d.verb), command_section(ctx, d)));
    }
    pages
}

/// A command page's lines after its EXAMPLES heading: where its notes
/// are, and where no summary or usage line can be mistaken for one.
fn below_examples(page: &str) -> Vec<&str> {
    page.lines()
        .skip_while(|l| strip_sgr(l).trim() != "EXAMPLES")
        .skip(1)
        .collect()
}

/// Every TOC row leads with something `tasqx manual` opens. The topics
/// used to lead with an index number, which it refuses.
#[test]
fn every_toc_row_leads_with_a_name_the_manual_opens() {
    let s = toc(&plain());
    for row in s.lines().filter(|l| l.starts_with("  ")) {
        let name = row.split_whitespace().next().expect("a name");
        assert!(
            render(&plain(), Some(name)).is_ok(),
            "the TOC row {row:?} leads with {name:?}, which `tasqx manual` does not open"
        );
    }
}

/// Every entry the TOC lists opens the page it lists. `projects` and
/// `daemon` are a topic AND a command, and the command used to win, so
/// two topic pages the TOC advertised could not be reached at all.
#[test]
fn every_toc_entry_opens_the_page_it_lists() {
    for t in Topic::ALL {
        let page = render(&plain(), Some(t.slug())).unwrap();
        assert!(
            page.contains(t.title()),
            "`tasqx manual {}` does not open the {:?} topic:\n{page}",
            t.slug(),
            t.title()
        );
    }
    for d in cmddoc::COMMAND_REF {
        let page = render(&plain(), Some(d.verb)).unwrap();
        assert!(
            page.contains(&format!("tasqx {}", d.verb)) && page.contains(d.method),
            "`tasqx manual {}` does not open its command page:\n{page}",
            d.verb
        );
    }
}

/// A name that is a topic and a command opens both pages: they are set
/// apart by more than the blank line that separates a page's own sections,
/// and the command's See also does not repeat a name the topic's Commands
/// line has just offered (house style rule 11).
#[test]
fn a_name_that_opens_two_pages_sets_them_apart_and_says_nothing_twice() {
    let ctx = at(100);
    let names_on = |page: &str, label: &str| -> Vec<String> {
        page.lines()
            .skip_while(|l| !l.contains(label))
            .take_while(|l| !l.trim().is_empty())
            .flat_map(|l| {
                l.replace(label, "")
                    .replace(ctx.arrow(), "")
                    .split(ctx.mid())
                    .map(|n| n.trim().to_string())
                    .filter(|n| !n.is_empty())
                    .collect::<Vec<_>>()
            })
            .collect()
    };
    for name in ["projects", "daemon"] {
        let page = render(&ctx, Some(name)).unwrap();
        let seam = format!("\n\n\ntasqx {name}");
        assert!(
            page.contains(&seam),
            "`manual {name}`: the command page must start after two blank lines:\n{page}"
        );
        let offered = names_on(&page, "Commands:");
        let again: Vec<String> = names_on(&page, "See also:")
            .into_iter()
            .filter(|n| offered.contains(n))
            .collect();
        assert!(
            again.is_empty(),
            "`manual {name}` offers {again:?} twice:\n{page}"
        );
    }
}

#[test]
fn command_section_renders_examples() {
    let s = render(&plain(), Some("init")).unwrap();
    assert!(s.contains("tasqx init keuken-verbouwen"), "{s}");
    assert!(s.contains("project.create"), "shows the API method");
}

#[test]
fn alias_resolves_to_its_command_section() {
    let s = render(&plain(), Some("edit")).unwrap(); // alias of modify
    assert!(s.contains("task.modify"), "{s}");
}

#[test]
fn topic_section_renders() {
    let s = render(&plain(), Some("projects")).unwrap();
    assert!(s.to_lowercase().contains("project"), "{s}");
}

#[test]
fn unknown_arg_is_an_error_naming_valid_targets() {
    let e = render(&plain(), Some("bogus")).unwrap_err();
    assert!(e.contains("bogus"), "{e}");
    assert!(
        e.contains("init") || e.contains("projects"),
        "lists valid names: {e}"
    );
}
