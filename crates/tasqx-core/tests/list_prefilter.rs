//! `task.list` reads only the rows its filter can return (#13, D268).
//!
//! The filter still runs in Rust (DESIGN §12-D8); what moved is a status
//! pre-filter on the SQL read, taken from the parsed tree. These pin both
//! halves: a closed row is never read when the filter can only match open
//! statuses, and every answer is the one the unfiltered read gave.

mod common;

use common::{add_with, call, engine, ok, pin_clock};
use serde_json::{json, Value};
use tasqx_core::Engine;

/// A title and a tag no fixture row carries. `(F) or (status:any and
/// SENTINEL)` matches exactly the rows `F` matches, while its `status:any`
/// makes every status reachable and its tag makes the tags part of the filter:
/// nothing is left unread, so it is the old read.
const SENTINEL: &str = "\"zz-no-row-has-this-title\" +zz-no-row-has-this-tag";

/// The instant every test in this binary runs at (`TASQX_NOW`).
const PINNED_NOW: &str = "2026-12-19T12:00:00Z";

fn sql(e: &Engine, statement: &str) {
    e.conn().execute_batch(statement).expect(statement);
}

/// One row per status shape the pre-filter has to classify: every stored
/// status, both directions of the clock edge between `backlog` and `pending`
/// (D29), an unreadable stored status, blocked and unblocked dependents on
/// both sides of the open/closed line, live claims, and an archived project.
fn fixture() -> Engine {
    // Both reads of a comparison see one instant, so nothing computed from
    // the clock (an active task's `tracked`, urgency's age term) can differ
    // between them. Every test here starts with this fixture.
    pin_clock(PINNED_NOW);
    let e = engine();
    for name in ["alpha", "beta", "old"] {
        ok(&e, "project.create", json!({ "name": name }));
    }
    let blocker = add_with(
        &e,
        "pending plain",
        json!({
            "project": "alpha",
            "tags": ["zeta", "api", "mid"],
            "priority": "H",
            "due": "2027-01-10",
        }),
    );
    let done = add_with(
        &e,
        "done one",
        json!({ "project": "alpha", "tags": ["api"], "priority": "H", "due": "2026-10-01" }),
    );
    add_with(
        &e,
        "pending blocked",
        json!({ "project": "beta", "tags": ["infra"], "depends_on": [blocker] }),
    );
    add_with(
        &e,
        "pending after a done blocker",
        json!({ "priority": "M", "depends_on": [done] }),
    );
    let active = add_with(&e, "active one", json!({ "priority": "L", "tags": ["ui"] }));
    add_with(&e, "backlog held", json!({ "wait": "2999-01-01" }));
    let cancelled = add_with(
        &e,
        "cancelled one",
        json!({ "project": "beta", "tags": ["infra"] }),
    );
    add_with(&e, "triage proposal", json!({ "status": "triage" }));
    add_with(
        &e,
        "triage blocked",
        json!({ "status": "triage", "tags": ["mid", "api"], "depends_on": [blocker] }),
    );
    let released = add_with(
        &e,
        "stored backlog released",
        json!({ "due": "2027-03-01" }),
    );
    let held = add_with(&e, "stored pending held", json!({}));
    let weird = add_with(&e, "unreadable status", json!({ "tags": ["api"] }));
    let theirs = add_with(&e, "claimed by agent-2", json!({ "priority": "H" }));
    let mine = add_with(&e, "claimed by agent-1", json!({}));
    let closed_claim = add_with(&e, "cancelled but claimed", json!({}));
    add_with(&e, "in the archived project", json!({ "project": "old" }));
    let done_dependent = add_with(
        &e,
        "done dependent",
        json!({ "tags": ["api"], "depends_on": [blocker] }),
    );
    let active_blocked = add_with(&e, "active blocked", json!({ "depends_on": [blocker] }));

    for (r, actor) in [
        (theirs, "agent-2"),
        (mine, "agent-1"),
        (closed_claim, "agent-3"),
        (active, "agent-4"),
        (held, "agent-5"),
    ] {
        ok(&e, "task.claim", json!({ "ref": r, "actor": actor }));
    }
    ok(&e, "project.archive", json!({ "name": "old" }));

    sql(
        &e,
        &format!(
            "UPDATE tasks SET status = 'done', completed = '2026-11-01T10:00:00Z' \
               WHERE short_id IN ({done}, {done_dependent});
             UPDATE tasks SET status = 'cancelled', completed = '2026-11-02T10:00:00Z' \
               WHERE short_id IN ({cancelled}, {closed_claim});
             UPDATE tasks SET status = 'active', active_since = '2026-12-01T09:00:00Z' \
               WHERE short_id IN ({active}, {active_blocked});
             UPDATE tasks SET status = 'backlog', wait = '2000-01-01T00:00:00Z' \
               WHERE short_id = {released};
             UPDATE tasks SET wait = '2999-01-01T00:00:00Z' WHERE short_id = {held};
             UPDATE tasks SET status = 'Weird' WHERE short_id = {weird};"
        ),
    );
    e
}

