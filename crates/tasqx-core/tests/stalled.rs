//! D359: an active task nobody made progress on is pointed out, never touched.
//!
//! Every test sets the clock itself through `TASQX_NOW`. The variable belongs to
//! the process, so a test holds [`Clock`] for as long as it runs.

mod common;

use std::sync::{Mutex, MutexGuard, PoisonError};

use common::{add, add_with, count, engine, mcp_call, ok, text_of};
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
fn next_names_three_at_most_and_puts_another_holders_tasks_last() {
    let clock = Clock::at(MONDAY);
    let e = engine();
    let held = add(&e, "held by another");
    start_claimed(&e, held, "agent-b");
    let mut own = Vec::new();
    for (n, title) in ["first", "second", "third"].into_iter().enumerate() {
        clock.set(&format!("2026-10-05T1{n}:00:00Z"));
        own.push(add(&e, title));
        start(&e, own[n]);
    }

    clock.set("2026-10-06T08:00:00Z");
    renew(&e, held, "agent-b");
    clock.set("2026-10-06T13:00:00Z");
    let stalled = next(&e, json!({}))["stalled"].clone();
    assert_eq!(stalled["total"], 4);
    let named: Vec<&Value> = stalled["tasks"].as_array().unwrap().iter().collect();
    assert_eq!(named.len(), 3);
    assert_eq!(
        *named[0],
        json!({ "short_id": own[0], "title": "first",
                "stalled_since": "2026-10-05T10:00:00Z", "claimed_by": null })
    );
    assert_eq!(named[2]["short_id"], own[2]);

    let scoped = next(&e, json!({ "filter": "title:held" }))["stalled"].clone();
    assert_eq!(scoped["total"], 1);
    assert_eq!(scoped["tasks"][0]["claimed_by"], "agent-b");
    let own = next(&e, json!({ "filter": "title:held", "actor": "agent-b" }));
    assert_eq!(own["stalled"]["tasks"][0]["claimed_by"], Value::Null);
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
fn the_tool_answer_names_the_task_and_the_calls_that_settle_it() {
    let clock = Clock::at(MONDAY);
    let e = engine();
    let id = add(&e, "quiet");
    start(&e, id);
    let server = McpServer::new(&e, Scope::Write);
    let before = text_of(&mcp_call(&server, 1, "tasqx_next", json!({})));
    assert!(!before.contains("No progress"), "{before}");

    clock.set(THURSDAY);
    let text = text_of(&mcp_call(&server, 2, "tasqx_next", json!({})));
    let line = text
        .lines()
        .find(|l| l.starts_with("No progress"))
        .unwrap_or_else(|| panic!("no line about it: {text}"));
    for word in [
        &format!("#{id} quiet (3 days)"),
        "tasqx_complete_task",
        "tasqx_work",
        "tasqx_annotate_task",
    ] {
        assert!(line.contains(word), "{word}: {line}");
    }
}

#[test]
fn the_tool_answer_says_who_holds_a_task_and_asks_nothing_of_the_reader() {
    let clock = Clock::at(MONDAY);
    let e = engine();
    let id = add(&e, "theirs");
    start_claimed(&e, id, "agent-b");
    clock.set("2026-10-06T08:00:00Z");
    renew(&e, id, "agent-b");
    clock.set("2026-10-06T13:00:00Z");
    let server = McpServer::new(&e, Scope::Write);
    let text = text_of(&mcp_call(&server, 1, "tasqx_next", json!({})));
    assert!(text.contains("claimed by agent-b"), "{text}");
    assert!(!text.contains("tasqx_complete_task"), "{text}");
}

#[test]
fn the_tool_answer_counts_what_it_does_not_name() {
    let clock = Clock::at(MONDAY);
    let e = engine();
    for n in 0..5 {
        start(&e, add_with(&e, &format!("task {n}"), json!({})));
    }
    clock.set(THURSDAY);
    let server = McpServer::new(&e, Scope::Write);
    let text = text_of(&mcp_call(&server, 1, "tasqx_next", json!({})));
    assert!(text.contains("and 2 more"), "{text}");
    assert!(text.contains("@stalled"), "{text}");
}
