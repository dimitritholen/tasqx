//! Tracked time counted from two logs.

use super::*;

/// D189: one interval, closed on both machines — B stopped it at
/// 10:00, A at 11:00 — is one interval. It counts once, at the longer
/// of its two closes, in both directions: 2h, not the 3h of both.
#[test]
fn store_import_merge_counts_an_interval_closed_on_both_sides_once() {
    let a_log = [
        added(),
        started(2, "09:00"),
        logged(3, "stop", json!({ "tracked": "PT2H" }), "11:00"),
    ];
    let a_row = crafted_row(json!({ "tracked_seconds": 7200, "modified": at("11:00") }));
    let b_log = [
        added(),
        started(2, "09:00"),
        logged(4, "stop", json!({ "tracked": "PT1H" }), "10:00"),
    ];
    let b_row = crafted_row(json!({ "tracked_seconds": 3600, "modified": at("10:00") }));
    let (x, y) = both_ways((&a_row, &a_log), (&b_row, &b_log));
    assert_eq!(x["tracked_seconds"], json!(7200), "into a: {x}");
    assert_eq!(y["tracked_seconds"], json!(7200), "into b: {y}");

    // A `done` that closed the same interval on B is the same case.
    let b_log = [
        added(),
        started(2, "09:00"),
        logged(4, "done", json!({ "completed": at("10:00") }), "10:00"),
    ];
    let b_row = crafted_row(json!({
        "status": "done", "completed": at("10:00"),
        "tracked_seconds": 3600, "modified": at("10:00"),
    }));
    let (x, y) = both_ways((&a_row, &a_log), (&b_row, &b_log));
    assert_eq!(x["tracked_seconds"], json!(7200), "into a: {x}");
    assert_eq!(y["tracked_seconds"], json!(7200), "into b: {y}");
    assert_eq!(x["status"], y["status"], "{x} / {y}");
}

/// D189: A's timer is still running when B, which never saw it
/// start, completes the task at 10:00. The completion wins the status,
/// and A's open hour is folded in up to it rather than dropped with the
/// anchor — in both directions.
#[test]
fn store_import_merge_folds_an_open_interval_the_other_side_closed_the_task_over() {
    let a_log = [added(), started(2, "09:00")];
    let a_row = crafted_row(json!({
        "status": "active", "active_since": at("09:00"), "modified": at("09:00"),
    }));
    let b_log = [
        added(),
        logged(5, "done", json!({ "completed": at("10:00") }), "10:00"),
    ];
    let b_row = crafted_row(json!({
        "status": "done", "completed": at("10:00"), "modified": at("10:00"),
    }));
    let (x, y) = both_ways((&a_row, &a_log), (&b_row, &b_log));
    for row in [&x, &y] {
        assert_eq!(row["status"], json!("done"), "{row}");
        assert_eq!(row["active_since"], Value::Null, "{row}");
        assert_eq!(row["tracked_seconds"], json!(3600), "{row}");
    }
}

/// Both timers running at merge time. Two independent starts: the later
/// one is the timer that keeps running, and the gap between the two
/// starts is not banked — it was measured across two machines' clocks,
/// which is how skew would become time. One shared start: still one
/// running timer and nothing banked.
#[test]
fn store_import_merge_with_both_timers_running_converges() {
    let a_log = [added(), started(2, "09:00")];
    let a_row = crafted_row(json!({
        "status": "active", "active_since": at("09:00"), "modified": at("09:00"),
    }));
    let b_log = [added(), started(6, "09:30")];
    let b_row = crafted_row(json!({
        "status": "active", "active_since": at("09:30"), "modified": at("09:30"),
    }));
    let (x, y) = both_ways((&a_row, &a_log), (&b_row, &b_log));
    for row in [&x, &y] {
        assert_eq!(row["status"], json!("active"), "{row}");
        assert_eq!(row["active_since"], json!(at("09:30")), "{row}");
        assert_eq!(row["tracked_seconds"], Value::Null, "{row}");
    }

    let (x, y) = both_ways((&a_row, &a_log), (&a_row, &a_log));
    for row in [&x, &y] {
        assert_eq!(row["active_since"], json!(at("09:00")), "{row}");
        assert_eq!(row["tracked_seconds"], Value::Null, "nothing banked: {row}");
    }
}

