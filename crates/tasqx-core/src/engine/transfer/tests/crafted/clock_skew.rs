//! Both directions agree, also when one clock runs slow.

use super::*;

/// D189's convergence, as a property over crafted history pairs: A
/// absorbing B and B absorbing A leave the same row, every scalar and
/// both tracked columns included.
#[test]
fn store_import_merge_is_symmetric_over_crafted_histories() {
    let active = |since: &str| {
        crafted_row(json!({
            "status": "active", "active_since": at(since), "modified": at(since),
        }))
    };
    let pending = |fields: Value| crafted_row(fields);
    let pairs: Vec<(Machine, Machine)> = vec![
        // Two independent starts.
        (
            (active("09:00"), vec![added(), started(2, "09:00")]),
            (active("09:30"), vec![added(), started(6, "09:30")]),
        ),
        // Running here, completed there without ever seeing the start.
        (
            (active("09:00"), vec![added(), started(2, "09:00")]),
            (
                pending(json!({
                    "status": "done", "completed": at("10:00"), "modified": at("10:00"),
                })),
                vec![
                    added(),
                    logged(5, "done", json!({ "completed": at("10:00") }), "10:00"),
                ],
            ),
        ),
        // One interval stopped on both sides.
        (
            (
                pending(json!({ "tracked_seconds": 7200, "modified": at("11:00") })),
                vec![
                    added(),
                    started(2, "09:00"),
                    logged(3, "stop", json!({ "tracked": "PT2H" }), "11:00"),
                ],
            ),
            (
                pending(json!({ "tracked_seconds": 3600, "modified": at("10:00") })),
                vec![
                    added(),
                    started(2, "09:00"),
                    logged(4, "stop", json!({ "tracked": "PT1H" }), "10:00"),
                ],
            ),
        ),
        // Disjoint field edits, a legacy residual and an adjustment.
        (
            (
                pending(json!({
                    "title": "retitled", "tracked_seconds": 5000, "modified": at("09:00"),
                })),
                vec![
                    added(),
                    logged(7, "modify", json!({ "title": "retitled" }), "09:00"),
                ],
            ),
            (
                pending(json!({
                    "priority": "H", "due": at("12:00"), "tracked_seconds": 1200,
                    "tracked_adjustment_seconds": 1200, "modified": at("09:30"),
                })),
                vec![
                    added(),
                    logged(
                        8,
                        "modify",
                        json!({ "priority": "H", "due": at("12:00") }),
                        "09:15",
                    ),
                    logged(
                        11,
                        "adjust_tracked",
                        json!({ "delta_seconds": 1200 }),
                        "09:30",
                    ),
                ],
            ),
        ),
        // A reset on one side, a stop and a cancel on the other.
        (
            (
                pending(json!({ "tracked_seconds": 600, "modified": at("10:40") })),
                vec![
                    added(),
                    logged(13, "modify", json!({ "tracked": "10m" }), "10:40"),
                ],
            ),
            (
                pending(json!({
                    "status": "cancelled", "tracked_seconds": 3600, "modified": at("11:00"),
                })),
                vec![
                    added(),
                    started(2, "09:00"),
                    logged(3, "stop", json!({ "tracked": "PT1H" }), "10:00"),
                    logged(14, "cancel", json!({ "from": "pending" }), "11:00"),
                ],
            ),
        ),
    ];
    let fields = [
        "title",
        "status",
        "priority",
        "project",
        "due",
        "scheduled",
        "wait",
        "estimate",
        "recurrence",
        "remind",
        "completed",
        "active_since",
        "budget_tokens",
        "delivered_annotation_id",
        "spawned_from",
        "modified",
        "tracked_seconds",
        "tracked_adjustment_seconds",
    ];
    let absorb = |into: &Engine, from: &Engine| {
        let mut doc = from.store_export(&json!({})).expect("export");
        doc["merge"] = json!(true);
        into.store_import(&doc).expect("merge");
    };
    for ((ar, al), (br, bl)) in pairs.iter().chain(&skewed_pairs()) {
        let (a, b) = (machine(ar, al), machine(br, bl));
        let x = merged_with(&a, br, bl);
        let y = merged_with(&b, ar, al);
        for f in fields {
            assert_eq!(x[f], y[f], "{f} diverged: a<-b {x} / b<-a {y}");
        }
        // Both now hold the union: a merge that brings nothing new is a
        // no-op, whichever way it runs.
        let (a0, b0) = (exported_row(&a, TID), exported_row(&b, TID));
        absorb(&a, &b);
        absorb(&b, &a);
        assert_eq!(exported_row(&a, TID), a0, "a changed on a no-op merge");
        assert_eq!(exported_row(&b, TID), b0, "b changed on a no-op merge");
    }
}

