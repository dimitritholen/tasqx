//! Every page fits the terminal: the measure, the cuts, and what is copied printed whole.

use super::{at, every_page};
use crate::docs::cmddoc::{self, Topic};
use crate::docs::manual::command_page::usage_pieces;
use crate::docs::manual::topic_source::topic_body;
use crate::docs::manual::{command_section, toc, topic_section, HANG, INDENT};
use crate::render;
use crate::theme::Ctx;

/// Lines a reader copies, read out of the SOURCE rather than out of the
/// renderer's own idea of what is code, so a renderer that misfiles prose
/// as code cannot excuse its own overflow: every example command, and every
/// indented topic line that is not a table row (a row is `term\tdefinition`;
/// a row with no term is a line kept as written).
fn kept_row_lines() -> Vec<String> {
    let mut kept = Vec::new();
    for t in Topic::ALL {
        for line in topic_body(t).lines().filter(|l| l.starts_with("  ")) {
            if let Some((term, text)) = line.split_once('\t') {
                if term.trim().is_empty() {
                    kept.push(text.trim().to_string());
                }
            }
        }
    }
    kept
}

fn copied_lines() -> Vec<String> {
    let mut copied: Vec<String> = cmddoc::COMMAND_REF
        .iter()
        .flat_map(|d| d.examples.iter().map(|e| e.cmd.to_string()))
        .collect();
    // A usage piece that cannot break, `[--out PATH | --no-open |
    // --stdout]`, alone on its line.
    copied.extend(
        cmddoc::COMMAND_REF
            .iter()
            .flat_map(|d| usage_pieces(d.usage))
            .map(|(_, piece)| piece.to_string()),
    );
    for t in Topic::ALL {
        for line in topic_body(t).lines().filter(|l| l.starts_with("  ")) {
            match line.split_once('\t') {
                None => copied.push(line.trim().to_string()),
                Some((term, kept)) if term.trim().is_empty() => {
                    copied.push(kept.trim().to_string())
                }
                // A term is what gets typed, so `table` prints it whole
                // on its own line where it is wider than the terminal.
                Some((term, _)) => copied.push(term.trim().to_string()),
            }
        }
    }
    copied
}

/// A line that is exactly one inline code span, and at most the
/// punctuation that opens and closes it: `` `tasqx list --sort due …`. ``,
/// `` (`17 open · 1 active`). ``. That is code a reader copies, so when it
/// is wider than the line it stands alone and overflows rather than being
/// split. Nothing else is exempt: not a long word, not a line with a span
/// in it.
fn a_whole_code_span(line: &str) -> bool {
    let t = line
        .trim()
        .trim_start_matches(|c: char| c.is_ascii_punctuation() && c != '`');
    let Some(rest) = t.strip_prefix('`') else {
        return false;
    };
    let Some(close) = rest.find('`') else {
        return false;
    };
    close > 0 && rest[close + 1..].chars().all(|c| c.is_ascii_punctuation())
}

/// Each group of the table of contents is a table of its own: a topic's
/// title, or a command's summary, starts at one column across its group,
/// whatever the longest name happens to be.
///
/// Rewritten twice. The original, `both_toc_columns_start_their_text_at_one_column`,
/// caught the literal `{:<9}` that pushed `completions` out of line and an
/// unpadded TOPICS column, and asserted each block agreed with itself;
/// that is the intent kept here. The first rewrite demanded one column
/// across both groups, which made `getting-started` widen the command
/// column and cut summaries a 60-column terminal could hold (rule 2).
#[test]
fn each_toc_group_is_a_table_whose_descriptions_share_one_column() {
    for cols in [60, 100, 140] {
        let s = toc(&at(cols));
        let rows = |from: &str, to: &str| -> Vec<String> {
            let rest = &s[s.find(from).expect("group heading") + from.len()..];
            let rest = rest.find(to).map_or(rest, |end| &rest[..end]);
            rest.lines()
                .filter(|l| l.starts_with("  "))
                .map(str::to_string)
                .collect()
        };
        let topics = rows("TOPICS\n", "\nCOMMANDS");
        let commands = rows("COMMANDS\n", "\n\n");
        assert_eq!(topics.len(), Topic::ALL.len(), "every topic:\n{s}");
        assert_eq!(
            commands.len(),
            cmddoc::COMMAND_REF.iter().count(),
            "every command:\n{s}"
        );
        for group in [&topics, &commands] {
            let text_x: Vec<usize> = group
                .iter()
                .map(|l| {
                    let name = l.split_whitespace().next().expect("a name");
                    let after = l.find(name).expect("name on its line") + name.len();
                    after + (l[after..].len() - l[after..].trim_start().len())
                })
                .collect();
            assert!(
                text_x.windows(2).all(|w| w[0] == w[1]),
                "descriptions start at {text_x:?}, not one column, at {cols}:\n{s}"
            );
        }
    }
}

