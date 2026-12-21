//! A recurring task: what completing it spawns, when, and what the new instance
//! carries (D2).

use crate::common::engine;
use crate::support::{count, plus_hours};
use jiff::Timestamp;
use serde_json::json;
use tasqx_core::{Engine, ErrorCode};

// ---- D2: recurrence — spawn-on-completion, collapse, transactional ----------

/// Seconds between two RFC3339 instants in a task JSON value's field.
fn secs(s: &str) -> i64 {
    s.parse::<Timestamp>().unwrap().as_second()
}

/// Total number of tasks currently stored (any status).
fn task_count(e: &Engine) -> i64 {
    count(&e.task_list(&json!({})).unwrap())
}

#[test]
fn completing_recurring_spawns_exactly_one_advanced_instance() {
    let e = engine();
    let due = plus_hours(48); // future, so completion is "on time" (now < due)
    let added = e
        .task_add(&json!({ "title": "water plants", "due": due, "recurrence": "every 3 days" }))
        .unwrap();
    assert_eq!(added["recurrence"], "every 3 days");

    let done = e
        .task_done(&json!({ "ref": added["short_id"].clone() }))
        .unwrap();
    let spawned = &done["spawned"];
    assert!(
        spawned.is_object(),
        "done result carries a spawned instance"
    );

    // Exactly one new instance: template (done) + spawn = 2 tasks total.
    assert_eq!(task_count(&e), 2);

    // The spawned due is advanced by exactly one period (3 days) from the anchor.
    let new_due = spawned["due"].as_str().unwrap();
    assert_eq!(secs(new_due) - secs(due.as_str()), 3 * 86_400);

    // Spawn carries the rule forward and is a fresh short_id.
    let got = e
        .task_get(&json!({ "ref": spawned["short_id"].clone() }))
        .unwrap();
    assert_eq!(got["recurrence"], "every 3 days");
    assert_eq!(got["status"], "pending");
    assert_ne!(spawned["short_id"], added["short_id"]);
    assert_eq!(spawned["status"], "pending");
}

#[test]
fn non_recurring_done_spawns_nothing() {
    let e = engine();
    let a = e
        .task_add(&json!({ "title": "one off", "due": plus_hours(24) }))
        .unwrap();
    let done = e
        .task_done(&json!({ "ref": a["short_id"].clone() }))
        .unwrap();
    assert!(done.get("spawned").is_none());
    assert_eq!(task_count(&e), 1);
}

#[test]
fn long_gap_collapses_to_a_single_catch_up() {
    let e = engine();
    // Anchor far in the past: many periods have been "missed".
    let a = e
        .task_add(&json!({
            "title": "stale", "due": "2020-01-01T09:00:00Z", "recurrence": "every 3 days"
        }))
        .unwrap();
    let done = e
        .task_done(&json!({ "ref": a["short_id"].clone() }))
        .unwrap();
    let spawned = &done["spawned"];

    // ONE catch-up instance, not a backfill storm.
    assert_eq!(task_count(&e), 2, "collapse to a single instance");

    // The single instance's due is in the future (anchor advanced past now).
    let new_due = spawned["due"].as_str().unwrap();
    assert!(
        secs(new_due) > tasqx_core::clock::now().as_second(),
        "next slot is in the future"
    );
    // And it is on the 3-day lattice from the original anchor.
    let anchor = secs("2020-01-01T09:00:00Z");
    assert_eq!((secs(new_due) - anchor) % (3 * 86_400), 0);
}

#[test]
fn weekly_on_days_spawns_a_listed_weekday() {
    let e = engine();
    let a = e
        .task_add(&json!({
            "title": "standup", "due": "2020-01-06T08:00:00Z", // a Monday, long ago
            "recurrence": "weekly on mon,wed,fri"
        }))
        .unwrap();
    let done = e
        .task_done(&json!({ "ref": a["short_id"].clone() }))
        .unwrap();
    let new_due = done["spawned"]["due"].as_str().unwrap();
    // The spawned weekday must be one of the listed days.
    let wd = new_due
        .parse::<Timestamp>()
        .unwrap()
        .to_zoned(jiff::tz::TimeZone::UTC)
        .date()
        .weekday();
    use jiff::civil::Weekday::*;
    assert!(
        matches!(wd, Monday | Wednesday | Friday),
        "got weekday {wd:?}"
    );
}

