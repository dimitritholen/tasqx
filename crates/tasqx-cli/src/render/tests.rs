//! What makes stored text safe to print, and which statuses are open.

use super::*;

/// The CLI and core are separately deployable — `tasqx` talks to a daemon it
/// did not necessarily ship with — so a status string this binary cannot
/// parse can genuinely arrive on the wire. The old `!matches!(status, "done"
/// | "cancelled")` called such a status open purely as a side effect of not
/// recognising it; now it is a stated rule, and this test is what stops
/// someone "tidying" the fallback to `false`. Flip the `map_or` default and
/// an unknown status disappears from open counts, the overdue list and the
/// tag roll-up at once — three wrong numbers, no error.
#[test]
fn an_unknown_wire_status_is_treated_as_open() {
    for unknown in ["", "snoozed", "DONE", "canceled", "archived"] {
        assert!(
            status_is_open(unknown),
            "{unknown:?} should fall back to open"
        );
    }
    // ...while the statuses core actually defines still answer for themselves.
    for s in tasqx_core::types::Status::ALL {
        assert_eq!(status_is_open(s.as_str()), s.is_open(), "{s:?}");
    }
}

#[test]
fn san_strips_control_and_escape_bytes() {
    // A title carrying a screen-clear + OSC title-set + cursor move: every
    // control byte is removed (tab replaced with a space — see
    // `san_replaces_tab_with_a_space_instead_of_deleting_it` — everything
    // else dropped outright), printable text survives.
    let malicious = "\x1b[2Jpwned\x1b]0;evil\x07\x08 ok\ttab";
    let clean = san(malicious);
    assert!(!clean.contains('\x1b'), "escape byte leaked: {clean:?}");
    assert!(!clean.contains('\x07') && !clean.contains('\x08'));
    assert!(!clean.contains('\t'), "a raw tab expands in any terminal and shifts every column to its right on that row — the misalignment D51 exists to end (D19/#234 item 10)");
    assert_eq!(
        clean, "[2Jpwned]0;evil ok tab",
        "printable kept, tab replaced with a visible space (#229 item 11)"
    );
}

/// #229 item 11: a newline in a single-line field (title, source,
/// snippet) was deleted by `san` rather than replaced, so `"line1\nline2"`
/// rendered as one welded word `"line1line2"` — actively misleading in
/// both `list` and `show`. A newline becomes a visible space instead,
/// same treatment as tab, while `san_multiline` (paragraph text) is left
/// untouched — it keeps real newlines on purpose.
#[test]
fn san_replaces_newline_with_a_space_instead_of_deleting_it() {
    assert_eq!(
        san("line1\nline2"),
        "line1 line2",
        "a deleted newline welds two lines into one misleading word (#229 item 11)"
    );
}

/// `san_multiline` is `san` minus the newline drop: a stored doc's
/// paragraph breaks and list items survive, while a bare escape byte
/// smuggled inside the same body still does not (#195).
#[test]
fn san_multiline_keeps_newlines_and_still_strips_escape_bytes() {
    let doc = "# Runbook\n\nDeploys go\x1bthrough\n\n- step one\n- step two\ttabbed";
    let clean = san_multiline(doc);
    assert_eq!(
        clean, "# Runbook\n\nDeploys gothrough\n\n- step one\n- step two\ttabbed",
        "newlines and tabs kept, the lone escape byte dropped"
    );
    assert!(!clean.contains('\x1b'), "escape byte leaked: {clean:?}");
    assert_eq!(
        clean.matches('\n').count(),
        doc.matches('\n').count(),
        "every newline in the source must survive: {clean:?}"
    );
}

/// #290: a mark that turns the direction of text is no control character, and
/// one in a title turns the words around it on the line. Right-to-left letters
/// are text and keep their order.
#[test]
fn both_printed_forms_drop_the_marks_that_turn_text() {
    let turned = "a\u{202a}b\u{202e}c\u{202c}d\u{2066}e\u{2069}f\u{200e}g\u{200f}h\u{61c}i";
    let letters = "\u{634}\u{627}\u{64a} \u{5d0}\u{5d1}";
    for form in [san, san_multiline] {
        assert_eq!(form(turned), "abcdefghi");
        assert_eq!(form(letters), letters);
    }
}
