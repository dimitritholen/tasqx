//! The card layout.

use jiff::Timestamp;
use serde_json::json;
use tasqx_core::markdown::TimeFormat;

use crate::render::detail::plain::task_detail;
use crate::render::test_support::*;
use crate::render::width;
use crate::theme;
use crate::theme::{Caps, Ctx};

/// The rail card (the C variant that superseded the D76 ledger): every
/// line of the detail begins with the status rail, so the card reads as
/// one object even where a value is blank.
#[test]
fn the_show_card_draws_the_rail_on_every_line() {
    let ctx = Ctx::new(theme::default_theme(), card_caps());
    let out = task_detail(&ctx, &full_task(), crate::clock::now());
    for line in out.lines() {
        assert!(
            line.starts_with('▌'),
            "a line escaped the rail: {line:?}\n{out}"
        );
    }
}

/// The ledger never wrapped: a long title ran past the terminal edge and
/// the rule under it stopped at 80 while the title did not. The rail card
/// wraps title, values and annotations at the terminal width — and wraps
/// rather than truncates, so no word of the user's own text is lost.
#[test]
fn the_show_card_wraps_instead_of_overflowing_or_truncating() {
    let ctx = Ctx::new(theme::default_theme(), card_caps()).with_cols(60);
    let mut t = full_task();
    t["title"] = json!("word ".repeat(40).trim().to_string());
    t["annotations"] = json!([{"body": "note ".repeat(50).trim().to_string()}]);
    let out = task_detail(&ctx, &t, crate::clock::now());
    for line in out.lines() {
        assert!(
            width(line) <= 60,
            "a line overflowed the terminal: {line:?}\n{out}"
        );
    }
    assert_eq!(
        out.matches("word").count(),
        40,
        "the wrap dropped or cut part of the title:\n{out}"
    );
    assert_eq!(
        out.matches("note").count(),
        50,
        "the wrap dropped or cut part of the annotation:\n{out}"
    );
}

/// #76.2: a multi-line annotation (markdown headers, a list, a table)
/// used to come out as one unbroken run — `san` turned every `\n` into a
/// space before the card ever saw it, and the card's own wrap reflowed on
/// whitespace besides. Both had to change: the body must round-trip its
/// line breaks, and the card must respect them rather than re-flowing
/// them away.
#[test]
fn the_show_card_keeps_annotation_line_breaks() {
    let ctx = Ctx::new(theme::default_theme(), card_caps());
    let mut t = full_task();
    t["annotations"] = json!([{"body": "# Heading\n\n- one\n- two\n\n| a | b |\n|---|---|"}]);
    let out = task_detail(&ctx, &t, crate::clock::now());
    assert!(
        out.contains("# Heading"),
        "the heading line is gone:\n{out}"
    );
    assert!(out.contains("- one"), "the first list item is gone:\n{out}");
    assert!(
        out.contains("- two"),
        "the second list item is gone:\n{out}"
    );
    assert!(out.contains("| a | b |"), "the table row is gone:\n{out}");
    // The two list items must land on SEPARATE lines, not fused by a
    // whitespace-only reflow into "- one - two".
    assert!(
        !out.contains("- one - two"),
        "the line break between list items was collapsed:\n{out}"
    );
}

/// Short facts pair up two to a line (status beside priority), so the
/// card spends its height on content, not on a one-fact-per-line ledger.
#[test]
fn the_show_card_pairs_short_facts_on_one_line() {
    let ctx = Ctx::new(theme::default_theme(), card_caps());
    let out = task_detail(
        &ctx,
        &json!({
            "short_id": 7, "title": "pairing", "status": "pending",
            "priority": "M", "project": "work", "urgency": 4.3
        }),
        crate::clock::now(),
    );
    // D122 folded priority into the urgency cell, so the short pair is now
    // status and urgency.
    let paired = out
        .lines()
        .any(|l| l.contains("status") && l.contains("urgency"));
    assert!(paired, "status and urgency did not share a line:\n{out}");
}

/// D122, rule 3: a detail view spells its instants as calendar days and
/// its durations as `5h`. Under the default `both` it printed
/// `2026-09-11T09:36:55.218763722Z (just now)` and `PT5H (5h)`.
#[test]
fn show_spells_dates_as_calendar_days_and_durations_once() {
    let now: Timestamp = "2026-09-11T11:00:00Z".parse().unwrap();
    for caps in [Caps::PLAIN, card_caps()] {
        let ctx = Ctx::new(theme::default_theme(), caps).with_time_format(TimeFormat::Both);
        let out = task_detail(&ctx, &detail_fixture(), now);
        assert!(out.contains("Wed (in 5 days)"), "{out}");
        assert!(out.contains("1 Sep (10 days ago)"), "{out}");
        for raw in ["T00:00:00Z", "T09:36", "PT5H", ".218763722"] {
            assert!(!out.contains(raw), "{raw:?} leaked into show:\n{out}");
        }
    }
}