/// The filter grammar, leaf by leaf and in combination, as `task.list` and
/// `task.next` compose it.
const FILTERS: &[&str] = &[
    "",
    "@working",
    "@blocked",
    "@claimed",
    "@stalled",
    "status:triage",
    "status:backlog",
    "status:pending",
    "status:active",
    "status:done",
    "status:cancelled",
    "status:any",
    "status:all",
    "+api",
    "-api",
    "project:alpha",
    "proj:beta",
    "project:old",
    "priority:H",
    "priority:low",
    "due.before:2027-02-01",
    "due.after:2026-01-01",
    "completed.after:2026-10-01",
    "completed.before:2026-12-01",
    "title:one",
    "plain",
    "\"done one\"",
    "@working and +api",
    "@working -infra",
    "@working project:old",
    "@working or +api",
    "@working or status:done",
    "(@working or status:done) and priority:H",
    "status:done or status:pending",
    "status:triage or status:backlog",
    "status:pending or @claimed",
    "@blocked or status:cancelled",
    "@claimed and @working",
    "@stalled or status:done",
    "@stalled and +api",
    "@claimed or completed.after:2026-10-01",
    "status:pending status:done",
    "status:pending and (status:any or +api)",
    "@working and (project:alpha or project:beta)",
];

/// `task.list`'s answer with `params`, serialized: byte equality is the claim.
fn listed(e: &Engine, params: &Value) -> String {
    let out = call(e, "task.list", params.clone())
        .unwrap_or_else(|err| panic!("task.list {params}: {err:?}"));
    serde_json::to_string(&out).unwrap()
}

/// `params` with its filter widened so no status can be pre-filtered away.
fn unfiltered_read(params: &Value) -> Value {
    let mut wide = params.clone();
    let f = params["filter"].as_str().unwrap_or_default();
    wide["filter"] = if f.is_empty() {
        json!(format!("status:any or ({SENTINEL})"))
    } else {
        json!(format!("({f}) or (status:any and {SENTINEL})"))
    };
    wide
}

#[test]
fn every_filter_answers_byte_for_byte_what_the_unfiltered_read_answers() {
    let e = fixture();
    let shapes = [
        json!({}),
        json!({ "sort": ["short_id"] }),
        json!({ "sort": ["due", "-priority"], "limit": 3, "offset": 1 }),
        json!({ "fields": ["short_id", "status", "blocked", "depends_on", "claimed_by"] }),
        json!({ "actor": "agent-1" }),
        json!({ "limit": 1, "actor": "agent-2" }),
    ];
    let mut checked = 0;
    for filter in FILTERS {
        for shape in &shapes {
            let mut params = shape.clone();
            params["filter"] = json!(filter);
            let narrow = listed(&e, &params);
            let wide = listed(&e, &unfiltered_read(&params));
            assert_eq!(narrow, wide, "filter {filter:?} with {shape}");
            checked += 1;
        }
    }
    assert_eq!(checked, FILTERS.len() * shapes.len());
}

#[test]
fn next_answers_what_the_unfiltered_read_answers() {
    let e = fixture();
    for (filter, actor) in [
        ("", "agent-1"),
        ("", "agent-2"),
        ("+api", "user"),
        ("project:old", "user"),
    ] {
        let got = ok(&e, "task.next", json!({ "filter": filter, "actor": actor }));
        let working = if filter.is_empty() {
            "@working".to_string()
        } else {
            format!("@working and (({filter}))")
        };
        let params = json!({ "filter": working, "sort": ["-urgency"], "limit": 1, "actor": actor });
        let wide: Value = serde_json::from_str(&listed(&e, &unfiltered_read(&params))).unwrap();
        let first = wide["tasks"].get(0).cloned().unwrap_or(Value::Null);
        assert_eq!(got["task"], first, "{filter:?} as {actor}");
        assert_eq!(got["total"], wide["total"], "{filter:?} as {actor}");
    }
}

/// The pre-filter is real: with every closed row made unreadable, a list that
/// can only return open rows still answers, and one that can return closed
/// rows still reads them (and fails, which proves the rows are unreadable).
#[test]
fn a_list_of_open_statuses_never_reads_a_closed_row() {
    let e = fixture();
    sql(
        &e,
        "UPDATE tasks SET created = X'00' WHERE status IN ('done', 'cancelled')",
    );
    for filter in [
        "@working",
        "status:pending",
        "status:pending or status:backlog",
        "@blocked",
        "@claimed",
        "@working or status:triage",
        "+api status:active",
    ] {
        let out = call(&e, "task.list", json!({ "filter": filter }));
        assert!(out.is_ok(), "{filter:?} read a closed row: {out:?}");
    }
    let next = call(&e, "task.next", json!({}));
    assert!(next.is_ok(), "next read a closed row: {next:?}");
    for filter in ["", "status:done", "status:any", "@working or +api", "-ui"] {
        let out = call(&e, "task.list", json!({ "filter": filter }));
        assert!(out.is_err(), "{filter:?} must still read the closed rows");
    }
}

/// The other side of the same line: a filter that can only return closed rows
/// never reads an open one.
#[test]
fn a_list_of_closed_statuses_never_reads_an_open_row() {
    let e = fixture();
    sql(
        &e,
        // `Weird` is left readable: an unreadable stored status is read as
        // `pending` (storage/task_row.rs), so no status set may leave it out.
        "UPDATE tasks SET created = X'00' WHERE status NOT IN ('done', 'cancelled', 'Weird')",
    );
    for filter in [
        "status:done",
        "status:cancelled",
        "status:done or status:cancelled",
    ] {
        let out = call(&e, "task.list", json!({ "filter": filter }));
        assert!(out.is_ok(), "{filter:?} read an open row: {out:?}");
    }
    assert!(call(&e, "task.list", json!({ "filter": "status:any" })).is_err());
}