/// D189: a task that reached this store through a plain import of a
/// document with no events has only that import in its log — nothing to
/// read a field's last writer from. The whole-row `modified` rule stands,
/// so an OLDER payload that does carry a log does not take every field.
#[test]
fn store_import_merge_without_a_shared_add_falls_back_to_modified() {
    let stored = crafted_row(json!({ "title": "the stored title", "modified": at("12:00") }));
    let e = machine(&stored, &[]);
    let payload = crafted_row(json!({ "title": "the payload title" }));
    let row = merged_with(&e, &payload, &[added()]);
    assert_eq!(row["title"], json!("the stored title"), "{row}");
}

/// D189: time the merge banks is time the union history explains, so it
/// survives the trip back. A's timer runs from 09:00; B, which never saw
/// it start, completes the task at 10:00. A absorbs B and banks the hour
/// up to the completion, then B absorbs A and ends at the same hour.
#[test]
fn store_import_merge_banked_time_survives_the_way_back() {
    let a = machine(
        &crafted_row(json!({
            "status": "active", "active_since": at("09:00"), "modified": at("09:00"),
        })),
        &[added(), started(2, "09:00")],
    );
    let b_row = crafted_row(json!({
        "status": "done", "completed": at("10:00"), "modified": at("10:00"),
    }));
    let b_log = [
        added(),
        logged(5, "done", json!({ "completed": at("10:00") }), "10:00"),
    ];
    let b = machine(&b_row, &b_log);
    let a_after = merged_with(&a, &b_row, &b_log);
    assert_eq!(a_after["tracked_seconds"], json!(3600), "{a_after}");
    let mut doc = a.store_export(&json!({})).expect("export a");
    doc["merge"] = json!(true);
    b.store_import(&doc).expect("b absorbs a");
    let b_after = exported_row(&b, TID);
    assert_eq!(b_after["tracked_seconds"], json!(3600), "{b_after}");
    assert_eq!(b_after["status"], json!("done"), "{b_after}");
}

/// D189: banking an interval nobody closed never reaches past the next
/// event its own machine wrote after the start, so the other machine's
/// clock cannot stretch it. A's timer runs from 09:00 and A retitles the
/// task at 09:10; B, which never saw the start, completes it at 10:00.
#[test]
fn store_import_merge_caps_banked_time_at_the_same_side_next_event() {
    let a_row = crafted_row(json!({
        "title": "retitled", "status": "active", "active_since": at("09:00"),
        "modified": at("09:10"),
    }));
    let a_log = [
        added(),
        started(2, "09:00"),
        logged(7, "modify", json!({ "title": "retitled" }), "09:10"),
    ];
    let b_row = crafted_row(json!({
        "status": "done", "completed": at("10:00"), "modified": at("10:00"),
    }));
    let b_log = [
        added(),
        logged(5, "done", json!({ "completed": at("10:00") }), "10:00"),
    ];
    let (x, y) = both_ways((&a_row, &a_log), (&b_row, &b_log));
    for row in [&x, &y] {
        assert_eq!(row["tracked_seconds"], json!(600), "{row}");
        assert_eq!(row["status"], json!("done"), "{row}");
    }
}

