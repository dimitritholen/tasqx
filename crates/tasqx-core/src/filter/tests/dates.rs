//! Date bounds, and when a deadline counts as missed.

use super::*;

/// `due.before`/`due.after` are documented as STRICT, and the boundary was
/// the one input no test supplied: every fixture used a due either clearly
/// inside or clearly outside the bound, so `<` -> `<=` and `>` -> `>=`
/// both survived. A task due at exactly the bound appears as one extra row
/// in an otherwise correct list — the kind of off-by-one a user blames on
/// themselves rather than reporting.
#[test]
fn due_bounds_are_strict_at_the_exact_instant() {
    let bound = "2026-07-17T00:00:00Z";
    let ctx = MatchCtx {
        title: "",
        status: Status::Pending,
        priority: None,
        project: None,
        tags: &[],
        due: Some(bound),
        completed: None,
        blocked: false,
    };
    assert!(
        !parsed(&format!("due.before:{bound}")).matches(&ctx),
        "before is strict"
    );
    assert!(
        !parsed(&format!("due.after:{bound}")).matches(&ctx),
        "after is strict"
    );
    // One second either side still resolves the way the names promise.
    let earlier = MatchCtx {
        title: "",
        due: Some("2026-07-16T23:59:59Z"),
        ..ctx
    };
    assert!(parsed(&format!("due.before:{bound}")).matches(&earlier));
    let later = MatchCtx {
        title: "",
        due: Some("2026-07-17T00:00:01Z"),
        ..ctx
    };
    assert!(parsed(&format!("due.after:{bound}")).matches(&later));
}

/// J1/D27+D28 — a `due.before:`/`due.after:` bound takes the SAME grammar
/// `due:` takes, and the five spellings the tool's own error message
/// advertises must all select the row `due:tomorrow` wrote.
///
/// Before this, the bound was `s.parse::<Timestamp>().ok()` — strict RFC3339
/// and nothing else — so `tasqx list due.before:tomorrow` printed "No tasks"
/// with a task due tomorrow sitting in the store, exit 0. The accepted
/// spelling was the one a human is least likely to type, and every spelling
/// the tool *recommends* on a date error was rejected in silence.
#[test]
fn a_due_bound_accepts_every_spelling_the_tool_advertises() {
    // A Sunday, so `friday` and `eom` both resolve clear of the due below.
    let anchor: Timestamp = "2026-07-19T12:00:00Z".parse().expect("anchor");
    // Tomorrow MORNING, not tomorrow midnight. The bound is strict at the
    // exact instant (see `due_bounds_are_strict_at_the_exact_instant`, an
    // off-by-one this project has already paid for), and a bare date or
    // `tomorrow` resolves to 00:00 — so a task due at exactly 00:00 sits on
    // the boundary and is legitimately outside both sides of it. Putting the
    // fixture on that instant would test the boundary rule, not this one.
    let ctx = MatchCtx {
        title: "",
        status: Status::Pending,
        priority: None,
        project: None,
        tags: &[],
        due: Some("2026-07-20T09:00:00Z"),
        completed: None,
        blocked: false,
    };
    // Composed through `quote`, because a date is a VALUE like any other and
    // a multi-word one (`in 3 days`) is expressible only under D30's quoting
    // rule — unquoted it is three tokens, and the second is not a filter
    // term at all. That is the grammar working, not a gap: `due:` gets the
    // same protection from the shell's own quotes.
    for spelling in [
        "friday",
        "2026-07-25",
        "in 3 days",
        "eom",
        "2026-07-20T17:00",
    ] {
        let f = Filter::parse(&format!("due.before:{}", quote(spelling)), anchor)
            .unwrap_or_else(|e| panic!("due.before:{spelling:?} must parse: {e}"));
        assert!(
            f.matches(&ctx),
            "due.before:{spelling:?} must select a task due tomorrow"
        );
    }
    // The same grammar on the other side of the comparison — `tomorrow`
    // included, so no spelling in the advertised set goes unexercised.
    for spelling in ["today", "yesterday", "2026-07-19", "tomorrow"] {
        let f = Filter::parse(&format!("due.after:{spelling}"), anchor)
            .unwrap_or_else(|e| panic!("due.after:{spelling:?} must parse: {e}"));
        assert!(
            f.matches(&ctx),
            "due.after:{spelling:?} must select a task due tomorrow"
        );
    }
}

/// The other half, and the reason (a) alone would not be a fix: a bound the
/// date grammar cannot read is a caller error, and `instant_cmp` used to
/// spell it with the same `false` it uses for "this task has no due date".
/// One of those is a legitimate no-match; the other is a typo silently
/// answering "nothing is due" — unfalsifiable, exit 0. D27's rule for a
/// filter TOKEN applies unchanged to a bound VALUE: on a read path nothing
/// is lost by refusing, and the message must name the offending value.
#[test]
fn an_unparseable_due_bound_is_refused_and_named() {
    let anchor: Timestamp = "2026-07-19T12:00:00Z".parse().expect("anchor");
    for (input, offender) in [
        ("due.before:tomorow", "tomorow"),
        ("due.after:notadate", "notadate"),
        ("due.before:2026-13-45", "2026-13-45"),
        ("+api and due.before:fridya", "fridya"),
    ] {
        let err = Filter::parse(input, anchor)
            .expect_err("an unreadable date bound must be refused, not matched against")
            .to_string();
        assert!(
            err.contains(offender),
            "the error must name {offender:?}: {err}"
        );
    }
}