/// House style rule 2: a TOC description is cut only where the terminal
/// cannot hold it. Checked against the widest name in the row's own group:
/// a cut the terminal had room for is a cut some other column caused.
#[test]
fn a_toc_description_is_cut_only_where_the_terminal_cannot_hold_it() {
    let groups: [Vec<(&str, &str)>; 2] = [
        Topic::ALL.iter().map(|t| (t.slug(), t.title())).collect(),
        cmddoc::COMMAND_REF
            .iter()
            .map(|d| (d.verb, d.summary))
            .collect(),
    ];
    for cols in Ctx::MIN_COLS..=Ctx::MAX_COLS {
        let s = toc(&at(cols));
        // In order, not by name: `projects` and `daemon` are in both groups.
        let mut rows = s.lines().filter(|l| l.starts_with("  "));
        for group in &groups {
            let name_w = group.iter().map(|(n, _)| render::width(n)).max().unwrap();
            for (name, text) in group {
                let row = rows
                    .next()
                    .unwrap_or_else(|| panic!("no row for {name} at {cols}:\n{s}"));
                assert_eq!(row.split_whitespace().next(), Some(*name), "order:\n{s}");
                if row.ends_with('…') {
                    assert!(
                        2 + name_w + 2 + render::width(text) > cols,
                        "{name}'s description is cut at {cols} though its group has \
                         room for it: {row:?}"
                    );
                }
            }
        }
    }
}

/// House style rule 2, over the whole manual: nothing runs past the
/// terminal, at any width from `Ctx::MIN_COLS` to `Ctx::MAX_COLS`, with
/// two exemptions.
///
/// The `kept` branch is unreachable while the renderer is right: `table`
/// stacks precisely when a kept code line fits under its term and not
/// beside it, so every overflow that survives is one no layout could have
/// held. The branch is there for the drift that drops that rule, which is
/// how it bit when `kept_fits_only_stacked` was added — twenty injections
/// against correct code never reddened it, and that is the guard working,
/// not a hole in it.
/// What the renderer prints verbatim may overflow: an
/// example command, a topic's code block or captured screen, a usage piece
/// that cannot break, a line that is one whole inline code span. What the
/// renderer PLACES may not: a row's kept continuation line overflows only
/// where even the stacked indent could not hold it. Those are never
/// wrapped or cut, since a command that has been cut is a different
/// command (rule 2's "a number never gives way", for commands).
///
/// Collects every violation before failing, so one red run names them all.
#[test]
fn every_page_fits_the_terminal_except_what_is_copied() {
    let copied = copied_lines();
    let kept_rows = kept_row_lines();
    let mut over = Vec::new();
    for cols in Ctx::MIN_COLS..=Ctx::MAX_COLS {
        for (name, page) in every_page(&at(cols)) {
            for line in page.lines() {
                // What the renderer prints VERBATIM — an example, a
                // topic's code block or captured screen, a usage piece
                // that cannot break, a whole inline code span — may run
                // past the terminal at any width: no layout choice of
                // ours placed it, and a captured screen cannot be
                // re-laid out at the reader's width at all.
                //
                // A line the renderer PLACES — a row's kept continuation
                // — may overflow only where even the stacked indent could
                // not hold it.
                let verbatim = copied.iter().any(|c| c == line.trim()) || a_whole_code_span(line);
                let kept = kept_rows.iter().any(|c| c == line.trim());
                let holdable = render::width(line.trim()) <= cols.saturating_sub(INDENT + HANG);
                let exempt = if kept { !holdable } else { verbatim };
                if render::width(line) > cols && !exempt {
                    over.push(format!("{name} @{cols}: {line}"));
                }
            }
        }
    }
    assert!(
        over.is_empty(),
        "{} lines run past the terminal:\n{}",
        over.len(),
        over.join("\n")
    );
}

/// Prose keeps a measure on a wide terminal: a topic page, and the notes
/// on a command page, never run a line past 72 cells (`MEASURE`). A 200-cell
/// line of prose is a line the eye loses on its way back.
#[test]
fn prose_keeps_its_measure_on_a_wide_terminal() {
    let ctx = at(Ctx::MAX_COLS);
    let copied = copied_lines();
    let mut over = Vec::new();
    for t in Topic::ALL {
        for line in topic_section(&ctx, t).lines() {
            if render::width(line) > 72 && !copied.iter().any(|c| c == line.trim()) {
                over.push(format!("topic {}: {line}", t.slug()));
            }
        }
    }
    for d in cmddoc::COMMAND_REF {
        let page = command_section(&ctx, d);
        let notes: Vec<&str> = page
            .lines()
            .skip_while(|l| l.trim() != "NOTES")
            .skip(1)
            .take_while(|l| !l.trim_start().starts_with(ctx.arrow()))
            .collect();
        if !d.notes.is_empty() && notes.is_empty() {
            over.push(format!("command {}: no NOTES heading", d.verb));
        }
        for line in notes {
            if render::width(line) > 72 {
                over.push(format!("command {}: {line}", d.verb));
            }
        }
    }
    assert!(over.is_empty(), "{}", over.join("\n"));
}