/// D189: the span banked for a timer nobody closed is read from the union
/// alone, and clipped at the latest reset, so three stores folded into one
/// in every order end on the same total. A runs a timer; B cancels and
/// reopens without seeing it; C resets the total to 5m and cancels.
#[test]
fn store_import_merge_banks_the_same_span_in_every_merge_order() {
    let stores: [Machine; 3] = [
        (
            crafted_row(json!({
                "status": "active", "active_since": at_s("09:08:12"),
                "tracked_seconds": 600, "tracked_adjustment_seconds": 600,
                "modified": at_s("09:08:12"),
            })),
            vec![
                added(),
                logged_s(
                    41,
                    "adjust_tracked",
                    json!({ "delta_seconds": 600 }),
                    "09:04:20",
                ),
                logged_s(
                    42,
                    "start",
                    json!({ "interval_started": at_s("09:08:12") }),
                    "09:08:12",
                ),
            ],
        ),
        (
            crafted_row(json!({ "modified": at_s("09:24:00") })),
            vec![
                added(),
                logged_s(43, "cancel", json!({ "from": "pending" }), "09:08:31"),
                logged_s(44, "reopen", json!({ "from": "cancelled" }), "09:24:00"),
            ],
        ),
        (
            crafted_row(json!({
                "status": "cancelled", "tracked_seconds": 300,
                "modified": at_s("09:16:12"),
            })),
            vec![
                added(),
                logged_s(45, "modify", json!({ "tracked": "5m" }), "09:13:06"),
                logged_s(46, "cancel", json!({ "from": "pending" }), "09:16:12"),
            ],
        ),
    ];
    let mut totals = Vec::new();
    for [x, y, z] in [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ] {
        let e = machine(&stores[x].0, &stores[x].1);
        merged_with(&e, &stores[y].0, &stores[y].1);
        let row = merged_with(&e, &stores[z].0, &stores[z].1);
        totals.push(((x, y, z), row["tracked_seconds"].clone()));
    }
    for (order, total) in &totals {
        assert_eq!(total, &json!(300), "{order:?}: {totals:?}");
    }
}

/// D189: an `import` event is bookkeeping, not an event on the task's
/// timeline — `store.export` never carries one, so the store's side of a
/// merge would hold it and the payload's side would not. It bounds
/// nothing: A's timer, running from 09:00, is banked up to B's 10:00
/// completion in both directions, not cut off at an import A logged.
#[test]
fn store_import_merge_reads_no_import_event_as_part_of_the_timeline() {
    let a_row = crafted_row(json!({
        "status": "active", "active_since": at("09:00"), "modified": at("09:00"),
    }));
    let a_log = [
        added(),
        started(2, "09:00"),
        logged(40, "import", json!({ "short_id": 1 }), "09:10"),
    ];
    let b_row = crafted_row(json!({
        "status": "done", "completed": at("10:00"), "modified": at("10:00"),
    }));
    let b_log = [
        added(),
        logged(5, "done", json!({ "completed": at("10:00") }), "10:00"),
    ];
    let (x, y) = both_ways((&a_row, &a_log), (&b_row, &b_log));
    for row in [&x, &y] {
        assert_eq!(row["tracked_seconds"], json!(3600), "{row}");
    }
}

/// D189: A holds 5400s — a total it once took whole — and a log that
/// explains an hour of it, ending in a stop at 10:30. B absorbing A ends
/// where A is: the part A's log does not explain is carried, not lost.
#[test]
fn store_import_merge_after_a_banked_stop_converges() {
    let a_row = crafted_row(json!({ "tracked_seconds": 5400, "modified": at("10:30") }));
    let a_log = [
        added(),
        started(2, "09:00"),
        started(6, "09:30"),
        logged(9, "stop", json!({ "tracked": "PT1H" }), "10:30"),
    ];
    let b_row = crafted_row(json!({
        "status": "active", "active_since": at("09:30"), "modified": at("09:30"),
    }));
    let b_log = [added(), started(6, "09:30")];
    let (x, y) = both_ways((&a_row, &a_log), (&b_row, &b_log));
    for row in [&x, &y] {
        assert_eq!(row["tracked_seconds"], json!(5400), "{row}");
        assert_eq!(row["status"], json!("pending"), "{row}");
    }
}

