//! Every excerpt a page shows of a captured screen is in that capture.

use super::support::{wiki_and_guides, wiki_dir};
use crate::common;
use std::fs;

// ---- Output blocks are pieces of a capture (#706) --------------------------

/// Whether the typed `excerpt` is a piece of `capture`. A Windows checkout
/// (`core.autocrlf`) turns the `.ansi` capture into CRLF while the excerpt is
/// joined with `\n` from `str::lines`, so the capture's line endings are
/// normalised first. Blanks at the end of a line are no part of the text.
fn excerpt_in_capture(excerpt: &str, capture: &str) -> bool {
    let trimmed = |s: &str| s.lines().map(str::trim_end).collect::<Vec<_>>().join("\n");
    !excerpt.is_empty() && trimmed(capture).contains(&trimmed(excerpt))
}

#[test]
fn a_crlf_capture_still_holds_an_lf_excerpt() {
    assert!(excerpt_in_capture("a\nb", "x\r\na\r\nb\r\n"));
    assert!(!excerpt_in_capture("a\nc", "x\r\na\r\nb\r\n"));
    assert!(!excerpt_in_capture("", "x"));
}

/// A ```console session under `<!-- fixture: NAME -->` keeps a short typed
/// excerpt for the reader on GitHub, while the site and `tasqx docs` draw the
/// captured screen NAME. The excerpt must be a piece of that capture, so the
/// typed text can never drift from what the binary prints.
#[test]
fn every_fixture_excerpt_is_in_its_capture() {
    let fixtures = wiki_dir().join("../../crates/tasqx-cli/docs-fixtures");
    let mut seen = 0;
    for (page, text) in wiki_and_guides() {
        let lines: Vec<&str> = text.lines().collect();
        for (i, line) in lines.iter().enumerate() {
            let Some(name) = line
                .trim()
                .strip_prefix("<!-- fixture:")
                .map(|r| r.trim_end_matches("-->").trim())
            else {
                continue;
            };
            let excerpt: Vec<&str> = lines[i + 1..]
                .iter()
                .skip(1) // the opening fence
                .take_while(|l| !l.starts_with("```"))
                .filter(|l| !l.starts_with("$ "))
                .copied()
                .collect();
            let excerpt = excerpt.join("\n");
            let path = fixtures.join(format!("{name}.ansi"));
            let capture = common::strip_sgr(
                &fs::read_to_string(&path)
                    .unwrap_or_else(|e| panic!("{page}:{}: no capture {name}: {e}", i + 1)),
            );
            assert!(
                excerpt_in_capture(&excerpt, &capture),
                "{page}:{}: the typed excerpt is not a piece of the capture `{name}`.\n\
                 excerpt:\n{excerpt}\ncapture:\n{capture}",
                i + 1
            );
            seen += 1;
        }
    }
    // Floor: seven blocks were fixture-backed when this guard was written.
    assert!(seen >= 7, "only {seen} fixture-backed blocks found");
}