/// A relative bound must resolve ONCE for the whole query. It is evaluated
/// per row, so a bound re-resolved at match time would let `tomorrow` shift
/// mid-evaluation across a midnight boundary — two rows with the same `due`
/// answering differently in one list. Resolving at parse time is what makes
/// that unrepresentable, and this pins it: the parsed filter holds an
/// instant, so a later `now` cannot move it.
#[test]
fn a_relative_bound_is_resolved_once_at_parse_time() {
    let monday: Timestamp = "2026-07-20T12:00:00Z".parse().expect("anchor");
    let f = Filter::parse("due.before:tomorrow", monday).expect("parses");
    let just_inside = MatchCtx {
        title: "",
        status: Status::Pending,
        priority: None,
        project: None,
        tags: &[],
        due: Some("2026-07-21T00:00:00Z"),
        completed: None,
        blocked: false,
    };
    // `tomorrow` at Monday noon is 2026-07-21T00:00:00Z, and the bound is
    // strict — so the row exactly on it is out and one second earlier is in,
    // no matter how much later `matches` runs.
    assert!(
        !f.matches(&just_inside),
        "the bound must stay at the instant parse resolved"
    );
    let earlier = MatchCtx {
        title: "",
        due: Some("2026-07-20T23:59:59Z"),
        ..just_inside
    };
    assert!(f.matches(&earlier));
}

/// D131: a deadline with a time is late once that instant has passed; a
/// deadline typed without one is stored as midnight UTC and is late only
/// once its whole day has. The instant rule alone called a task due today
/// overdue one second past midnight; the day rule alone kept a task due at
/// 09:00 out of "overdue" until the next day.
#[test]
fn a_date_only_deadline_is_due_by_the_end_of_its_day() {
    let at = |s: &str| s.parse::<Timestamp>().expect("a real instant");
    let noon = at("2026-07-19T12:00:00Z");
    assert!(
        !is_overdue(true, Some("2026-07-19T00:00:00Z"), noon),
        "a date-only deadline today is not late at noon"
    );
    assert!(
        is_overdue(true, Some("2026-07-19T09:00:00Z"), noon),
        "a deadline at 09:00 today has passed by noon"
    );
    assert!(
        !is_overdue(true, Some("2026-07-19T17:00:00Z"), noon),
        "a deadline this evening has not"
    );
    assert!(
        !is_overdue(true, Some("2026-07-19T12:00:00Z"), noon),
        "a deadline with a time is missed once that instant passes, not at it"
    );
    assert!(
        is_overdue(true, Some("2026-07-18T00:00:00Z"), noon),
        "yesterday's date-only deadline is late"
    );
    assert!(
        is_overdue(
            true,
            Some("2026-07-19T00:00:00Z"),
            at("2026-07-20T00:00:00Z")
        ),
        "a date-only deadline is late from the first second of the next day"
    );
    assert!(
        !is_overdue(false, Some("2026-07-18T00:00:00Z"), noon),
        "a closed task is never overdue"
    );
}

/// One instant is one bound, however it is written: with a time it is a moment, also
/// on the second that stands for a date in the store. A bare date is the day (D387).
#[test]
fn a_bound_with_a_time_is_a_moment_and_a_bare_date_is_a_day() {
    crate::datetime::local_day::pinned::set("EET-2");
    let now: Timestamp = "2026-07-10T12:00:00Z".parse().expect("now");
    let holds = |filter: &str, due: &str| {
        let ctx = MatchCtx {
            title: "",
            status: Status::Pending,
            priority: None,
            project: None,
            tags: &[],
            due: Some(due),
            completed: None,
            blocked: false,
        };
        Filter::parse(filter, now).expect(filter).matches(&ctx)
    };
    // 01:30, 02:00 as it is stored, 02:30, and the date, which begins at 00:00.
    let half_past_one = "2026-07-16T23:30:00Z";
    let two = "2026-07-17T00:00:00.001Z";
    let half_past_two = "2026-07-17T00:30:00Z";
    let date = "2026-07-17T00:00:00Z";
    for bound in [
        "2026-07-17T00:00:00Z",
        "2026-07-17T02:00:00+02:00",
        "2026-07-17T02:00",
    ] {
        let split = [half_past_one, date, two, half_past_two].map(|due| {
            let before = holds(&format!("due.before:{bound}"), due);
            (before, holds(&format!("due.after:{bound}"), due))
        });
        let (before, after, on) = ((true, false), (false, true), (false, false));
        assert_eq!(split, [before, before, on, after], "{bound}");
    }
    let day = "due.before:2026-07-17";
    assert!(![half_past_one, date, two].iter().any(|due| holds(day, due)));
    // The last second of a day in UTC is 01:59:59 here, and no period end.
    assert!(holds("due.before:2026-07-16T23:59:59Z", half_past_one));
    assert!(!holds("due.before:2026-07-16T23:59:59Z", two));
}
