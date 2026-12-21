//! Wrapping prose, and dropping facts.

use super::*;
use serde_json::json;

use crate::render::test_support::*;
use crate::render::{agenda_text, next_task, project_table, report, summary_line};
use crate::theme;
use crate::theme::{Caps, Ctx};

/// #346: the prose `next`, `agenda`, `projects` and `report` print wraps at
/// words to the terminal. The onboarding hint was one 100-cell line and the
/// agenda's undated note 95, so a 60-column terminal broke both mid-word.
#[test]
fn prose_under_a_screen_wraps_at_the_terminal_width() {
    use unicode_width::UnicodeWidthStr;
    let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN).with_cols(60);
    let empty = json!({ "tasks": [], "projects": [], "groups": [], "store_empty": true });
    let payload = agenda_payload(vec![
        dated(1, "on a day", "2026-08-05T00:00:00Z", ""),
        dated(2, "no dates at all", "", ""),
        dated(3, "far out", "2026-12-24T00:00:00Z", ""),
    ]);
    let mut over = Vec::new();
    for (name, out) in [
        ("next", next_task(&ctx, &empty, anchor())),
        ("projects", project_table(&ctx, &empty)),
        ("report", report(&ctx, &empty, "project", None)),
        ("agenda", agenda_text(&ctx, &agenda_of(&payload, 14))),
    ] {
        assert!(!out.trim().is_empty(), "{name} printed nothing");
        for l in out.lines().filter(|l| l.width() > 60) {
            over.push(format!("{name} ({}): {l}", l.width()));
        }
    }
    assert!(over.is_empty(), "wider than 60:\n{}", over.join("\n"));
}

/// #346: a command quoted in a note is not broken across two lines. The
/// first wrap of the agenda's undated note at 80 columns ended one line on
/// `` `tasqx `` and began the next on `` list` shows them ``, which is a
/// command a reader cannot paste.
#[test]
fn prose_never_breaks_a_quoted_command() {
    let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN).with_cols(80);
    let note = "7 undated — no due or scheduled date, so nothing puts them on a day; \
                    `tasqx list` shows them";
    let out = prose(&ctx, None, note, "");
    assert!(out.lines().count() > 1, "the fixture must wrap: {out:?}");
    for l in out.lines() {
        assert_eq!(
            l.matches('`').count() % 2,
            0,
            "a quoted command was split: {out:?}"
        );
    }
    assert_eq!(
        out.split_whitespace().collect::<Vec<_>>().join(" "),
        note,
        "the words changed: {out:?}"
    );
}

/// #346 review: a stray backtick does not turn the rest of a note into one
/// word. The unrecognized-status note embeds raw store text and the miss
/// hint the query as typed, so either can carry one.
#[test]
fn prose_holds_only_paired_backticks() {
    use unicode_width::UnicodeWidthStr;
    let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN).with_cols(60);
    let note = "every term was required: \"it`s\" and then enough further words \
                    that the note cannot fit on one sixty-column line";
    let out = prose(&ctx, None, note, "");
    for l in out.lines() {
        assert!(l.width() <= 60, "{} cells: {l:?}\n{out}", l.width());
    }
}

/// Rule 9, through the one fitter since round 2 of #346 (`keep_ranked`):
/// the summary drops facts from the right until it fits, and the first
/// fact, the count, is kept whatever the width.
#[test]
fn the_summary_drops_facts_from_the_right() {
    // 40 is the narrowest width a Ctx takes (`Ctx::MIN_COLS`).
    let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN).with_cols(40);
    let parts = vec![
        ("card.strong", "44 tasks".to_string()),
        ("muted", "20 shown".to_string()),
        ("timer.active", "#49 #50 #51 running".to_string()),
        ("muted", "2 blocked".to_string()),
    ];
    // `2 blocked` would fit after the running fact is dropped; it goes
    // anyway, because a fact never outlives one ranked above it.
    let mid = ctx.mid().to_string();
    assert_eq!(
        summary_line(&ctx, None, parts),
        format!("44 tasks {mid} 20 shown")
    );
}
