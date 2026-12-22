//! D359: an active task nobody made progress on is pointed out, never touched.
//!
//! Every test sets the clock itself through `TASQX_NOW`. The variable belongs to
//! the process, so a test holds [`Clock`] for as long as it runs.

mod common;

#[path = "stalled/reminder.rs"]
mod reminder;

use std::sync::{Mutex, MutexGuard, PoisonError};

use common::{add, add_with, call, count, engine, mcp_call, ok, text_of};
use jiff::SignedDuration;
use serde_json::{json, Value};
use tasqx_core::{Engine, McpServer, Scope};

/// The clock of this binary, one test at a time.
struct Clock(#[allow(dead_code)] MutexGuard<'static, ()>);

impl Clock {
    fn at(when: &str) -> Clock {
        static ONE: Mutex<()> = Mutex::new(());
        let clock = Clock(ONE.lock().unwrap_or_else(PoisonError::into_inner));
        clock.set(when);
        clock
    }

    fn set(&self, when: &str) {
        std::env::set_var("TASQX_NOW", when);
    }
}

const MONDAY: &str = "2026-10-05T09:00:00Z";
const TUESDAY_LATER: &str = "2026-10-06T09:00:01Z";
const THURSDAY: &str = "2026-10-08T09:00:00Z";

fn start(e: &Engine, id: i64) {
    ok(e, "task.start", json!({ "ref": id, "keep": true }));
}

/// Start `id` under a claim, which a lease keeps for at most a day.
fn start_claimed(e: &Engine, id: i64, actor: &str) {
    let claim = json!({ "ref": id, "actor": actor, "claim": true, "lease": "24h" });
    ok(e, "task.start", claim);
}

/// Start `id` as `actor` with no claim.
fn start_as(e: &Engine, id: i64, actor: &str) {
    ok(
        e,
        "task.start",
        json!({ "ref": id, "actor": actor, "keep": true }),
    );
}

/// An event on task `short_id` with exactly this `ts`, as an import keeps it.
fn event_at(e: &Engine, short_id: i64, op: &str, ts: &str) {
    let sql = "INSERT INTO events (id, entity, entity_id, op, payload, ts, actor) \
               SELECT hex(randomblob(16)), 'task', id, ?2, '{}', ?3, 'user' \
               FROM tasks WHERE short_id = ?1";
    let one = e.conn().execute(sql, (short_id, op, ts)).unwrap();
    assert_eq!(one, 1);
}

/// Prolong a claim, which is all an idle holder does.
fn renew(e: &Engine, id: i64, actor: &str) {
    ok(
        e,
        "task.claim",
        json!({ "ref": id, "actor": actor, "lease": "24h" }),
    );
}

fn list(e: &Engine, filter: &str) -> Vec<Value> {
    ok(e, "task.list", json!({ "filter": filter }))["tasks"]
        .as_array()
        .cloned()
        .expect("task.list answers tasks")
}

fn ids(e: &Engine, filter: &str) -> Vec<i64> {
    list(e, filter)
        .iter()
        .filter_map(|t| t["short_id"].as_i64())
        .collect()
}

fn next(e: &Engine, params: Value) -> Value {
    ok(e, "task.next", params)
}

fn hours(n: i64) -> SignedDuration {
    SignedDuration::from_hours(n)
}

#[test]
fn an_active_task_is_stalled_once_its_log_is_silent_for_longer_than_a_day() {
    let clock = Clock::at(MONDAY);
    let e = engine();
    let id = add(&e, "quiet work");
    start(&e, id);

    clock.set("2026-10-06T09:00:00Z");
    assert!(ids(&e, "@stalled").is_empty(), "exactly 24 h is not longer");

    clock.set(TUESDAY_LATER);
    assert_eq!(ids(&e, "@stalled"), [id]);
    assert_eq!(list(&e, "")[0]["stalled_since"], MONDAY);
}

#[test]
fn only_an_active_task_stalls() {
    let clock = Clock::at(MONDAY);
    let e = engine();
    let stopped = add(&e, "stopped");
    add(&e, "never started");
    start(&e, stopped);
    ok(&e, "task.stop", json!({ "ref": stopped }));

    clock.set(THURSDAY);
    assert!(ids(&e, "@stalled").is_empty());
    assert!(list(&e, "")
        .iter()
        .all(|t| t.get("stalled_since").is_none()));
}

#[test]
fn a_note_a_check_and_an_edit_are_progress() {
    type Step = fn(&Engine, i64);
    let steps: [(&str, Step); 4] = [
        ("note", |e, id| {
            ok(
                e,
                "annotation.add",
                json!({ "ref": id, "body": "half done" }),
            );
        }),
        ("check", |e, id| {
            ok(e, "check.add", json!({ "ref": id, "body": "tests pass" }));
        }),
        ("edit", |e, id| {
            ok(
                e,
                "task.modify",
                json!({ "ref": id, "set": { "priority": "H" } }),
            );
        }),
        ("tag", |e, id| {
            ok(e, "tag.add", json!({ "ref": id, "tags": ["api"] }));
        }),
    ];
    let clock = Clock::at(MONDAY);
    for (what, step) in steps {
        clock.set(MONDAY);
        let e = engine();
        let id = add(&e, "work");
        start(&e, id);
        clock.set("2026-10-07T12:00:00Z");
        step(&e, id);
        clock.set(THURSDAY);
        assert!(ids(&e, "@stalled").is_empty(), "a {what} is progress");
    }
}

#[test]
fn a_renewed_claim_and_a_token_measurement_are_not_progress() {
    let clock = Clock::at(MONDAY);
    let e = engine();
    let id = add(&e, "held but idle");
    start_claimed(&e, id, "agent-a");

    clock.set("2026-10-06T08:00:00Z");
    renew(&e, id, "agent-a");
    let spent = json!({ "ref": id, "tool": "goose", "source": "otel", "confidence": "high" });
    ok(&e, "token.add", spent);
    assert_eq!(
        count(&e, "SELECT COUNT(*) FROM events WHERE op = 'renew'"),
        1
    );

    clock.set(THURSDAY);
    assert_eq!(list(&e, "@stalled")[0]["stalled_since"], MONDAY);
}

#[test]
fn a_running_task_with_no_history_counts_from_its_start() {
    let clock = Clock::at(MONDAY);
    let e = engine();
    let id = add(&e, "came from another machine");
    start(&e, id);
    e.conn().execute("DELETE FROM events", []).unwrap();

    clock.set("2026-10-05T10:00:00Z");
    assert!(ids(&e, "@stalled").is_empty());
    clock.set(THURSDAY);
    assert_eq!(list(&e, "@stalled")[0]["stalled_since"], MONDAY);
}

/// An event written by another tool can carry an id that says nothing about its
/// time, and an older event with such an id is not the last one.
#[test]
fn an_imported_event_with_an_id_out_of_order_does_not_hide_a_newer_note() {
    let clock = Clock::at(MONDAY);
    let e = engine();
    let id = add(&e, "imported, then worked on");
    let old = "UPDATE events SET id = 'f47ac10b-58cc-4372-a567-0e02b2c3d479' WHERE op = 'add'";
    e.conn().execute_batch(old).unwrap();
    start(&e, id);
    clock.set(THURSDAY);
    assert_eq!(ids(&e, "@stalled"), [id]);
    ok(
        &e,
        "annotation.add",
        json!({ "ref": id, "body": "still on it" }),
    );
    assert!(ids(&e, "@stalled").is_empty());
}

#[test]
fn the_setting_moves_the_bound_and_turns_it_off() {
    let clock = Clock::at(MONDAY);
    let e = engine().with_stalled_after(|| Some(SignedDuration::from_hours(1)));
    let id = add(&e, "work");
    start(&e, id);
    clock.set("2026-10-05T11:00:00Z");
    assert_eq!(ids(&e, "@stalled"), [id]);

    let e = e.with_stalled_after(|| None);
    clock.set(THURSDAY);
    assert!(ids(&e, "@stalled").is_empty());
    assert!(next(&e, json!({})).get("stalled").is_none());
    assert_eq!(tasqx_core::engine::task::DEFAULT_STALLED_AFTER, hours(24));
}

#[test]
fn both_reads_of_a_list_and_the_reports_agree_on_the_word() {
    let clock = Clock::at(MONDAY);
    let e = engine();
    let (quiet, busy) = (add(&e, "quiet"), add(&e, "busy"));
    start(&e, quiet);
    start(&e, busy);
    clock.set(THURSDAY);
    ok(
        &e,
        "annotation.add",
        json!({ "ref": busy, "body": "on it" }),
    );

    assert_eq!(ids(&e, "@stalled"), [quiet]);
    assert_eq!(ids(&e, "@stalled or title:busy").len(), 2);
    let full = json!({ "filter": "@stalled", "fields": ["short_id", "depends_on"] });
    let full = ok(&e, "task.list", full);
    assert_eq!(
        full["tasks"],
        json!([{ "short_id": quiet, "depends_on": [] }])
    );
    let report = ok(&e, "report.summary", json!({ "filter": "@stalled" }));
    assert_eq!(report["groups"][0]["count"], 1);
    let export = ok(&e, "store.export", json!({ "filter": "@stalled" }));
    assert_eq!(export["tasks"].as_array().map(Vec::len), Some(1));
}

#[test]
fn a_projected_row_carries_the_key_only_when_it_is_named() {
    let clock = Clock::at(MONDAY);
    let e = engine();
    let id = add(&e, "quiet");
    start(&e, id);
    clock.set(THURSDAY);
    let row = |fields: Value| ok(&e, "task.list", json!({ "fields": fields }))["tasks"][0].clone();
    assert_eq!(row(json!(["short_id"])), json!({ "short_id": id }));
    let named = row(json!(["short_id", "stalled_since"]));
    assert_eq!(named, json!({ "short_id": id, "stalled_since": MONDAY }));
}

#[test]
fn reading_never_changes_the_task_or_its_time() {
    let clock = Clock::at(MONDAY);
    let e = engine();
    let id = add(&e, "quiet");
    start(&e, id);
    clock.set(THURSDAY);
    let events = count(&e, "SELECT COUNT(*) FROM events");
    let before = ok(&e, "task.get", json!({ "ref": id }));
    next(&e, json!({ "resume": true }));
    list(&e, "@stalled");
    assert_eq!(ok(&e, "task.get", json!({ "ref": id })), before);
    assert_eq!(count(&e, "SELECT COUNT(*) FROM events"), events);
}

#[test]
fn the_latest_note_is_the_latest_instant_and_not_the_largest_text() {
    let clock = Clock::at(MONDAY);
    let second = || Some(SignedDuration::from_secs(1));
    let e = engine().with_stalled_after(second);
    let id = add(&e, "twice in a second");
    start(&e, id);
    event_at(&e, id, "annotation.add", "2026-10-05T09:00:05.900Z");
    event_at(&e, id, "annotation.add", "2026-10-05T09:00:05Z");
    clock.set("2026-10-05T09:00:06.500Z");
    assert!(ids(&e, "@stalled").is_empty());

    let e = engine();
    let id = add(&e, "from two time zones");
    start(&e, id);
    event_at(&e, id, "annotation.add", "2026-10-07T13:00:00+14:00");
    event_at(&e, id, "annotation.add", "2026-10-07T12:00:00-10:00");
    clock.set(THURSDAY);
    assert!(ids(&e, "@stalled").is_empty());
    clock.set("2026-10-09T09:00:00Z");
    assert_eq!(list(&e, "")[0]["stalled_since"], "2026-10-07T22:00:00Z");
}

#[test]
fn a_time_nobody_can_read_never_hides_one_that_is_valid() {
    let clock = Clock::at(MONDAY);
    let e = engine();
    let id = add(&e, "damaged history");
    start(&e, id);
    event_at(&e, id, "annotation.add", "2026-10-08T08:00:00Z");
    for damaged in ["corrupt", "9999", "now", "2099-01-01", ""] {
        event_at(&e, id, "annotation.add", damaged);
    }
    clock.set(THURSDAY);
    assert!(ids(&e, "@stalled").is_empty());
}

#[test]
fn git_bookkeeping_is_not_progress_and_the_note_of_a_git_event_is() {
    let clock = Clock::at(MONDAY);
    let e = engine();
    let id = add(&e, "has a branch");
    start(&e, id);
    clock.set(THURSDAY);
    let git = |event: &str| {
        let pr = "https://github.com/o/r/pull/7";
        let p = json!({ "event": event, "branch": "task/x", "task": id, "pr": pr });
        ok(&e, "git.event", p)
    };
    let opened = git("opened");
    assert_eq!(opened["note"], Value::Null);
    assert_eq!(
        count(&e, "SELECT COUNT(*) FROM events WHERE op = 'git.ref'"),
        1
    );
    assert_eq!(ids(&e, "@stalled"), [id]);
    assert_ne!(git("closed")["note"], Value::Null);
    assert!(ids(&e, "@stalled").is_empty());
}

/// Off means the log is not read either, and one call asks the setting once.
#[test]
fn the_setting_is_asked_once_and_off_reads_no_history() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static ASKED: AtomicUsize = AtomicUsize::new(0);
    let clock = Clock::at(MONDAY);
    let e = engine().with_stalled_after(|| {
        ASKED.fetch_add(1, Ordering::SeqCst);
        Some(SignedDuration::from_hours(24))
    });
    start(&e, add(&e, "quiet"));
    clock.set(THURSDAY);
    for call in [json!({}), json!({ "filter": "@stalled", "resume": true })] {
        ASKED.store(0, Ordering::SeqCst);
        assert_eq!(next(&e, call)["stalled"]["total"], 1);
        assert_eq!(ASKED.load(Ordering::SeqCst), 1);
    }

    let e = e.with_stalled_after(|| None);
    e.conn()
        .execute_batch("ALTER TABLE events RENAME TO events_away")
        .unwrap();
    assert_eq!(next(&e, json!({}))["total"], 1);
    assert!(ids(&e, "@stalled").is_empty());
}

#[test]
fn a_list_row_says_who_else_started_the_clock() {
    let clock = Clock::at(MONDAY);
    let e = engine();
    let (named, nameless) = (add(&e, "named"), add(&e, "nameless"));
    start_as(&e, named, "agent-c");
    start(&e, nameless);
    assert!(list(&e, "").iter().all(|t| t.get("started_by").is_none()));
    clock.set(THURSDAY);
    let rows = list(&e, "@stalled");
    let of = |id: i64| rows.iter().find(|t| t["short_id"] == id).unwrap();
    assert_eq!(of(named)["started_by"], "agent-c");
    assert_eq!(of(nameless)["started_by"], "user");
}
