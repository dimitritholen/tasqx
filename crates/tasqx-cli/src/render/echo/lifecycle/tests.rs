//! Start, stop and done.

use super::*;
use serde_json::json;

use crate::render::echo::links::{dep_changed, Change};
use crate::render::echo::test_support::{now, task, unicode};
use crate::render::echo::Titles;
use crate::theme;
use crate::theme::{Caps, Ctx};

/// A total is not rounded into a false equality: 3h41m against a 4h estimate
/// read `tracked 4h of 4h`, which says the estimate is used up.
#[test]
fn a_tracked_total_is_not_rounded_into_its_estimate() {
    let out = stopped(
        &unicode(120),
        &json!({ "interval": "PT52M", "tracked": "PT3H41M" }),
        &task(),
        now(),
    );
    assert!(
        out.contains("stopped after 52m   tracked 3h41 of 4h"),
        "{out}"
    );
}

/// D126 (d): both sides of `of` at the same precision. The estimate was
/// rounded to one unit beside an exact total: 3h41 against a 3h30 estimate
/// read `tracked 3h41 of 4h`, under the estimate when it was 11m over.
#[test]
fn a_total_and_its_estimate_are_spelled_alike() {
    let ctx = unicode(120);
    let line = |tracked: &str, est: &str| {
        let mut t = task();
        t["estimate"] = json!(est);
        stopped(
            &ctx,
            &json!({ "interval": "PT5M", "tracked": tracked }),
            &t,
            now(),
        )
    };
    let over = line("PT3H41M", "PT3H30M");
    assert!(over.contains("tracked 3h41 of 3h30"), "{over}");
    let over = line("PT1H40M", "PT1H30M");
    assert!(over.contains("tracked 1h40 of 1h30"), "{over}");
    let under = line("PT3H41M", "PT4H");
    assert!(under.contains("tracked 3h41 of 4h"), "{under}");
}

/// Rule 11: a total that reads the same as the interval beside it is the
/// same fact twice, and is left off.
#[test]
fn a_total_that_reads_like_its_interval_is_not_repeated() {
    let out = stopped(
        &unicode(120),
        &json!({ "interval": "PT2H0M10S", "tracked": "PT2H0M50S" }),
        &task(),
        now(),
    );
    assert!(out.contains("stopped after 2h"), "{out}");
    assert!(!out.contains("tracked"), "{out}");
}

/// Finding #3 (audit-2026-09): `start`/`stop`/`done` confirmed an action
/// without ever naming the task, so a wrong ref printed a success line
/// identical to the right one — and `done` never compared tracked time
/// against the estimate, the entire payoff of `est:2h` at capture time.
#[test]
fn start_stop_done_name_the_task_and_done_compares_tracked_to_estimate() {
    let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN);
    let now = crate::clock::now();
    let none = Titles::new();

    let started_json = json!({
        "interval_started": "2026-09-09T10:43:48Z",
        "short_id": 144,
        "title": "Prod: mailbox sync 500 op staging",
    });
    let out = started(&ctx, &started_json, &started_json, &none, now);
    assert!(out.contains("#144"), "{out:?}");
    assert!(out.contains("Prod: mailbox sync 500 op staging"), "{out:?}");

    let stopped_json = json!({
        "interval": "PT12S", "tracked": "PT12S", "short_id": 9, "title": "some task"
    });
    let out = stopped(&ctx, &stopped_json, &stopped_json, now);
    assert!(out.contains("#9"), "{out:?}");
    assert!(out.contains("some task"), "{out:?}");
    assert!(
        out.contains("12s"),
        "must humanize the ISO duration: {out:?}"
    );

    let done_json = json!({
        "completed": "2026-09-09T10:44:18Z",
        "unblocked": [],
        "short_id": 144,
        "title": "Prod: mailbox sync 500 op staging",
        "tracked": "PT30S",
        "estimate": "PT2H",
    });
    let out = done(&ctx, &done_json, &done_json, &none, now);
    assert!(out.contains("#144"), "{out:?}");
    assert!(out.contains("Prod: mailbox sync 500 op staging"), "{out:?}");
    assert!(
        out.contains("tracked 30s of 2h"),
        "the tracked-vs-estimate clause is missing: {out:?}"
    );
}

/// Finding #9 (audit-2026-09): `start` on an already-active task and `dep`
/// on an already-existing edge both answered as if they had just done
/// something — the same "Started"/"now depends on" a genuine change gets.
#[test]
fn start_and_dep_say_already_instead_of_claiming_a_fresh_action() {
    let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN);
    let now = crate::clock::now();
    let none = Titles::new();

    let fresh = json!({
        "interval_started": "2026-09-09T10:35:52Z", "short_id": 1, "title": "restart",
        "already_running": false,
    });
    assert!(started(&ctx, &fresh, &fresh, &none, now).contains("started"));

    let idempotent = json!({
        "interval_started": "2026-09-09T10:35:52Z", "short_id": 1, "title": "restart",
        "already_running": true,
    });
    let out = started(&ctx, &idempotent, &idempotent, &none, now);
    assert!(
        out.contains("already running"),
        "must not claim a fresh start: {out:?}"
    );
    assert!(!out.contains("started"), "{out:?}");

    let fresh_dep =
        json!({ "short_id": 250, "depends_on": [249], "blocked": true, "inserted": true });
    let out = dep_changed(&ctx, &fresh_dep, &fresh_dep, Change::Added, "249", now);
    assert!(
        out.contains("blocked by #249") && !out.contains("already"),
        "{out:?}"
    );

    let existing_dep =
        json!({ "short_id": 250, "depends_on": [249], "blocked": true, "inserted": false });
    let out = dep_changed(
        &ctx,
        &existing_dep,
        &existing_dep,
        Change::Added,
        "249",
        now,
    );
    assert!(
        out.contains("already blocked by #249"),
        "must not claim a fresh edge: {out:?}"
    );
}

/// A bare `add` inherits the default, so the confirmation has to say where
/// the task actually went — otherwise the landing project stays invisible
/// at the exact moment it matters.
#[test]
fn task_added_names_the_project_it_landed_in() {
    let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN);
    let now = crate::clock::now();
    let out = added(
        &ctx,
        &json!({ "short_id": 3, "title": "a task", "status": "pending",
                     "urgency": 5.0, "project": "work" }),
        now,
    );
    assert!(
        out.contains("work"),
        "the landing project is invisible: {out:?}"
    );

    // Finding #10 (audit-2026-09): a task landing with no default project
    // must SAY so, naming the way out — not just omit the suffix, which
    // reads identically to every other successful `add`.
    let none = added(
        &ctx,
        &json!({ "short_id": 4, "title": "homeless", "status": "pending",
                     "urgency": 5.0, "project": null }),
        now,
    );
    assert!(
        none.contains("no project"),
        "did not say the task landed nowhere: {none:?}"
    );
    assert!(
        none.contains("tasqx use"),
        "did not name the way out: {none:?}"
    );
}