/// A starts at 10:00:00. B takes that start in a merge and stops the
/// task with a clock 50s slow, so its `stop` is stamped BEFORE the start
/// it closes. Returns `(a, b)` as `(row, log)` pairs.
fn a_start_and_a_slow_stop() -> (Machine, Machine) {
    let start = logged_s(
        2,
        "start",
        json!({ "interval_started": at_s("10:00:00") }),
        "10:00:00",
    );
    let a = (
        crafted_row(json!({
            "status": "active", "active_since": at_s("10:00:00"),
            "modified": at_s("10:00:00"),
        })),
        vec![added(), start.clone()],
    );
    let slow_stop = logged_s(
        20,
        "stop",
        json!({ "tracked": "PT0S", "interval_started": at_s("10:00:00") }),
        "09:59:10",
    );
    let b = (
        crafted_row(json!({ "modified": at_s("09:59:10") })),
        vec![added(), start, slow_stop],
    );
    (a, b)
}

/// Crafted pairs whose stamps are skewed or equal, which a real clock in
/// a test never produces.
fn skewed_pairs() -> Vec<(Machine, Machine)> {
    let (a, b) = a_start_and_a_slow_stop();
    let (_, mut later) = a_start_and_a_slow_stop();
    later.1.push(logged_s(
        21,
        "start",
        json!({ "interval_started": at_s("10:33:20") }),
        "10:33:20",
    ));
    later.1.push(logged_s(
        22,
        "stop",
        json!({ "tracked": "PT1M40S", "interval_started": at_s("10:33:20") }),
        "10:35:00",
    ));
    later.0 = crafted_row(json!({ "tracked_seconds": 100, "modified": at_s("10:35:00") }));
    // One log, two rows: the same latest event on both sides, but the
    // copies disagree (one took the other's row whole under D185).
    let shared = vec![
        added(),
        logged(7, "modify", json!({ "title": "from x" }), "09:00"),
        logged(8, "modify", json!({ "priority": "H" }), "09:10"),
    ];
    let equal = (
        (
            crafted_row(json!({ "priority": "H", "modified": at("09:10") })),
            shared.clone(),
        ),
        (
            crafted_row(json!({ "title": "from x", "modified": at("09:10") })),
            shared,
        ),
    );
    vec![(a.clone(), b), (a, later), equal]
}

/// D189: every event that closes a running interval names the instant it
/// opened, so a merge can place the close after its start even when the
/// closing machine's clock was slow.
#[test]
fn a_closing_event_names_the_interval_it_closed() {
    let e = Engine::open_in_memory().expect("open");
    type Close = fn(&Engine, &Value) -> Result<Value, ApiError>;
    let closers: [(&str, Close); 3] = [
        ("stop", Engine::task_stop),
        ("done", Engine::task_done),
        ("cancel", Engine::task_cancel),
    ];
    for (op, close) in closers {
        let sid = e.task_add(&json!({ "title": op })).expect("add")["short_id"].clone();
        let started = e.task_start(&json!({ "ref": sid })).expect("start");
        close(&e, &json!({ "ref": sid })).expect("close");
        let events = e.store_export(&json!({})).expect("export")["events"].clone();
        let closing = events
            .as_array()
            .expect("events")
            .iter()
            .rfind(|ev| ev["op"] == json!(op))
            .cloned()
            .unwrap_or_else(|| panic!("a {op} event"));
        assert_eq!(
            closing["payload"]["interval_started"], started["interval_started"],
            "{op}: {closing}"
        );
    }
    // An auto-stop names the interval it closed, too.
    let first = e.task_add(&json!({ "title": "first" })).expect("add")["short_id"].clone();
    let second = e.task_add(&json!({ "title": "second" })).expect("add")["short_id"].clone();
    let started = e.task_start(&json!({ "ref": first })).expect("start");
    e.task_start(&json!({ "ref": second }))
        .expect("start second");
    let events = e.store_export(&json!({})).expect("export")["events"].clone();
    let auto = events
        .as_array()
        .expect("events")
        .iter()
        .rfind(|ev| ev["op"] == json!("stop"))
        .cloned()
        .expect("the auto-stop");
    assert_eq!(auto["payload"]["reason"], json!("auto_stop"), "{auto}");
    assert_eq!(
        auto["payload"]["interval_started"], started["interval_started"],
        "{auto}"
    );
}

