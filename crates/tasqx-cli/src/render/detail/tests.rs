//! What the plain view and the card must agree on.

use jiff::Timestamp;
use serde_json::json;
use tasqx_core::markdown::TimeFormat;

use crate::render::added;
use crate::render::detail::plain::task_detail;
use crate::render::detail::test_support::detail_matrix;
use crate::render::test_support::*;
use crate::theme;
use crate::theme::{Caps, Ctx};

/// audit #143: `detail.time_format` is wired to the MCP `tasqx_get_task`
/// renderer only (`serve/mcp.rs`'s `McpServer::with_time_format`) — `show`
/// rendered byte-identical output under `iso`/`relative`/`both`, always the
/// raw ISO instant and the raw ISO-8601 duration.
#[test]
fn task_detail_honours_configured_time_format() {
    let now: Timestamp = "2026-09-09T12:00:00Z".parse().unwrap();
    let t = json!({
        "short_id": 2, "title": "timed task", "status": "pending",
        "urgency": 11.5, "project": "apollo",
        "due": "2026-09-10T00:00:00Z", "estimate": "PT4H", "tracked": "PT3H41M"
    });

    let iso_ctx = Ctx::new(theme::default_theme(), Caps::PLAIN).with_time_format(TimeFormat::Iso);
    let out_iso = task_detail(&iso_ctx, &t, now);
    assert!(
        out_iso.contains("2026-09-10T00:00:00Z"),
        "iso mode must keep the exact instant: {out_iso:?}"
    );
    assert!(
        out_iso.contains("PT4H"),
        "iso mode must keep the exact duration: {out_iso:?}"
    );

    let rel_ctx =
        Ctx::new(theme::default_theme(), Caps::PLAIN).with_time_format(TimeFormat::Relative);
    let out_rel = task_detail(&rel_ctx, &t, now);
    assert!(
        !out_rel.contains("2026-09-10T00:00:00Z"),
        "relative mode leaked the raw ISO instant: {out_rel:?}"
    );
    assert!(
        out_rel.contains("4h"),
        "estimate must read as a humanized duration, not PT4H: {out_rel:?}"
    );
    assert!(
        out_rel.contains("3h41"),
        "tracked is exact to the minute, not rounded to 4h: {out_rel:?}"
    );
    // D122: in the terminal, the relative forms are calendar days, rule 3
    // of docs/maintainers/terminal-style.md, not elapsed prose.
    assert!(
        out_rel.contains("tomorrow"),
        "a future due date must read as a calendar day: {out_rel:?}"
    );

    // The bug, precisely: every mode rendered the identical bytes.
    assert_ne!(
        out_iso, out_rel,
        "detail.time_format had no effect on `show`'s output"
    );
}

/// D132: every clock `show` prints is UTC, and the screen says so once —
/// on the first time value that carries a clock, not on every cell. Before
/// it, `today 17:00` read as the wall clock to anyone not on UTC.
#[test]
fn show_says_utc_once_on_its_first_clock() {
    let now: Timestamp = "2026-09-13T12:00:00Z".parse().unwrap();
    let t = json!({
        "short_id": 55, "title": "C", "status": "pending",
        "urgency": 8.0, "project": "work",
        "due": "2026-09-13T17:00:00Z", "scheduled": "2026-09-14T09:00:00Z",
        "created": "2026-09-01T10:00:00Z", "modified": "2026-09-13T11:00:00Z",
        "_rev": 2
    });
    for (layout, ctx) in [
        ("plain", Ctx::new(theme::default_theme(), Caps::PLAIN)),
        ("card", Ctx::new(theme::default_theme(), card_caps())),
    ] {
        let out = task_detail(&ctx, &t, now);
        assert_eq!(
            out.matches("UTC").count(),
            1,
            "{layout}: UTC must be said exactly once:\n{out}"
        );
        assert!(
            out.contains("today 17:00 UTC"),
            "{layout}: the marker is not on the first clock:\n{out}"
        );
    }
    // No clock on the screen, nothing to mark: a date is a date.
    let mut dated = t.clone();
    dated["due"] = json!("2026-09-20T00:00:00Z");
    dated["scheduled"] = json!("");
    dated["modified"] = json!("2026-09-10T11:00:00Z");
    let out = task_detail(&Ctx::new(theme::default_theme(), Caps::PLAIN), &dated, now);
    assert!(
        !out.contains("UTC"),
        "a clockless card grew a marker:\n{out}"
    );
    // `iso` prints the stored `…Z`, which already says it.
    let iso = Ctx::new(theme::default_theme(), Caps::PLAIN).with_time_format(TimeFormat::Iso);
    let out = task_detail(&iso, &t, now);
    assert!(!out.contains("UTC"), "iso mode doubled its Z:\n{out}");
}

