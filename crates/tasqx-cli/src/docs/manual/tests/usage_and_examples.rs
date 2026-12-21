//! A command page's usage lines, its examples' notes, and its notes.

use super::{at, below_examples};
use crate::docs::cmddoc;
use crate::docs::manual::command_page::usage_pieces;
use crate::docs::manual::command_section;
use crate::render;
use crate::theme::Ctx;

/// The lines under `heading` on `page`, up to the next blank line.
fn block_under<'a>(page: &'a str, heading: &str) -> Vec<&'a str> {
    page.lines()
        .skip_while(|l| l.trim() != heading)
        .skip(1)
        .take_while(|l| !l.trim().is_empty())
        .collect()
}

/// A usage line too long for the terminal breaks BETWEEN arguments: no
/// `[--project p]` or `<title…>` is split across two lines, nothing is
/// lost, and every line fits unless it is one piece that cannot break. At
/// every width from `Ctx::MIN_COLS` to `Ctx::MAX_COLS`: sampled at 60 alone,
/// a break inside a group went unseen at 101 of the 121 widths.
#[test]
fn usage_breaks_between_arguments_and_keeps_every_one() {
    let words = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    for cols in Ctx::MIN_COLS..=Ctx::MAX_COLS {
        for d in cmddoc::COMMAND_REF {
            let page = command_section(&at(cols), d);
            let lines = block_under(&page, "USAGE");
            for l in &lines {
                assert!(
                    render::width(l) <= cols || usage_pieces(l.trim()).len() == 1,
                    "{} at {cols}: usage line wider than the terminal: {l:?}",
                    d.verb
                );
            }
            let joined = lines
                .iter()
                .map(|l| l.trim())
                .fold(String::new(), |acc, l| {
                    // `|write]` continues a group; `| tasqx …` is the
                    // spaced separator between two usages and keeps its space.
                    if acc.is_empty() || (l.starts_with('|') && !l.starts_with("| ")) {
                        acc + l
                    } else {
                        acc + " " + l
                    }
                });
            assert_eq!(
                words(&joined),
                words(d.usage),
                "{} at {cols}: the wrapped usage lost or changed something",
                d.verb
            );
            // Every innermost bracket group survives on one line.
            let b = d.usage.as_bytes();
            let mut open: Vec<usize> = Vec::new();
            for (i, c) in b.iter().enumerate() {
                match c {
                    b'[' | b'<' => open.push(i),
                    b']' | b'>' => {
                        let Some(start) = open.pop() else { continue };
                        let group = &d.usage[start..=i];
                        if !group[1..group.len() - 1].contains(['[', '<']) {
                            assert!(
                                lines.iter().any(|l| l.contains(group)),
                                "{} at {cols}: {group:?} was split across lines:\n{}",
                                d.verb,
                                lines.join("\n")
                            );
                        }
                    }
                    _ => {}
                }
            }
        }
    }
}

/// An example whose note does not fit beside it puts the note on the line
/// under it, rather than running past the terminal or losing the note.
#[test]
fn an_example_note_that_does_not_fit_beside_its_command_goes_under_it() {
    let page = command_section(&at(60), cmddoc::find("add").unwrap());
    let cmd = r#"tasqx add Call bank due:"friday 9am" --remind -30m"#;
    let lines: Vec<&str> = page.lines().collect();
    let at_cmd = lines
        .iter()
        .position(|l| l.trim() == cmd)
        .unwrap_or_else(|| panic!("the command must stand alone on its line:\n{page}"));
    assert!(
        lines[at_cmd + 1].contains("reminder 30m before due"),
        "the note belongs on the line under its command:\n{page}"
    );
}

/// An example block puts its notes on one side: beside every command, or
/// under every one. `dashboard` at 60 columns set one note beside its
/// command and the next one under, which reads as two layouts in one block.
#[test]
fn an_example_block_keeps_its_notes_on_one_side() {
    for cols in [60, 80, 100, 140] {
        let ctx = at(cols);
        for d in cmddoc::COMMAND_REF {
            let page = command_section(&ctx, d);
            let block = block_under(&page, "EXAMPLES");
            let sides: Vec<bool> = d
                .examples
                .iter()
                .filter_map(|e| e.note.filter(|n| !n.is_empty()).map(|n| (e.cmd, n)))
                .map(|(cmd, note)| {
                    let head = note.split_whitespace().next().expect("a word");
                    let line = block
                        .iter()
                        .find(|l| l.trim_start().starts_with(cmd))
                        .unwrap_or_else(|| panic!("{}: {cmd:?} missing:\n{page}", d.verb));
                    line[line.find(cmd).unwrap() + cmd.len()..].contains(head)
                })
                .collect();
            assert!(
                sides.windows(2).all(|w| w[0] == w[1]),
                "{} at {cols}: notes beside some commands and under others:\n{page}",
                d.verb
            );
        }
    }
}