/// A's clock runs an hour ahead of B's. A starts the task; B takes it in
/// a plain import, stops it, runs the timer for 2s, and starts it again.
/// Neither machine ever closed more than 2s, and neither direction of the
/// merge may book the hour between A's start and B's own starts.
#[test]
fn store_import_merge_books_no_clock_skew_as_time() {
    for (a_starts, stopped) in [("12:07:00", "PT0S"), ("10:07:00", "PT1H")] {
        let a_start = logged_s(
            2,
            "start",
            json!({ "interval_started": at_s(a_starts) }),
            a_starts,
        );
        let a = (
            crafted_row(json!({
                "status": "active", "active_since": at_s(a_starts),
                "modified": at_s(a_starts),
            })),
            vec![added(), a_start.clone()],
        );
        let b_log = vec![
            added(),
            a_start,
            logged_s(
                30,
                "stop",
                json!({ "tracked": stopped, "interval_started": at_s(a_starts) }),
                "11:07:00",
            ),
            logged_s(
                31,
                "start",
                json!({ "interval_started": at_s("11:07:01") }),
                "11:07:01",
            ),
            logged_s(
                32,
                "stop",
                json!({ "tracked": "PT2S", "interval_started": at_s("11:07:01") }),
                "11:07:03",
            ),
            logged_s(
                33,
                "start",
                json!({ "interval_started": at_s("11:07:03") }),
                "11:07:03",
            ),
        ];
        // B's own total: what its stop of A's interval recorded, plus 2s.
        let b_total = datetime_secs(stopped) + 2;
        let b = (
            crafted_row(json!({
                "status": "active", "active_since": at_s("11:07:03"),
                "tracked_seconds": b_total, "modified": at_s("11:07:03"),
            })),
            b_log,
        );
        let (x, y) = both_ways((&a.0, &a.1), (&b.0, &b.1));
        for row in [&x, &y] {
            assert_eq!(row["tracked_seconds"], json!(b_total), "{a_starts}: {row}");
        }
        // Everything but `_rev`, which counts each store's own writes.
        let (mut x, mut y) = (x, y);
        for row in [&mut x, &mut y] {
            row.as_object_mut().expect("row").remove("_rev");
        }
        assert_eq!(x, y, "{a_starts}: both directions");
    }
}

fn datetime_secs(iso: &str) -> i64 {
    crate::datetime::duration_secs(iso).expect("an ISO duration")
}

/// A stop stamped before the start it closes (a slow clock) still closes
/// it: the task ends pending on both machines, and the interval is zero.
#[test]
fn store_import_merge_orders_a_slow_clock_stop_after_its_start() {
    let (a, b) = a_start_and_a_slow_stop();
    let (x, y) = both_ways((&a.0, &a.1), (&b.0, &b.1));
    for row in [&x, &y] {
        assert_eq!(row["status"], json!("pending"), "{row}");
        assert_eq!(row["active_since"], Value::Null, "{row}");
        assert_eq!(row["tracked_seconds"], Value::Null, "{row}");
    }
}

/// After a slow-clock stop, B runs the timer 100s more. Merging A, which
/// brings no event B lacks, leaves B exactly as it was — no phantom time
/// from reading the slow stop before its start.
#[test]
fn store_import_merge_brings_no_phantom_time_from_a_slow_clock_stop() {
    let (a, mut b) = a_start_and_a_slow_stop();
    b.1.push(logged_s(
        21,
        "start",
        json!({ "interval_started": at_s("10:33:20") }),
        "10:33:20",
    ));
    b.1.push(logged_s(
        22,
        "stop",
        json!({ "tracked": "PT1M40S", "interval_started": at_s("10:33:20") }),
        "10:35:00",
    ));
    b.0 = crafted_row(json!({ "tracked_seconds": 100, "modified": at_s("10:35:00") }));
    let (x, y) = both_ways((&a.0, &a.1), (&b.0, &b.1));
    for row in [&x, &y] {
        assert_eq!(row["tracked_seconds"], json!(100), "{row}");
        assert_eq!(row["status"], json!("pending"), "{row}");
    }
}

/// The same latest event on both sides with different values — one copy
/// took the other's row whole — is broken by a rule both sides compute
/// alike, so the two converge on every later merge.
#[test]
fn store_import_merge_breaks_a_same_event_disagreement_alike_on_both_sides() {
    let ((ar, al), (br, bl)) = skewed_pairs().pop().expect("the equal pair");
    let (x, y) = both_ways((&ar, &al), (&br, &bl));
    assert_eq!(x["title"], y["title"], "{x} / {y}");
    assert_eq!(x["priority"], y["priority"], "{x} / {y}");
}

/// Two events at one instant: the tie breaks on the event id, the same
/// way on both machines, so they converge instead of each keeping its own.
#[test]
fn store_import_merge_breaks_a_same_instant_tie_on_the_event_id() {
    let a_log = [
        added(),
        logged(7, "modify", json!({ "title": "a" }), "09:00"),
    ];
    let a_row = crafted_row(json!({ "title": "a", "modified": at("09:00") }));
    let b_log = [
        added(),
        logged(8, "modify", json!({ "title": "b" }), "09:00"),
    ];
    let b_row = crafted_row(json!({ "title": "b", "modified": at("09:00") }));
    let (x, y) = both_ways((&a_row, &a_log), (&b_row, &b_log));
    assert_eq!(x["title"], json!("b"), "{x}");
    assert_eq!(y["title"], json!("b"), "{y}");
}