#[test]
fn completing_monthly_5th_friday_spawns_a_real_5th_friday() {
    // Regression: "monthly on the 5th friday" must NOT error/roll back in months
    // without a 5th Friday — it skips to the next month that has one. Anchor is
    // far in the past so the collapse loop crosses several 4-Friday months.
    let e = engine();
    let a = e
        .task_add(&json!({
            "title": "payroll", "due": "2020-01-31T09:00:00Z", // 5th Fri of Jan 2020
            "recurrence": "monthly on the 5th friday"
        }))
        .unwrap();
    let done = e
        .task_done(&json!({ "ref": a["short_id"].clone() }))
        .unwrap();
    assert!(
        done["spawned"].is_object(),
        "completion succeeds and spawns"
    );
    assert_eq!(task_count(&e), 2, "exactly one catch-up instance");

    let new_due = done["spawned"]["due"].as_str().unwrap();
    let d = new_due
        .parse::<Timestamp>()
        .unwrap()
        .to_zoned(jiff::tz::TimeZone::UTC)
        .date();
    // It is a Friday, in the future, and genuinely the 5th Friday of its month.
    assert_eq!(d.weekday(), jiff::civil::Weekday::Friday);
    assert!(
        secs(new_due) > tasqx_core::clock::now().as_second(),
        "next slot is in the future"
    );
    let fifth = d
        .nth_weekday_of_month(5, jiff::civil::Weekday::Friday)
        .unwrap();
    assert_eq!(d, fifth, "spawned date is the 5th Friday of its month");
}

#[test]
fn completing_monthly_day_31_clamps_to_month_end() {
    // "monthly on day 31" collapsed over a long gap must land on a valid month-end
    // (28/29/30/31) rather than erroring, exercising the clamp through the spawn.
    let e = engine();
    let a = e
        .task_add(&json!({
            "title": "invoice", "due": "2020-01-31T09:00:00Z",
            "recurrence": "monthly on day 31"
        }))
        .unwrap();
    let done = e
        .task_done(&json!({ "ref": a["short_id"].clone() }))
        .unwrap();
    assert_eq!(task_count(&e), 2);

    let new_due = done["spawned"]["due"].as_str().unwrap();
    let d = new_due
        .parse::<Timestamp>()
        .unwrap()
        .to_zoned(jiff::tz::TimeZone::UTC)
        .date();
    assert!(
        secs(new_due) > tasqx_core::clock::now().as_second(),
        "next slot is in the future"
    );
    // Day is 31, or the clamped last day of a shorter month.
    let expected = 31.min(d.last_of_month().day());
    assert_eq!(d.day(), expected, "day-31 rule clamps to month end");
}