/// D122, rule 11: a blocked task says what blocks it, once, by name. It
/// was `blocked true` beside `depends_on #51`; and every task that was
/// not blocked carried `blocked false`.
#[test]
fn a_blocked_task_names_its_blocker_once_and_others_say_nothing() {
    let now: Timestamp = "2026-09-11T11:00:00Z".parse().unwrap();
    let card = task_detail(
        &Ctx::new(theme::default_theme(), card_caps()),
        &detail_fixture(),
        now,
    );
    assert!(
        card.contains("⊘ blocked by #51 · Rate-limit the /search endpoint"),
        "{card}"
    );
    for gone in ["depends_on", "true", "false"] {
        assert!(!card.contains(gone), "{gone:?} still in the card:\n{card}");
    }
    let mut free = detail_fixture();
    free["blocked"] = json!(false);
    free["unmet_blockers"] = json!([]);
    let plain = task_detail(&Ctx::new(theme::default_theme(), Caps::PLAIN), &free, now);
    assert!(!plain.contains("blocked"), "{plain}");
    assert!(
        plain.contains("depends_on"),
        "a met dependency still shows: {plain}"
    );
}

/// D122: a running task says so in its status line, and priority sits in
/// the urgency cell it modifies (rule 5). Two rows each used to say half
/// of one fact.
#[test]
fn running_joins_the_status_and_priority_joins_the_urgency() {
    let now: Timestamp = "2026-09-11T11:00:00Z".parse().unwrap();
    let mut t = detail_fixture();
    t["status"] = json!("active");
    t["active_since"] = json!("2026-09-11T09:00:00Z");
    t["blocked"] = json!(false);
    let plain = task_detail(&Ctx::new(theme::default_theme(), Caps::PLAIN), &t, now);
    let status = plain.lines().find(|l| l.contains("status")).unwrap();
    assert!(
        status.contains("active") && status.contains("since"),
        "{plain}"
    );
    assert!(
        !plain.contains("running"),
        "a running row beside the status: {plain}"
    );
    assert!(!plain.contains("priority"), "{plain}");
    assert!(plain.contains("urgency    M 12.1"), "{plain}");
}

/// An open task past its deadline reads in `overdue` on the card, as its
/// row does in `list`. The card painted it in the plain emphasis every
/// other date got.
#[test]
fn an_overdue_deadline_is_painted_overdue_on_the_card() {
    let now: Timestamp = "2026-09-11T11:00:00Z".parse().unwrap();
    let ctx = Ctx::new(
        theme::default_theme(),
        Caps {
            depth: theme::ColorDepth::Truecolor,
            ansi: true,
            unicode: true,
        },
    );
    let mut t = detail_fixture();
    t["due"] = json!("2026-09-09T00:00:00Z");
    let out = task_detail(&ctx, &t, now);
    assert!(out.contains(&ctx.paint("overdue", "2d ago")), "{out:?}");
}

/// #714: on a terminal the card paired short facts two to a line, and a
/// check went through the same pairing — so `rev 1` shared its line with
/// `[x] Every renamed…` and short checks filled the left column. Checks,
/// their evidence and the notes print below the facts, one per line, at
/// every width.
#[test]
fn the_card_prints_checks_and_notes_below_the_facts_one_per_line() {
    let t = json!({
        "short_id": 51, "title": "Rename the symbols", "status": "pending",
        "priority": "M", "project": "tasqx", "urgency": 4.3,
        "created": "2026-09-01T10:00:00Z", "modified": "2026-09-02T10:00:00Z",
        "_rev": 1,
        "checks": [
            { "body": "Every renamed symbol has a row in the table", "state": "passed", "evidence": "the proof" },
            { "body": "ok", "state": "open", "evidence": null },
            { "body": "tests", "state": "failed", "evidence": null },
            { "body": "first\nsecond", "state": "open", "evidence": null },
            { "body": "", "state": "open", "evidence": null },
        ],
        "annotations": [{ "body": "a note" }],
    });
    for cols in [80, 94, 120, 200] {
        let ctx = Ctx::new(theme::default_theme(), card_caps()).with_cols(cols);
        let out = task_detail(&ctx, &t, crate::clock::now());
        let body: Vec<&str> = out
            .lines()
            .map(|l| l.trim_start_matches('▌').trim_start())
            .collect();
        let rev = body.iter().position(|l| l.starts_with("rev")).unwrap();
        for needle in [
            "1 [x] Every renamed symbol has a row in the table",
            "2 [ ] ok",
            "3 [!] tests",
            "the proof",
            "[1] a note",
        ] {
            let at = body.iter().position(|l| l.contains(needle));
            let at = at.unwrap_or_else(|| panic!("{needle:?} missing at {cols}:\n{out}"));
            assert!(
                at > rev && body[at].trim_start().starts_with(needle),
                "{needle:?} not on its own line below the facts at {cols} cols:\n{out}"
            );
        }
        // PR #78 review: a check body keeps its line breaks, as the
        // plain layout does, and an empty one still shows its marker.
        let second = body.iter().position(|l| *l == "second");
        assert!(
            second.is_some_and(|i| body[i - 1] == "4 [ ] first"),
            "a multi-line check body lost its break at {cols} cols:\n{out}"
        );
        assert!(
            body.iter().filter(|l| l.trim_end() == "5 [ ]").count() == 1,
            "an empty check lost its marker at {cols} cols:\n{out}"
        );
    }
}