/// What is copied is printed whole, on one line of its own, at every
/// width: an example command (its note may follow it, two cells on), and
/// every code line a topic carries.
#[test]
fn what_is_copied_is_printed_whole_on_one_line() {
    for cols in Ctx::MIN_COLS..=Ctx::MAX_COLS {
        let ctx = at(cols);
        for d in cmddoc::COMMAND_REF {
            let page = command_section(&ctx, d);
            for e in d.examples {
                assert!(
                    page.lines().any(|l| l
                        .trim_start()
                        .strip_prefix(e.cmd)
                        .is_some_and(|rest| rest.is_empty() || rest.starts_with("  "))),
                    "`{}` is not printed whole at {cols}:\n{page}",
                    e.cmd
                );
            }
        }
        for t in Topic::ALL {
            let page = topic_section(&ctx, t);
            for code in topic_body(t).lines().filter(|l| l.starts_with("  ")) {
                let code = match code.split_once('\t') {
                    None => code.trim(),
                    Some((term, kept)) if term.trim().is_empty() => kept.trim(),
                    Some(_) => continue,
                };
                assert!(
                    page.lines().any(|l| l.trim() == code),
                    "topic {}: {code:?} is not printed whole at {cols}:\n{page}",
                    t.slug()
                );
            }
        }
    }
}

/// Inline code is copied like any other code, so a backtick span is
/// never split across two lines. Prose wrapped at every space split them:
/// `tasqx add` on one line and `-- "a real task"` on the next.
///
/// Every width from `Ctx::MIN_COLS` to `Ctx::MAX_COLS`, not a sample: the
/// table of contents cut summaries inside a span at 50, 52 and 58 while
/// 60, 80, 100 and 140 were clean.
#[test]
fn inline_code_is_never_split_across_lines() {
    let mut split = Vec::new();
    for cols in Ctx::MIN_COLS..=Ctx::MAX_COLS {
        for (name, page) in every_page(&at(cols)) {
            for line in page.lines() {
                if line.matches('`').count() % 2 == 1 {
                    split.push(format!("{name} @{cols}: {line}"));
                }
            }
        }
    }
    assert!(split.is_empty(), "{}", split.join("\n"));
}

/// A date a reader types is code, with its quotes where a value has a
/// space, and is never split across lines at any width.
#[test]
fn typed_date_literals_are_never_split() {
    for cols in Ctx::MIN_COLS..=Ctx::MAX_COLS {
        let page = topic_section(&at(cols), Topic::Dates);
        for literal in [
            "`in 3 days`",
            "`tomorrow 17:00`",
            "`friday 9am`",
            "`due:\"friday 17:00\"`",
        ] {
            assert!(
                page.lines().any(|l| l.contains(literal)),
                "{literal} is split or missing at {cols}:\n{page}"
            );
        }
    }
}

/// The manual draws gauges of its own — in the captured `pick` screen and
/// in the write echoes — and they must agree with the renderer at the
/// figure beside them, exactly as the HTML guide's samples must (#562).
/// The guide's guard walks `generate()` and never reached these.
#[test]
fn every_gauge_in_the_manual_matches_the_renderer() {
    let mut wrong = Vec::new();
    for (name, page) in every_page(&at(100)) {
        for bad in render::gauges_disagreeing(&page) {
            wrong.push(format!("{name}: {bad}"));
        }
    }
    assert!(
        wrong.is_empty(),
        "{} gauge(s) in the manual disagree with the renderer:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

/// Every `term\tdefinition` line of every topic renders as a table row,
/// at every width: the term two cells in, then its definition beside it
/// or, where the terminal is too narrow for two columns, under it.
///
/// Checked on the rendered page, not the source: `Reports` opened its body
/// with `"\`, Rust's line continuation stripped the first row's indent, and
/// `body` read that row as prose at the margin, which the source, read
/// back by a test, could not show.
#[test]
fn every_table_row_renders_as_a_table_row() {
    for cols in Ctx::MIN_COLS..=Ctx::MAX_COLS {
        for t in Topic::ALL {
            let page = topic_section(&at(cols), t);
            for (term, _) in topic_body(t)
                .lines()
                .filter_map(|l| l.split_once('\t'))
                .map(|(term, def)| (term.trim(), def))
                .filter(|(term, _)| !term.is_empty())
            {
                assert!(
                    page.lines().any(|l| l.strip_prefix("  ").is_some_and(|r| {
                        r.strip_prefix(term)
                            .is_some_and(|after| after.is_empty() || after.starts_with("  "))
                    })),
                    "topic {} at {cols}: the row {term:?} is not a table row:\n{page}",
                    t.slug()
                );
            }
        }
    }
}

/// A definition is not wrapped into a column too narrow to read. Too
/// narrow for two columns, a table stacks each definition under its term.
#[test]
fn a_narrow_table_stacks_rather_than_orphaning_a_word() {
    let page = topic_section(&at(60), Topic::Capturing);
    assert!(
        page.lines()
            .any(|l| l.trim() == "The project. It must exist"),
        "the definition was split into a column too narrow for it:\n{page}"
    );
}
