//! Tracked time: where it is read, and how a stop and an adjustment name it.

use crate::common::engine;
use serde_json::{json, Value};
use tasqx_core::ErrorCode;

// ---- E2: tracked time has a read surface ------------------------------------

/// `tracked_seconds` drove `report.summary`'s `tracked_total` and nothing else.
/// Every read surface a person actually uses — `task.get`, `task.list`, and the
/// `show` detail rendered from them — omitted it, so the one question a timer
/// exists to answer ("how long have I spent on this?") could only be answered
/// by grouping the task into a report of its own.
///
/// `tracked` is the STORED total and excludes any interval still running, which
/// is why `active_since` ships with it: the two together are the whole truth and
/// the running part stays derivable. Folding the open interval into `tracked`
/// here would make `show` disagree with `report` about the same task, trading a
/// missing number for two numbers that contradict each other.
#[test]
fn tracked_time_and_active_since_reach_the_read_surfaces() {
    let e = engine();
    let a = e.task_add(&json!({ "title": "timed" })).unwrap();
    let r = json!({ "ref": a["short_id"].clone() });

    // Nothing tracked yet: the field is present and zero, not absent. An absent
    // key would make "never started" indistinguishable from "this build has no
    // such field" for a machine reader.
    let got = e.task_get(&r).unwrap();
    assert_eq!(
        got["tracked"], "PT0S",
        "task.get must publish tracked from the start"
    );
    assert_eq!(
        got["active_since"],
        Value::Null,
        "an idle task has no open interval"
    );

    // While running: the stored total is still zero, and `active_since` is what
    // says the clock is moving.
    e.task_start(&r).unwrap();
    let running = e.task_get(&r).unwrap();
    assert!(
        running["active_since"].as_str().is_some(),
        "an active task must expose when its interval opened: {running}"
    );

    // Stopping closes the interval into the stored total.
    e.task_stop(&r).unwrap();
    let stopped = e.task_get(&r).unwrap();
    assert_eq!(
        stopped["active_since"],
        Value::Null,
        "stop must clear the open interval"
    );
    let tracked = stopped["tracked"]
        .as_str()
        .expect("tracked must be an ISO duration string");
    assert!(
        tracked.starts_with("PT"),
        "tracked must be ISO-8601 like `estimate`: {tracked}"
    );

    // The same fields must be projectable from task.list, which is the surface a
    // script reads. `fields` returns only what it can find, so a missing key is
    // a silent empty object rather than an error - hence an explicit check.
    let listed = e
        .task_list(&json!({ "fields": ["short_id", "tracked", "active_since"] }))
        .unwrap();
    let t0 = &listed["tasks"][0];
    assert_eq!(
        t0["tracked"], stopped["tracked"],
        "task.list must agree with task.get on tracked"
    );
    assert!(
        t0.get("active_since").is_some(),
        "task.list must be able to project active_since"
    );
}

/// #185: `task.stop`'s own JSON result called the interval it had just closed
/// `tracked` — the same key `task.get` uses for the task's cumulative total.
/// A caller on a task that already carried tracked time got a `tracked` value
/// from `task.stop` that disagreed with the `tracked` a following `task.get`
/// reported for the very same task, both under the identical field name.
///
/// Seeded through `store_import` (as above) rather than a real sleep, so the
/// interval and the pre-existing total are large and distinguishable instead
/// of both being 0s.
#[test]
fn task_stop_names_the_interval_separately_from_the_cumulative_tracked_total() {
    let e = engine();
    e.store_import(&json!({ "tasks": [{
        "id": "019f0000-0000-7000-8000-0000000000a2",
        "short_id": 1,
        "title": "already tracked",
        "status": "active",
        "tracked_seconds": 3600,
        "active_since": "2020-01-01T00:00:00Z",
    }]}))
    .unwrap();

    let stopped = e.task_stop(&json!({ "ref": 1 })).unwrap();
    let after = e.task_get(&json!({ "ref": 1 })).unwrap();

    let total = after["tracked"]
        .as_str()
        .expect("task.get must carry a tracked total");
    assert_eq!(
        stopped["tracked"], total,
        "task.stop's own `tracked` must be the cumulative total task.get reports for the same \
         task, not the interval this stop just closed: {stopped}"
    );

    let interval = stopped["interval"]
        .as_str()
        .expect("task.stop must separately name the interval it closed");
    assert_ne!(
        interval, total,
        "on a task that already carried an hour, the interval this stop closed must not equal \
         the cumulative total: {stopped}"
    );
}

/// #1124: a duration inside an error is spelled the way a person says it
/// (`10m 29s`), not as the stored ISO text (`PT10M29S`).
#[test]
fn an_adjust_refusal_spells_the_banked_time_for_a_person() {
    let e = engine();
    e.project_create(&json!({ "name": "work.x" })).unwrap();
    let sid = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();
    e.task_adjust_tracked(&json!({ "ref": sid, "delta": "10m29s", "reason": "seed" }))
        .unwrap();
    let err = e
        .task_adjust_tracked(&json!({ "ref": sid, "delta": "-1h", "reason": "too much" }))
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::BadRequest);
    assert!(err.message.contains("10m 29s"), "{}", err.message);
    assert!(!err.message.contains("PT10M29S"), "{}", err.message);
}
