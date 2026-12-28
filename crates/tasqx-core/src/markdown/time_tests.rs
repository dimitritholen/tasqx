//! Where one unit of time gives way to the next.

use jiff::Timestamp;

use super::time::{fmt_instant, humanize_ago, humanize_span, DetailOpts, TimeFormat};

/// Every bucket boundary and rounding half-point `humanize_span` walks.
/// `90`/`3599`/`86399`/`129600` are the rounding-half and
/// independent-bucket-overflow cases (`3599s` rounds to `60 minutes`,
/// never crossing into the hour bucket).
#[test]
fn humanize_span_at_every_bucket_boundary_and_rounding_half_point() {
    const CASES: &[(i64, &str)] = &[
        (0, "0 seconds"),
        (1, "1 second"),
        (59, "59 seconds"),
        (60, "1 minute"),
        (89, "1 minute"),
        (90, "2 minutes"),
        (3599, "60 minutes"),
        (3600, "1 hour"),
        (86399, "24 hours"),
        (86400, "1 day"),
        (129600, "2 days"),
        (i64::MAX, "106751991167301 days"),
    ];
    for &(secs, prose) in CASES {
        assert_eq!(humanize_span(secs), prose, "humanize_span({secs})");
    }
}

/// `humanize_ago`'s own boundary: under a minute either way is "just now"
/// regardless of sign; at exactly a minute the real span takes over, and
/// the sign alone decides "ago" vs "in".
#[test]
fn humanize_ago_switches_from_just_now_at_the_minute_boundary() {
    let base = Timestamp::from_second(2_000_000_000).unwrap();
    let at = |delta: i64| Timestamp::from_second(2_000_000_000 + delta).unwrap();

    // then == now
    assert_eq!(humanize_ago(base, base), "just now");
    // 59s in the past / future: still "just now"
    assert_eq!(humanize_ago(at(-59), base), "just now");
    assert_eq!(humanize_ago(at(59), base), "just now");
    // exactly 60s: the span takes over, signed by direction. `then` in the
    // PAST (before `base`) reads "ago"; `then` in the FUTURE reads "in".
    assert_eq!(humanize_ago(at(-60), base), "1 minute ago");
    assert_eq!(humanize_ago(at(60), base), "in 1 minute");
    // a larger span, prose plural
    assert_eq!(humanize_ago(at(-7200), base), "2 hours ago");
    assert_eq!(humanize_ago(at(7200), base), "in 2 hours");
}

/// One rule for the CLI, the TUI, MCP and the desktop app, whose
/// `state/farOff.test.ts` runs the same cases (D387).
#[test]
fn a_deadline_is_as_far_off_as_the_shared_cases_say() {
    let cases = include_str!("../../tests/fixtures/deadline-distance.json");
    let cases: Vec<serde_json::Value> = serde_json::from_str(cases).expect("JSON");
    assert!(!cases.is_empty());
    for case in cases {
        let of = |key: &str| case[key].as_str().expect(key).to_string();
        crate::datetime::local_day::pinned::set(&of("posix"));
        let opts = DetailOpts {
            time: TimeFormat::Relative,
            now: of("now").parse().expect("now"),
        };
        assert_eq!(fmt_instant(&of("due"), &opts), of("core"), "{case}");
    }
}
