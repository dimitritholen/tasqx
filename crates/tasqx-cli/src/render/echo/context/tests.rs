//! Which facts a card draws, and when a fact is none.

use jiff::Timestamp;
use serde_json::{json, Value};

use crate::render::echo::lifecycle::{added, done, started};
use crate::render::echo::links::{tag_changed, Change};
use crate::render::echo::modified::{modified, status_changed};
use crate::render::echo::test_support::{bold_runs, no_color, now, plain, set, task, unicode};
use crate::render::echo::undone::undone;
use crate::render::echo::Titles;
use crate::theme;
use crate::theme::{Caps, Ctx};

/// D126, amendment 3: a closed task draws no urgency, and a zero is not a fact.
#[test]
fn a_closed_task_draws_no_urgency_and_no_zero() {
    let ctx = unicode(120);
    let mut t = task();
    t["status"] = json!("done");
    let out = done(
        &ctx,
        &json!({ "tracked": "PT0S", "estimate": "PT4H" }),
        &t,
        &Titles::new(),
        now(),
    );
    let l = out.lines().nth(1).unwrap();
    assert!(!l.contains("17.2") && !l.contains('▄'), "{out}");
    assert!(!l.contains("0s"), "{out}");
    assert!(l.contains("est 4h"), "{out}");
    let worked = done(
        &ctx,
        &json!({ "tracked": "PT3H", "estimate": "PT4H" }),
        &t,
        &Titles::new(),
        now(),
    );
    let l = worked.lines().nth(1).unwrap();
    assert!(
        l.contains("tracked 3h of 4h") && !l.contains("est 4h"),
        "rule 11: {worked}"
    );

    t["status"] = json!("cancelled");
    let out = status_changed(&ctx, "cancelled", &json!({}), &t, &Titles::new(), now());
    assert!(!out.contains("17.2"), "{out}");
}

/// D126 (b), review round 3: the case the every-echo guard (`echo/tests.rs`)
/// could not see. Its fixture is neither overdue nor in the top urgency band, so the two
/// roles that are bold by default and paint facts a write never touched —
/// `overdue` on a late deadline, the ramp's top band on the figure — were
/// never exercised. Under `NO_COLOR` a `tag` on an overdue, 18.1-urgency task
/// bolded `▄▄▄▄ 18.1` and `2d ago` and NOT the tag it had just added, which is
/// the one thing it changed.
#[test]
fn bold_is_the_write_on_an_overdue_task_in_the_danger_band() {
    let t = json!({
        "short_id": 48, "title": "Renew the TLS certificate",
        "status": "pending", "priority": "H", "urgency": 18.1,
        "project": "work", "due": "2026-09-09T09:00:00Z",
        "tags": ["ops"], "_rev": 2, "blocked": false, "unmet_blockers": [],
    });
    let mono = Ctx::new(
        theme::builtin("mono").expect("mono is built in"),
        Caps {
            depth: theme::ColorDepth::Truecolor,
            ansi: true,
            unicode: true,
        },
    )
    .with_cols(120);
    let line2 = |out: String| out.lines().nth(1).unwrap().to_string();
    for (label, ctx) in [("NO_COLOR", no_color(120)), ("mono", mono)] {
        // The deadline is two days past and the score is in the top band, and
        // this write touched neither.
        let tagged = line2(tag_changed(
            &ctx,
            &json!({}),
            &t,
            Change::Added,
            &["urgent".into()],
            now(),
        ));
        assert_eq!(
            bold_runs(&tagged),
            ["tagged", "+urgent"],
            "{label}: {tagged:?}"
        );
        assert!(tagged.contains("2d ago"), "{label}: {tagged:?}");
        assert!(tagged.contains("18.1"), "{label}: {tagged:?}");

        // And a start, which changes nothing a fact on the line carries.
        let started = line2(started(&ctx, &json!({}), &t, &Titles::new(), now()));
        assert_eq!(bold_runs(&started), ["started"], "{label}: {started:?}");
    }
}