/// D76's gate: the card belongs to VT terminals only. The plain path is
/// what every pipe, script and executed docs example reads, so it must
/// keep its exact old layout and never leak a frame glyph.
#[test]
fn the_cards_render_only_on_a_unicode_terminal() {
    let t = full_task();
    let plain = task_detail(
        &Ctx::new(theme::default_theme(), Caps::PLAIN),
        &t,
        crate::clock::now(),
    );
    assert!(
        plain.contains("  status     "),
        "the plain detail layout changed: {plain:?}"
    );
    assert!(
        !plain.contains('╭') && !plain.contains('─') && !plain.contains('▌'),
        "card glyphs leaked into the plain path: {plain:?}"
    );
    let card = task_detail(
        &Ctx::new(theme::default_theme(), card_caps()),
        &t,
        crate::clock::now(),
    );
    assert!(
        card.contains('▌') && !card.contains("  status     "),
        "unicode caps should render the rail card: {card:?}"
    );
    let added = added(
        &Ctx::new(theme::default_theme(), card_caps()),
        &t,
        crate::clock::now(),
    );
    assert!(
        added.starts_with('▌'),
        "the add card lost its rail: {added:?}"
    );
}

/// The two detail layouts must name the same facts, in the same
/// spellings. The plain view is the contract (its labels are what docs
/// and muscle memory know); this walks its label column and demands each
/// one appear in the card. Rename a row in one layout and not the other
/// and this is what goes red.
#[test]
fn the_detail_card_names_every_field_the_plain_view_names() {
    // Over the whole fixture matrix, not one all-fields task: with every
    // conditional toggled off in turn, a row CONDITION drifting between
    // the layouts fails here too, not only a renamed label.
    for (name, t) in detail_matrix() {
        let plain = task_detail(
            &Ctx::new(theme::default_theme(), Caps::PLAIN),
            &t,
            crate::clock::now(),
        );
        let card = task_detail(
            &Ctx::new(theme::default_theme(), card_caps()),
            &t,
            crate::clock::now(),
        );
        for line in plain.lines().skip(1) {
            let Some(first) = line.split_whitespace().next() else {
                continue;
            };
            if first == "·" {
                continue; // an annotation marker, not a field label
            }
            assert!(
                card.contains(first),
                "[{name}] the card lost the {first:?} row:\n{card}"
            );
        }
    }
    // And the full fixture still exercises the conditional rows at all.
    let plain = task_detail(
        &Ctx::new(theme::default_theme(), Caps::PLAIN),
        &full_task(),
        crate::clock::now(),
    );
    let labels = plain
        .lines()
        .skip(1)
        .filter_map(|l| l.split_whitespace().next())
        .filter(|w| *w != "·")
        .count();
    assert!(
        labels >= 15,
        "the parity scan saw only {labels} labels — full_task stopped \
             exercising the conditional rows and this guard is checking little"
    );
}