/// #73: the occurrence `spawn_next` inserts is built field-by-field off the
/// template, so any one of `project`/`priority`/`estimate`/`budget_tokens`
/// silently dropping to `None`, or the tag-copy loop silently doing nothing,
/// left the whole workspace suite green. Pins the carry, and pins the other
/// half of the same shape on purpose: the occurrence is a fresh task, not a
/// clone, so its dependencies and all but the first annotation belong to the
/// instance that was just completed and do not ride along. D170 (finding
/// #628) moved the line: the oldest note (the description) and every check,
/// reset to open, DO carry — the next occurrence is the same work again.
#[test]
fn completing_recurring_carries_fields_but_not_relationships() {
    let e = engine();
    e.project_create(&json!({ "name": "ops" })).unwrap();
    let blocker = e.task_add(&json!({ "title": "blocker" })).unwrap();
    let bsid = blocker["short_id"].clone();

    let a = e
        .task_add(&json!({
            "title": "weekly review",
            "project": "ops",
            "tags": ["urgent", "review"],
            "priority": "H",
            "estimate": "PT2H",
            "budget_tokens": 50_000,
            "due": plus_hours(48), // future, so completion is "on time"
            "recurrence": "every 3 days",
        }))
        .unwrap();
    let sid = a["short_id"].clone();

    e.annotation_add(&json!({ "ref": sid, "body": "carried context" }))
        .unwrap();
    e.dependency_add(&json!({ "ref": sid, "depends_on": bsid }))
        .unwrap();
    e.check_add(&json!({ "ref": sid, "body": "reviewed" }))
        .unwrap();

    // The dependency is still open, so completion needs D150's override.
    let done = e.task_done(&json!({ "ref": sid, "force": true })).unwrap();
    let spawned_sid = done["spawned"]["short_id"].clone();
    let occ = e.task_get(&json!({ "ref": spawned_sid })).unwrap();

    // The five fields the audit found unasserted.
    assert_eq!(occ["project"], "ops", "project carries to the occurrence");
    let mut tags: Vec<&str> = occ["tags"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    tags.sort_unstable();
    assert_eq!(tags, ["review", "urgent"], "tags carry to the occurrence");
    assert_eq!(occ["priority"], "H", "priority carries to the occurrence");
    assert_eq!(
        occ["estimate"], "PT2H",
        "estimate carries to the occurrence"
    );
    assert_eq!(
        occ["budget_tokens"], 50_000,
        "budget_tokens carries to the occurrence"
    );

    // The deliberate non-carry: a fresh occurrence depends on nothing.
    assert!(
        occ["depends_on"].as_array().unwrap().is_empty(),
        "no depends_on carry over"
    );
    // D170: the description and the criteria DO carry, the checks reset.
    assert_eq!(occ["annotations"].as_array().unwrap().len(), 1);
    assert_eq!(occ["annotations"][0]["body"], "carried context");
    assert_eq!(occ["checks"].as_array().unwrap().len(), 1);
    assert_eq!(occ["checks"][0]["body"], "reviewed");
    assert_eq!(occ["checks"][0]["state"], "open");
    assert_eq!(occ["spawned_from"], sid);
}

#[test]
fn modify_can_set_and_clear_recurrence() {
    let e = engine();
    let a = e
        .task_add(&json!({ "title": "rent", "due": plus_hours(48) }))
        .unwrap();
    let r#ref = a["short_id"].clone();

    // Set a rule via modify.
    e.task_modify(&json!({ "ref": r#ref, "set": { "recurrence": "monthly on day 1" } }))
        .unwrap();
    let got = e.task_get(&json!({ "ref": r#ref })).unwrap();
    assert_eq!(got["recurrence"], "monthly on day 1");

    // Clear it: completing then no longer spawns.
    e.task_modify(&json!({ "ref": r#ref, "set": { "recurrence": null } }))
        .unwrap();
    let got = e.task_get(&json!({ "ref": r#ref })).unwrap();
    assert!(got["recurrence"].is_null());

    // An invalid rule is rejected.
    let bad = e.task_modify(&json!({ "ref": r#ref, "set": { "recurrence": "every blue moon" } }));
    assert_eq!(bad.unwrap_err().code, ErrorCode::BadRequest);
}

#[test]
fn spawn_is_transactional_failed_completion_leaves_no_trace() {
    let e = engine();
    let a = e
        .task_add(&json!({ "title": "corruptible", "due": plus_hours(48) }))
        .unwrap();
    let sid = a["short_id"].as_i64().unwrap();

    // Corrupt the stored rule directly so spawn_next's parse fails mid-transaction.
    e.conn()
        .execute(
            &format!("UPDATE tasks SET recurrence='not a rule' WHERE short_id={sid}"),
            [],
        )
        .unwrap();

    let events_before = count(&e.event_list(&json!({ "limit": 10000 })).unwrap());

    // Completion must fail (bad rule) and roll the whole transaction back.
    let res = e.task_done(&json!({ "ref": a["short_id"].clone() }));
    assert!(res.is_err(), "completion with an unparseable rule errors");

    // No done: task is still pending. No spawn: still one task. No new event.
    let got = e
        .task_get(&json!({ "ref": a["short_id"].clone() }))
        .unwrap();
    assert_eq!(got["status"], "pending", "completion rolled back");
    assert_eq!(task_count(&e), 1, "no spawn created");
    let events_after = count(&e.event_list(&json!({ "limit": 10000 })).unwrap());
    assert_eq!(events_before, events_after, "no event written on rollback");
}

/// Clearing a recurrence is the sanctioned "stop it repeating" path (D2), and it
/// must stop the task from spawning a successor on completion.
#[test]
fn clearing_recurrence_stops_the_task_repeating() {
    let e = engine();
    let added = e
        .task_add(
            &json!({ "title": "Water plants", "recurrence": "every 3 days", "due": plus_hours(1) }),
        )
        .unwrap();
    let r = added["short_id"].clone();
    assert_eq!(
        e.task_get(&json!({ "ref": r })).unwrap()["recurrence"],
        "every 3 days"
    );

    e.task_modify(&json!({ "ref": r, "set": { "recurrence": null } }))
        .unwrap();
    assert_eq!(
        e.task_get(&json!({ "ref": r })).unwrap()["recurrence"],
        json!(null)
    );

    // Completing it now spawns nothing.
    let before = count(&e.task_list(&json!({ "filter": "" })).unwrap());
    e.task_done(&json!({ "ref": r })).unwrap();
    let after = count(&e.task_list(&json!({ "filter": "" })).unwrap());
    assert_eq!(
        after, before,
        "a cleared recurrence must not spawn a successor"
    );
}
