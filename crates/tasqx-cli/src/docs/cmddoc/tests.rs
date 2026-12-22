//! Each record's own shape, and the lookup and help built from it.

use super::*;

mod clap_surface;
mod help_refs;
mod notes;

#[test]
fn every_record_has_usage_and_an_example() {
    for d in COMMAND_REF {
        assert!(!d.usage.trim().is_empty(), "{}: empty usage", d.verb);
        assert!(!d.examples.is_empty(), "{}: no examples", d.verb);
        for e in d.examples {
            assert!(
                e.cmd.trim_start().starts_with("tasqx "),
                "{}: example {:?} must start with `tasqx `",
                d.verb,
                e.cmd
            );
        }
    }
}

/// #229 item 14: `stop`, `reopen`, `undep` and `annotate`'s help pages
/// printed an example with a trailing `#` and nothing after it —
/// `ex_norun(cmd, "")` sets `note: Some("")`, and `after_help` printed
/// the `#` marker unconditionally once `note` was `Some`, regardless of
/// whether there was a comment to introduce. `--help` is the tool's own
/// front door; a dangling `#` reads as truncated output.
#[test]
fn no_rendered_example_ends_in_a_dangling_comment_marker() {
    for d in COMMAND_REF {
        let text = after_help(d.verb);
        for line in text.lines() {
            assert!(
                !line.trim_end().ends_with('#'),
                "{}: an example line ends in a bare `#` with no comment \
                 after it: {line:?}",
                d.verb
            );
        }
    }
}

#[test]
fn find_resolves_verbs_and_aliases() {
    assert_eq!(find("init").unwrap().verb, "init");
    assert_eq!(find("a").unwrap().verb, "add"); // alias
    assert_eq!(find("edit").unwrap().verb, "modify"); // alias
    assert!(find("nope").is_none());
}

#[test]
fn after_help_lists_examples_notes_and_see_also() {
    let h = after_help("init");
    assert!(h.contains("EXAMPLES"), "{h}");
    assert!(h.contains("tasqx init keuken-verbouwen"), "{h}");
    assert!(h.contains("See also"), "{h}");
    // plain text only — no ANSI escape bytes
    assert!(!h.contains('\x1b'), "after_help must be plain: {h:?}");
}

#[test]
fn after_help_of_unknown_verb_is_empty() {
    assert_eq!(after_help("nope"), "");
}

/// #228.2: `undo --help` read as if it undid "the last thing" generally,
/// but on any active store the newest event is almost always `add`,
/// `done` or `modify` — none of the five undoable operations — so `undo`
/// is unreachable in practice the moment one of those lands. The help
/// must say so plainly rather than let the reader learn it from a
/// `conflict` error every time.
#[test]
fn undo_help_says_one_blocking_event_walls_off_everything_before_it() {
    let h = after_help("undo");
    assert!(
        h.contains("permanently blocks undo"),
        "`undo --help` must say a non-undoable event permanently blocks \
         reaching back further, not just refuse the newest one: {h}"
    );
}