/// The same anomaly on the detail view, which does print status: `Done`
/// alone reads like a status the reader simply has not heard of yet.
#[test]
fn task_detail_marks_a_status_the_store_could_not_read() {
    let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN);
    let out = task_detail(
        &ctx,
        &json!({
            "short_id": 7, "title": "important work", "status": "Done",
            "status_unrecognized": true, "urgency": 1.0
        }),
        crate::clock::now(),
    );
    assert!(
        out.contains("Done"),
        "the stored value must survive to the screen: {out:?}"
    );
    assert!(
        out.contains("unrecognized"),
        "the anomaly must be labelled: {out:?}"
    );
    assert!(
        out.contains("pending"),
        "the five real statuses must be named: {out:?}"
    );
}

/// A task with no criteria gets no marker lines at all — the same rule the
/// budget row follows.
#[test]
fn a_task_without_criteria_renders_no_check_lines() {
    let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN);
    let t = json!({ "short_id": 1, "title": "t", "status": "pending", "checks": [] });
    let out = task_detail(&ctx, &t, crate::clock::now());
    for marker in ["[x]", "[!]", "[ ]"] {
        assert!(
            !out.contains(marker),
            "{marker} printed over nothing: {out}"
        );
    }
}

/// D139: the pair renders as one row, and only when a threshold was set —
/// `fresh_tokens` alone is a number with nothing to read it against, and
/// the TOKENS row already reports the spend.
#[test]
fn a_budget_renders_as_one_row_and_only_when_it_exists() {
    let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN);
    let with = json!({
        "short_id": 1, "title": "t", "status": "pending",
        "budget_tokens": 1000, "fresh_tokens": 1300, "over": true,
    });
    let out = task_detail(&ctx, &with, crate::clock::now());
    assert!(out.contains("1.3K / 1.0K fresh"), "{out}");
    assert!(out.contains("over"), "the verdict is on the row: {out}");

    let without = json!({
        "short_id": 1, "title": "t", "status": "pending",
        "budget_tokens": null, "fresh_tokens": 1300, "over": null,
    });
    let out = task_detail(&ctx, &without, crate::clock::now());
    assert!(
        !out.contains("budget"),
        "no threshold, no row — 1300 against nothing says nothing: {out}"
    );
}

/// The gauge must not be readable as a bill: cache reads are excluded from
/// it, so the row it prints and the TOKENS row are different numbers on
/// purpose and both have to be legible at once.
#[test]
fn the_budget_row_and_the_token_row_coexist() {
    let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN);
    let t = json!({
        "short_id": 1, "title": "t", "status": "pending",
        "budget_tokens": 1000, "fresh_tokens": 1300, "over": true,
        "tokens": [{
            "input_tokens": 900, "output_tokens": 400,
            "cache_read_tokens": 500_000, "cache_creation_tokens": 0,
            "confidence": "medium", "tool": "claude-code", "source": "self-report"
        }],
    });
    let out = task_detail(&ctx, &t, crate::clock::now());
    assert!(out.contains("1.3K / 1.0K fresh"), "the gauge: {out}");
    assert!(
        out.contains("cacheR 500.0K") || out.contains("cacheR 500000"),
        "and the spend, undiminished by the gauge's definition: {out}"
    );
}

/// #1124: `check set <ref> <n>` names a check by its 1-based position, so `show`
/// prints the position ahead of each marker, in both layouts.
#[test]
fn show_numbers_each_check_by_the_position_check_set_takes() {
    let t = json!({
        "short_id": 1, "title": "t", "status": "pending", "_rev": 1,
        "created": "2026-09-01T10:00:00Z", "modified": "2026-09-02T10:00:00Z",
        "checks": [
            { "body": "first", "state": "passed", "evidence": "the proof" },
            { "body": "second", "state": "open", "evidence": null },
        ],
    });
    for caps in [Caps::PLAIN, card_caps()] {
        let ctx = Ctx::new(theme::default_theme(), caps).with_cols(80);
        let out = task_detail(&ctx, &t, crate::clock::now());
        assert!(out.contains("1 [x] first"), "{out}");
        assert!(out.contains("2 [ ] second"), "{out}");
        let proof = out.lines().find(|l| l.contains("the proof")).unwrap();
        assert!(
            !proof.contains(['1', '2']),
            "evidence is not numbered: {out}"
        );
    }
}
