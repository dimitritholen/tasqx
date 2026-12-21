//! How an instant and a duration are written: exact, relative or both, and what a
//! value that cannot be read falls back to.

use crate::at;
use serde_json::{json, Value};
use tasqx_core::markdown::{task_detail, DetailOpts, TimeFormat};

fn opts(time: TimeFormat) -> DetailOpts {
    DetailOpts {
        time,
        now: at("2026-07-29T11:00:00Z"),
    }
}

#[test]
fn relative_formatting_replaces_the_instant_and_the_duration() {
    let task = json!({
        "short_id": 76, "title": "Papercuts", "status": "pending",
        "priority": "L", "urgency": 1.8, "project": "p",
        "estimate": "PT2H",
        "created": "2026-07-29T09:00:58Z", "modified": "2026-07-29T09:00:58Z",
        "_rev": 1
    });
    let out = task_detail(&task, &opts(TimeFormat::Relative));
    assert!(out.contains("| created | 2 hours ago |"), "got:\n{out}");
    assert!(out.contains("| estimate | 2h |"), "got:\n{out}");
    assert!(!out.contains("2026-07-29T09:00:58Z"), "got:\n{out}");
}

#[test]
fn both_shows_the_exact_value_with_the_readable_one_in_parentheses() {
    let task = json!({
        "short_id": 76, "title": "Papercuts", "status": "pending",
        "priority": "L", "urgency": 1.8, "project": "p",
        "estimate": "PT2H",
        "created": "2026-07-29T09:00:58Z", "modified": "2026-07-29T09:00:58Z",
        "_rev": 1
    });
    let out = task_detail(&task, &opts(TimeFormat::Both));
    assert!(
        out.contains("| created | 2026-07-29T09:00:58Z (2 hours ago) |"),
        "got:\n{out}"
    );
    assert!(out.contains("| estimate | PT2H (2h) |"), "got:\n{out}");
}

#[test]
fn a_future_instant_reads_as_in_rather_than_ago() {
    let task = json!({
        "short_id": 9, "title": "Due soon", "status": "pending",
        "priority": "H", "urgency": 18.0, "project": "p",
        "due": "2026-07-30T11:00:00Z",
        "created": "2026-07-29T11:00:00Z", "modified": "2026-07-29T11:00:00Z",
        "_rev": 1
    });
    let out = task_detail(&task, &opts(TimeFormat::Relative));
    assert!(out.contains("| due | in 1 day |"), "got:\n{out}");
}

/// Build a task whose only interesting field is `estimate`.
fn with_estimate(estimate: &str) -> Value {
    json!({
        "short_id": 1, "title": "Estimated", "status": "pending",
        "priority": null, "urgency": 0.0, "project": null,
        "estimate": estimate,
        "created": "2026-07-29T09:00:00Z", "modified": "2026-07-29T09:00:00Z",
        "_rev": 1
    })
}

/// The view must read every duration the STORE accepts, not a subset of it.
///
/// `datetime::parse_duration` validates an ISO estimate with
/// `util::duration_secs` and stores it verbatim, so `estimate:P2W` reaches the
/// renderer as the literal `P2W`. A second, narrower reader that knew only
/// D/H/M/S answered `None` for it, and `TimeFormat::Relative` — which promises
/// the readable form INSTEAD of the ISO one — silently handed back the raw ISO
/// string it was asked to replace. The two readers are now one.
#[test]
fn a_calendar_unit_estimate_humanizes_instead_of_leaking_its_iso_string() {
    for (estimate, human) in [
        ("P2W", "336h"),
        ("P1Y", "8760h"),
        ("P1M", "720h"),
        ("P1WT12H", "180h"),
    ] {
        let out = task_detail(&with_estimate(estimate), &opts(TimeFormat::Relative));
        assert!(
            out.contains(&format!("| estimate | {human} |")),
            "{estimate} must render as {human}, got:\n{out}"
        );
        assert!(
            !out.contains(estimate),
            "{estimate} must not survive into a relative view, got:\n{out}"
        );
    }
}

/// Presentation may not fail (DESIGN.md), and `task_detail` is public API — so
/// "no store writes a duration this big" is not a defence. It reached the
/// renderer before this test existed, through a reader whose `* 86_400` and
/// `+=` were unchecked: this panicked in debug and printed a wrapped, negative
/// total in release. `util::duration_secs` is checked throughout and answers
/// `None`, which lands in the raw-string fallback.
#[test]
fn an_overflowing_duration_falls_back_rather_than_panicking_or_wrapping() {
    for absurd in [
        "PT999999999999999999H",
        "P999999999999999999D",
        "P9223372036854775807Y",
        "P9223372036854775807W",
    ] {
        for time in [TimeFormat::Iso, TimeFormat::Relative, TimeFormat::Both] {
            let out = task_detail(&with_estimate(absurd), &opts(time));
            assert!(
                out.contains(&format!("| estimate | {absurd} |")),
                "{absurd} must fall back to itself, got:\n{out}"
            );
            assert!(
                !out.contains("| estimate | -") && !out.contains(" (-"),
                "a wrapped negative total must never reach the view, got:\n{out}"
            );
        }
    }
}

/// The case the test above does NOT reach, and the one that actually shipped
/// broken.
///
/// All four inputs there are ones `util::duration_secs` refuses, so they never
/// touch the arithmetic. A bare seconds count does: `PT9223372036854775807S`
/// parses to `Some(i64::MAX)` — the store's own validator accepts it — and then
/// `round_div`'s old `(secs + unit / 2) / unit` overflowed. Debug builds
/// panicked, so `tasqx_get_task` answered `{"error":{"code":-32603}}` instead of
/// the task; the release profile ships without `overflow-checks`, so it wrapped
/// silently and rendered `| estimate | -106751991167300d |`.
///
/// The silent wrap is the worse half: a panic at least announces itself, and a
/// view that degrades to an error envelope is exactly what D49 forbids by making
/// it worse than the plain JSON it replaced.
#[test]
fn a_duration_at_the_integer_ceiling_neither_panics_nor_wraps() {
    // Not a hypothetical: `tasqx add x --estimate PT9223372036854775807S` is
    // accepted today, and `store.import` reaches the same value through
    // `tracked_seconds`, which no user ever types.
    assert_eq!(
        tasqx_core::datetime::duration_secs("PT9223372036854775807S"),
        Some(i64::MAX),
        "this test is only meaningful while the shared reader ACCEPTS this input"
    );

    for time in [TimeFormat::Iso, TimeFormat::Relative, TimeFormat::Both] {
        let out = task_detail(&with_estimate("PT9223372036854775807S"), &opts(time));
        assert!(
            !out.contains("| estimate | -") && !out.contains(" (-"),
            "a wrapped negative total must never reach the view, got:\n{out}"
        );
        assert!(
            out.contains("| estimate |"),
            "the row must still render, got:\n{out}"
        );
    }
}

#[test]
fn an_unparseable_instant_falls_back_to_the_raw_value_rather_than_panicking() {
    let task = json!({
        "short_id": 1, "title": "Broken", "status": "pending",
        "priority": null, "urgency": 0.0, "project": null,
        "created": "not-a-timestamp", "modified": "not-a-timestamp",
        "_rev": 1
    });
    let out = task_detail(&task, &opts(TimeFormat::Relative));
    assert!(out.contains("| created | not-a-timestamp |"), "got:\n{out}");
}