/// A changed fact is bold and never dim: `mono` paints `project` dim, and
/// bold on top of dim rendered dim, so a changed project was invisible.
#[test]
fn a_changed_fact_is_never_dim() {
    let mono = Ctx::new(
        theme::builtin("mono").expect("mono is built in"),
        Caps {
            depth: theme::ColorDepth::Truecolor,
            ansi: true,
            unicode: true,
        },
    )
    .with_cols(160);
    let out = modified(
        &mono,
        &task(),
        &set(&[("project", json!("mobile"))]),
        &[],
        now(),
    );
    let line = out.lines().nth(1).unwrap();
    for sgr in line.split('\u{1b}').skip(1) {
        let codes: Vec<&str> = sgr
            .trim_start_matches('[')
            .split('m')
            .next()
            .unwrap_or("")
            .split(';')
            .collect();
        assert!(
            !(codes.contains(&"1") && codes.contains(&"2")),
            "bold and dim at once: {line:?}"
        );
    }
}

/// A zero is not a fact (D126 c), on the two echoes that measure a span
/// rather than a score. Review round 4: the rule was guarded on `done` and
/// `cancel` only, so a re-`start` inside the same second printed
/// `already running   for 0s`, and an undone stop of a just-closed interval
/// `undid stop   for 0s` — reachable only in the first second, and a zero
/// either way. `already running` on its own says everything true of it.
#[test]
fn a_zero_span_is_not_a_fact_either() {
    let t = task();
    let n: Timestamp = "2026-09-12T09:00:00Z".parse().expect("a fixed now");
    let same_second =
        json!({ "already_running": true, "interval_started": "2026-09-12T09:00:00Z" });
    let restart = started(&unicode(120), &same_second, &t, &Titles::new(), n);
    let line = restart.lines().nth(1).expect("a second line");
    assert!(line.contains("already running"), "{restart}");
    assert!(!line.contains("for 0s"), "a zero span printed: {restart}");

    let undo = undone(
        &unicode(120),
        &json!({
            "reverted": { "event": "e1", "op": "stop", "ts": "t" },
            "short_id": 50,
            "restored": { "interval_started": "2026-09-12T09:00:00Z" },
        }),
        &t,
        &Titles::new(),
        n,
    );
    let line = undo.lines().nth(1).expect("a second line");
    assert!(line.contains("undid stop"), "{undo}");
    assert!(!line.contains("for 0s"), "a zero span printed: {undo}");

    // One second later it is a fact again, so the rule is about the zero and
    // not about dropping the span.
    let later = started(
        &unicode(120),
        &same_second,
        &t,
        &Titles::new(),
        "2026-09-12T09:00:01Z".parse().expect("a second later"),
    );
    assert!(
        later
            .lines()
            .nth(1)
            .expect("a second line")
            .contains("for 1s"),
        "{later}"
    );
}

/// A zero is not a fact (D126 c): a fresh task with no priority and no
/// deadline has urgency 0, and every echo drew `- ▁▁▁▁ 0.0` for it.
#[test]
fn a_zero_urgency_is_not_a_fact() {
    let mut t = task();
    t["urgency"] = json!(0.0);
    t["priority"] = Value::Null;
    for out in [
        added(&unicode(120), &t, now()),
        added(&plain(120), &t, now()),
        status_changed(
            &unicode(120),
            "reopened",
            &json!({}),
            &t,
            &Titles::new(),
            now(),
        ),
    ] {
        let l = out.lines().nth(1).unwrap();
        assert!(!l.contains("0.0") && !l.contains('▁'), "{out}");
    }
}

/// #1124: the store and every screen speak UTC, so a clock in an echo says so;
/// a CEST user reading `tomorrow 17:00` would otherwise take it for local time.
/// A day with no clock needs no tag.
#[test]
fn a_clock_in_a_date_echo_carries_its_zone() {
    let mut t = task();
    t["remind"] = json!("2026-09-12T09:00:00Z");
    t["scheduled"] = json!("2026-09-12T00:00:00Z");
    let all = set(&[
        ("due", json!("x")),
        ("remind", json!("x")),
        ("scheduled", json!("x")),
    ]);
    for ctx in [unicode(120), plain(120)] {
        let out = modified(&ctx, &t, &all, &[], now());
        assert!(out.contains("due tomorrow 17:00 UTC"), "{out}");
        assert!(out.contains("remind tomorrow 09:00 UTC"), "{out}");
        assert!(out.contains("sched tomorrow"), "{out}");
        assert!(!out.contains("sched tomorrow UTC"), "{out}");
    }
}