/// A note moved under its command, and wrapped, hangs its second line
/// under its own text rather than under the `·` that marks it.
#[test]
fn a_displaced_note_hangs_under_its_own_text() {
    let ctx = at(60);
    let marker = format!("{} ", ctx.mid());
    let mut continuations = 0;
    for d in cmddoc::COMMAND_REF {
        let page = command_section(&ctx, d);
        let block = block_under(&page, "EXAMPLES");
        let mut text_x: Option<usize> = None;
        for line in block {
            let body = line.trim_start();
            let indent = line.len() - body.len();
            if d.examples.iter().any(|e| body.starts_with(e.cmd)) {
                text_x = None;
            } else if body.starts_with(&marker) {
                // In cells: the marker `·` is one cell and two bytes.
                text_x = Some(indent + render::width(&marker));
            } else if let Some(x) = text_x {
                continuations += 1;
                assert_eq!(
                    indent, x,
                    "{}: a wrapped note hangs at {indent}, not under its text at {x}:\n{page}",
                    d.verb
                );
            }
        }
    }
    assert!(
        continuations > 0,
        "fixture: no wrapped note at 60 columns to judge"
    );
}

/// Where there is room, an example's note sits beside its command.
#[test]
fn a_note_sits_beside_its_command_when_there_is_room() {
    let page = command_section(&at(100), cmddoc::find("init").unwrap());
    assert!(
        page.lines()
            .any(|l| l.contains("tasqx init home && tasqx use home")
                && l.contains("claim then set default")),
        "the note belongs beside its command at 100 columns:\n{page}"
    );
}

/// A usage synopsis that fits prints whole, exactly as written.
#[test]
fn usage_that_fits_prints_whole() {
    let cols = 140;
    for d in cmddoc::COMMAND_REF {
        if 2 + render::width(d.usage) > cols {
            continue;
        }
        let page = command_section(&at(cols), d);
        assert_eq!(
            block_under(&page, "USAGE"),
            vec![format!("  {}", d.usage)],
            "{}: a usage that fits is printed whole",
            d.verb
        );
    }
}

/// A wrapped usage fills each line before it breaks: the piece that opens
/// a line would not have fitted on the one above. The first line is only
/// indented two cells, so it gets the width the hung lines do not.
#[test]
fn usage_lines_are_filled_before_they_break() {
    for cols in [60, 80] {
        for d in cmddoc::COMMAND_REF {
            let page = command_section(&at(cols), d);
            let lines = block_under(&page, "USAGE");
            if lines.len() < 2 {
                continue;
            }
            let pieces = usage_pieces(d.usage);
            let mut it = pieces.iter().peekable();
            let mut above: Option<usize> = None;
            for line in &lines {
                let (joiner, first) = **it.peek().expect("a piece opens every line");
                if let Some(w) = above {
                    assert!(
                        w + render::width(joiner) + render::width(first) > cols,
                        "{} at {cols}: {first:?} would have fitted on the line above:\n{}",
                        d.verb,
                        lines.join("\n")
                    );
                }
                let mut rest = line.trim_start();
                let mut opening = true;
                while let Some(&&(j, p)) = it.peek() {
                    let expect = if opening {
                        p.to_string()
                    } else {
                        format!("{j}{p}")
                    };
                    let Some(r) = rest.strip_prefix(expect.as_str()) else {
                        break;
                    };
                    rest = r;
                    opening = false;
                    it.next();
                }
                assert!(rest.is_empty(), "{}: unparsed {rest:?}", d.verb);
                above = Some(render::width(line));
            }
        }
    }
}

/// Each note on a command page is a paragraph of its own. Wrapped, two
/// notes set flush against each other read as one.
#[test]
fn each_note_is_a_paragraph_of_its_own() {
    let ctx = at(60);
    for d in cmddoc::COMMAND_REF.iter().filter(|d| d.notes.len() > 1) {
        let page = command_section(&ctx, d);
        let lines = below_examples(&page);
        for n in &d.notes[1..] {
            let head = n.split_whitespace().take(3).collect::<Vec<_>>().join(" ");
            let i = lines
                .iter()
                .position(|l| l.trim_start().starts_with(&head))
                .unwrap_or_else(|| panic!("{}: note {head:?} not found:\n{page}", d.verb));
            assert_eq!(
                lines[i - 1].trim(),
                "",
                "{}: the note starting {head:?} runs on from the one above:\n{page}",
                d.verb
            );
        }
    }
}