/// D189: three stores, each starting its own timer, merged in different
/// orders until each has seen the others, all end on the same row: the
/// last start keeps running, and no gap between two machines' starts is
/// banked.
#[test]
fn store_import_merge_of_three_stores_is_order_independent() {
    let copy = |since: &str| {
        crafted_row(json!({
            "status": "active", "active_since": at(since), "modified": at(since),
        }))
    };
    let seeds = [
        (copy("09:00"), vec![added(), started(2, "09:00")]),
        (copy("09:30"), vec![added(), started(6, "09:30")]),
        (copy("10:00"), vec![added(), started(10, "10:00")]),
    ];
    let absorb = |into: &Engine, from: &Engine| {
        let mut doc = from.store_export(&json!({})).expect("export");
        doc["merge"] = json!(true);
        into.store_import(&doc).expect("merge");
    };
    let mut finals = Vec::new();
    for order in [[0, 1, 2], [2, 1, 0], [1, 2, 0]] {
        let stores: Vec<Engine> = seeds.iter().map(|(r, l)| machine(r, l)).collect();
        let [x, y, z] = order;
        absorb(&stores[x], &stores[y]);
        absorb(&stores[x], &stores[z]);
        absorb(&stores[y], &stores[x]);
        absorb(&stores[z], &stores[x]);
        for s in &stores {
            finals.push(exported_row(s, TID));
        }
    }
    for row in &finals {
        assert_eq!(row["tracked_seconds"], Value::Null, "{row}");
        assert_eq!(row["active_since"], json!(at("10:00")), "{row}");
    }
}

/// D189: a total the history does not explain — a legacy row, or one that
/// arrived by a plain import — keeps its unexplained part on both sides.
/// It is carried once, as the larger of the two sides' residuals, so a
/// store that already received it through an earlier import does not
/// count it twice.
#[test]
fn store_import_merge_keeps_an_unexplained_total_once() {
    let a_row = crafted_row(json!({ "tracked_seconds": 5000 }));
    let a_log = [added()];
    let b_log = [
        added(),
        logged(
            11,
            "adjust_tracked",
            json!({ "delta_seconds": 1200 }),
            "09:00",
        ),
    ];
    let b_row = crafted_row(json!({
        "tracked_seconds": 1200, "tracked_adjustment_seconds": 1200,
        "modified": at("09:00"),
    }));
    let (x, y) = both_ways((&a_row, &a_log), (&b_row, &b_log));
    for row in [&x, &y] {
        assert_eq!(row["tracked_seconds"], json!(6200), "{row}");
        assert_eq!(row["tracked_adjustment_seconds"], json!(1200), "{row}");
    }

    // B already holding A's 5000 through an earlier import: still 6200.
    let b_row = crafted_row(json!({
        "tracked_seconds": 6200, "tracked_adjustment_seconds": 1200,
        "modified": at("09:00"),
    }));
    let (x, y) = both_ways((&a_row, &a_log), (&b_row, &b_log));
    for row in [&x, &y] {
        assert_eq!(row["tracked_seconds"], json!(6200), "{row}");
    }
}

/// D189: the adjustment is part of the total, so it is clamped with it.
/// A corrected a finished hour away; B reset the total to zero before A's
/// correction landed. The union applies the reset and then the -1h,
/// which would take the total below zero: the total stops at zero and
/// the correction by as much, on both machines.
#[test]
fn store_import_merge_clamps_the_adjustment_with_the_total() {
    let shared = [
        added(),
        started(2, "09:00"),
        logged(3, "stop", json!({ "tracked": "PT1H" }), "10:00"),
    ];
    let mut a_log = shared.to_vec();
    a_log.push(logged(
        12,
        "adjust_tracked",
        json!({ "delta_seconds": -3600 }),
        "11:00",
    ));
    let a_row = crafted_row(json!({
        "tracked_adjustment_seconds": -3600, "modified": at("11:00"),
    }));
    let mut b_log = shared.to_vec();
    b_log.push(logged(13, "modify", json!({ "tracked": "0m" }), "10:30"));
    let b_row = crafted_row(json!({ "modified": at("10:30") }));
    let (x, y) = both_ways((&a_row, &a_log), (&b_row, &b_log));
    for row in [&x, &y] {
        assert_eq!(row["tracked_seconds"], Value::Null, "zero: {row}");
        assert_eq!(
            row["tracked_adjustment_seconds"],
            Value::Null,
            "zero: {row}"
        );
    }
}
