//! `task.list` orders its candidates without reading them whole (D272).
//!
//! The lean scan reads the columns the filter, the claim rule and urgency need,
//! keeps a sort key per matching row, and reads only the returned rows whole.
//! It answers the sort keys in `LEAN_SORT_KEYS`; any other key takes the full
//! read. No row here carries an estimate, so appending `estimate` to a sort
//! changes no order but forces the full read: the two answers must be the same
//! bytes.

mod common;

use common::{add_with, call, engine, ok, pin_clock};
use serde_json::{json, Value};
use tasqx_core::Engine;

/// The instant every test in this binary runs at (`TASQX_NOW`).
const PINNED_NOW: &str = "2026-12-19T12:00:00Z";

fn sql(e: &Engine, statement: &str) {
    e.conn().execute_batch(statement).expect(statement);
}

/// A store with every status shape `task.list` classifies, at a size where
/// the window is a small part of the matches, and with ties on urgency so the
/// `short_id` tiebreak decides places.
fn fixture() -> Engine {
    // Both reads of a comparison see one instant, so nothing computed from
    // the clock (an active task's `tracked`, urgency's age term) can differ
    // between them. Every test here starts with this fixture.
    pin_clock(PINNED_NOW);
    let e = engine();
    for name in ["alpha", "beta", "old"] {
        ok(&e, "project.create", json!({ "name": name }));
    }
    let tags = ["api", "infra", "ui", "docs"];
    let priorities = [Value::Null, json!("H"), json!("M"), json!("L")];
    let dues = [
        Value::Null,
        json!("2027-01-10"),
        json!("2026-11-01"),
        json!("2027-06-30"),
    ];
    let projects = [Value::Null, json!("alpha"), json!("beta"), json!("old")];
    let mut refs = Vec::new();
    for i in 0..120usize {
        let mut extra = json!({
            "priority": priorities[i % 4],
            "due": dues[(i / 4) % 4],
            "project": projects[(i / 3) % 4],
            "tags": [tags[i % 4], tags[(i * 3 + 1) % 4]],
        });
        if i % 11 == 5 {
            extra["depends_on"] = json!([refs[i / 2]]);
        }
        if i % 13 == 7 {
            extra["status"] = json!("triage");
        }
        if i % 17 == 3 {
            extra["wait"] = json!("2999-01-01");
            extra["due"] = Value::Null;
        }
        refs.push(add_with(
            &e,
            &format!("task {i} {}", ["fix", "ship", "write"][i % 3]),
            extra,
        ));
    }
    for (n, r) in refs.iter().enumerate().filter(|(n, _)| n % 9 == 2) {
        ok(
            &e,
            "task.claim",
            json!({ "ref": r, "actor": format!("agent-{}", n % 3) }),
        );
    }
    ok(&e, "project.archive", json!({ "name": "old" }));
    sql(
        &e,
        "UPDATE tasks SET status = 'done', completed = '2026-11-01T10:00:00Z' WHERE short_id % 5 = 0;
         UPDATE tasks SET status = 'cancelled', completed = '2026-11-02T10:00:00Z' \
           WHERE short_id % 23 = 4;
         UPDATE tasks SET status = 'active' WHERE short_id % 19 = 6;
         UPDATE tasks SET status = 'backlog', wait = '2000-01-01T00:00:00Z' \
           WHERE short_id % 29 = 8;
         UPDATE tasks SET wait = '2999-01-01T00:00:00Z' WHERE short_id % 31 = 9;
         UPDATE tasks SET status = 'Weird' WHERE short_id = 33;
         UPDATE tasks SET claimed_by = 'agent-9', claim_expires = '2000-01-01T00:00:00Z' \
           WHERE short_id % 8 = 1;",
    );
    let estimated: i64 = e
        .conn()
        .query_row(
            "SELECT count(*) FROM tasks WHERE estimate IS NOT NULL",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(estimated, 0, "appending `estimate` must change no order");
    // No open clock: an `active_since` makes `tracked` move with the wall
    // clock, and two reads a second apart would differ on that alone.
    e
}

const FILTERS: &[&str] = &[
    "",
    "@working",
    "@blocked",
    "@claimed",
    "@stalled",
    "status:pending",
    "status:backlog",
    "status:done",
    "status:any",
    "+api",
    "-ui",
    "project:alpha",
    "project:old",
    "@working project:old",
    "priority:H",
    "due.before:2027-02-01",
    "completed.after:2026-10-01",
    "title:ship",
    "@working or status:done",
    "(@working or status:triage) and +infra",
    "@claimed or priority:L",
];

const SORTS: &[&[&str]] = &[
    &[],
    &["-urgency"],
    &["urgency"],
    &["short_id"],
    &["-short_id"],
    &["priority"],
    &["-priority", "due"],
    &["due"],
    &["-due", "-urgency"],
];

fn listed(e: &Engine, params: &Value) -> String {
    let out = call(e, "task.list", params.clone())
        .unwrap_or_else(|err| panic!("task.list {params}: {err:?}"));
    serde_json::to_string(&out).unwrap()
}

#[test]
fn the_lean_scan_answers_byte_for_byte_what_the_full_read_answers() {
    let e = fixture();
    let windows = [
        json!({}),
        json!({ "limit": 1 }),
        json!({ "limit": 7, "offset": 5 }),
        json!({ "limit": 0 }),
        json!({ "limit": 3, "offset": 500 }),
        json!({ "limit": 4, "actor": "agent-1" }),
        json!({ "fields": ["short_id", "tags", "blocked", "claimed_by", "urgency"] }),
    ];
    for filter in FILTERS {
        for sort in SORTS {
            for window in &windows {
                let mut lean = window.clone();
                lean["filter"] = json!(filter);
                if !sort.is_empty() {
                    lean["sort"] = json!(sort);
                }
                let mut full = lean.clone();
                let mut keys: Vec<&str> = if sort.is_empty() {
                    vec!["-urgency"]
                } else {
                    sort.to_vec()
                };
                keys.push("estimate");
                full["sort"] = json!(keys);
                assert_eq!(
                    listed(&e, &lean),
                    listed(&e, &full),
                    "filter {filter:?}, sort {sort:?}, {window}"
                );
            }
        }
    }
}

#[test]
fn next_is_answered_by_the_lean_scan() {
    let e = fixture();
    for actor in ["user", "agent-0", "agent-2"] {
        let got = ok(&e, "task.next", json!({ "actor": actor }));
        let full: Value = serde_json::from_str(&listed(
            &e,
            &json!({
                "filter": "@working", "sort": ["-urgency", "estimate"], "limit": 1, "actor": actor,
            }),
        ))
        .unwrap();
        assert_eq!(got["task"], full["tasks"][0], "as {actor}");
        assert_eq!(got["total"], full["total"], "as {actor}");
    }
}

/// The lean scan never maps a row it does not return: with a column it does
/// not scan made unreadable on every row but the one `next` returns, `next`
/// still answers, while the full read of the same list fails on those rows.
#[test]
fn only_the_returned_rows_are_read_whole() {
    let e = fixture();
    let top = ok(&e, "task.next", json!({}))["task"]["short_id"]
        .as_i64()
        .expect("a next task");
    sql(
        &e,
        &format!("UPDATE tasks SET modified = X'00' WHERE short_id != {top}"),
    );
    let got = call(&e, "task.next", json!({})).expect("next reads only its row whole");
    assert_eq!(got["task"]["short_id"], json!(top));
    let full = call(
        &e,
        "task.list",
        json!({ "filter": "@working", "sort": ["-urgency", "estimate"], "limit": 1 }),
    );
    assert!(
        full.is_err(),
        "the full read maps every candidate: {full:?}"
    );
}
