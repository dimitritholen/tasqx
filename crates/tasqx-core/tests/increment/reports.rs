//! `report.summary`: its counts, its token sums and the tasks it covers (D24).

use crate::common::engine;
use crate::support::plus_hours;
use serde_json::json;
use tasqx_core::{Engine, ErrorCode};

// ---- report.summary aggregation ---------------------------------------------

#[test]
fn report_summary_aggregates_count_est_and_overdue() {
    let e = engine();
    e.project_create(&json!({ "name": "P" })).unwrap(); // D23
    e.project_create(&json!({ "name": "Q" })).unwrap();
    e.task_add(
        &json!({ "title": "p1a", "project": "P", "estimate": "PT2H", "due": plus_hours(-48) }),
    )
    .unwrap();
    e.task_add(
        &json!({ "title": "p1b", "project": "P", "estimate": "PT3H", "due": plus_hours(48) }),
    )
    .unwrap();
    e.task_add(&json!({ "title": "q1", "project": "Q" }))
        .unwrap();

    let rep = e
        .report_summary(&json!({
            "group_by": "project",
            "metrics": ["count", "est_total", "overdue"]
        }))
        .unwrap();
    let groups = rep["groups"].as_array().unwrap();
    assert_eq!(groups.len(), 2);

    let p = groups.iter().find(|g| g["project"] == "P").unwrap();
    assert_eq!(p["count"], 2);
    assert_eq!(p["est_total"], "PT5H"); // 2H + 3H
    assert_eq!(p["overdue"], 1); // only the past-due one

    let q = groups.iter().find(|g| g["project"] == "Q").unwrap();
    assert_eq!(q["count"], 1);
    assert_eq!(q["est_total"], "PT0S");
    assert_eq!(q["overdue"], 0);
}

/// #148: `report.summary`'s `overdue` metric and the filter DSL's
/// `due.before:now` must count the same task the same way. Before this and
/// the `now`-alias fix in `datetime.rs` (#144), `now` in the filter grammar
/// resolved to midnight of today, so a task due only an hour ago — still
/// `report.summary`'s real instant-based check flags it — was invisible to
/// `due.before:now`, because 1-hour-ago is (almost always) LATER than
/// midnight, not before it. The two surfaces disagreed about the same store
/// with nothing on either saying which rule it used.
#[test]
fn overdue_count_matches_the_due_before_now_filter() {
    let e = engine();
    e.task_add(&json!({ "title": "recently overdue", "due": plus_hours(-1) }))
        .unwrap();
    e.task_add(&json!({ "title": "future", "due": plus_hours(48) }))
        .unwrap();

    let rep = e
        .report_summary(&json!({ "metrics": ["overdue"] }))
        .unwrap();
    let total_overdue: i64 = rep["groups"]
        .as_array()
        .unwrap()
        .iter()
        .map(|g| g["overdue"].as_i64().unwrap())
        .sum();
    assert_eq!(
        total_overdue, 1,
        "report.summary must count the recently-overdue task: {rep}"
    );

    let listed = e.task_list(&json!({ "filter": "due.before:now" })).unwrap();
    assert_eq!(
        listed["total"], 1,
        "due.before:now must find the same recently-overdue task \
         report.summary counted, not just tasks overdue since midnight: {listed}"
    );
}

/// D131: `report.summary` counts a date-only deadline as due by the end of its
/// day. A task due today with no time was counted overdue from one second past
/// midnight, so the report and the dashboard disagreed about it all day.
#[test]
fn a_date_only_deadline_today_is_not_yet_overdue_in_report_summary() {
    let e = engine();
    let today = tasqx_core::clock::now()
        .to_zoned(jiff::tz::TimeZone::UTC)
        .date();
    let yesterday = today.yesterday().expect("a day before today");
    e.task_add(&json!({ "title": "due today, no time", "due": today.to_string() }))
        .unwrap();
    e.task_add(&json!({ "title": "due yesterday, no time", "due": yesterday.to_string() }))
        .unwrap();

    let rep = e
        .report_summary(&json!({ "metrics": ["overdue"] }))
        .unwrap();
    let total_overdue: i64 = rep["groups"]
        .as_array()
        .unwrap()
        .iter()
        .map(|g| g["overdue"].as_i64().unwrap())
        .sum();
    assert_eq!(
        total_overdue, 1,
        "only yesterday's date-only deadline is overdue: {rep}"
    );
}

/// Attach one token measurement to a task via `token.add`. Source/confidence
/// come from the closed vocabularies; the four bucket counts are the payload.
/// `confidence: medium` — not `high` — because a self-report cannot claim
/// `high` (#216, D50): confidence describes verifiability, and an unverified
/// claim does not become more checkable by being preferred.
fn add_tokens(e: &Engine, r: &str, input: i64, output: i64, cache_read: i64, cache_creation: i64) {
    e.token_add(&json!({
        "ref": r,
        "tool": "claude-code",
        "source": "self-report",
        "confidence": "medium",
        "input_tokens": input,
        "output_tokens": output,
        "cache_read_tokens": cache_read,
        "cache_creation_tokens": cache_creation,
    }))
    .unwrap();
}

/// #19: a group's token metrics are the sum of the four buckets across every
/// measurement of every task in the group — many measurements per task, many
/// tasks per group — four separate fields, never a blend (D48a, closed for the
/// API by D50). Emitted as JSON integers, never ISO durations (that type is
/// frozen from day one).
#[test]
fn report_summary_sums_token_measurements_per_group() {
    let e = engine();
    e.project_create(&json!({ "name": "P" })).unwrap(); // D23
    e.task_add(&json!({ "title": "a", "project": "P" }))
        .unwrap(); // ref 1
    e.task_add(&json!({ "title": "b", "project": "P" }))
        .unwrap(); // ref 2
                   // Task 1 has two measurements, task 2 has one: the roll-up must cross both
                   // the per-task and the per-group boundary.
    add_tokens(&e, "1", 100, 10, 5, 1);
    add_tokens(&e, "1", 200, 20, 0, 2);
    add_tokens(&e, "2", 300, 30, 7, 0);

    let g = report(
        &e,
        json!({
            "group_by": "project",
            "metrics": [
                "tokens_in", "tokens_out", "tokens_cache_read",
                "tokens_cache_creation"
            ]
        }),
    );
    assert_eq!(g["tokens_in"], 600); // 100 + 200 + 300
    assert_eq!(g["tokens_out"], 60); // 10 + 20 + 30
    assert_eq!(g["tokens_cache_read"], 12); // 5 + 0 + 7
    assert_eq!(g["tokens_cache_creation"], 3); // 1 + 2 + 0
                                               // The JSON type is an integer, not a string — the type contract, not a
                                               // value spot-check, is what breaks a client if it ever regresses to
                                               // iso_duration.
    for m in [
        "tokens_in",
        "tokens_out",
        "tokens_cache_read",
        "tokens_cache_creation",
    ] {
        assert!(g[m].is_i64(), "{m} must be a JSON integer, got {}", g[m]);
    }

    // D50: `tokens_total` left the metric vocabulary. Asking for it must be a
    // refusal, not a silently absent column — the fail-loud rule the G1 cluster
    // already pinned for every other unknown metric.
    let err = e
        .report_summary(&json!({ "group_by": "project", "metrics": ["tokens_total"] }))
        .expect_err("tokens_total is no longer a metric (D50); it must be refused");
    assert_eq!(err.code, ErrorCode::BadRequest);
}

/// #217: `report.summary`'s `tokens_confidence` is the WORST grade among the
/// group's measurements, never "whichever `token.add` ran last" — a rank
/// swap between high and medium, or a last-one-seen aggregation instead of a
/// minimum, would let a medium self-report get laundered by a high log-parse
/// measurement. Proved in both insertion orders so a bug tied to which task
/// was written first cannot hide behind one ordering. A third case (low
/// beside high on one task) is deliberately not repeated here: a HIGH↔LOW
/// rank swap already fails the `e` block above (high's swapped rank would
/// then read below medium's), a MEDIUM↔LOW swap is killed by the unit test
/// `confidence_rank_orders_high_above_medium_above_low`, and the
/// high+low→low case itself is `report_summary_carries_the_groups_worst_confidence`
/// verbatim.
#[test]
fn report_summary_confidence_is_the_worst_grade_regardless_of_insertion_order() {
    let e = engine();
    e.project_create(&json!({ "name": "P" })).unwrap(); // D23
    e.task_add(&json!({ "title": "a", "project": "P" }))
        .unwrap(); // ref 1
    e.task_add(&json!({ "title": "b", "project": "P" }))
        .unwrap(); // ref 2
                   // A log-parse source may claim high; only a self-report may not (#216, D50).
    e.token_add(&json!({
        "ref": "1", "tool": "claude-code", "source": "log-parse",
        "confidence": "high", "input_tokens": 10,
    }))
    .unwrap();
    e.token_add(&json!({
        "ref": "2", "tool": "claude-code", "source": "self-report",
        "confidence": "medium", "input_tokens": 20,
    }))
    .unwrap();
    let g = report(
        &e,
        json!({ "group_by": "project", "metrics": ["tokens_in"] }),
    );
    assert_eq!(
        g["tokens_confidence"], "medium",
        "the medium measurement must not be laundered by the high one: {g}"
    );

    // Reversed insertion order: the medium measurement is recorded first,
    // the high one second.
    let e2 = engine();
    e2.project_create(&json!({ "name": "P" })).unwrap();
    e2.task_add(&json!({ "title": "a", "project": "P" }))
        .unwrap(); // ref 1
    e2.task_add(&json!({ "title": "b", "project": "P" }))
        .unwrap(); // ref 2
    e2.token_add(&json!({
        "ref": "1", "tool": "claude-code", "source": "self-report",
        "confidence": "medium", "input_tokens": 20,
    }))
    .unwrap();
    e2.token_add(&json!({
        "ref": "2", "tool": "claude-code", "source": "log-parse",
        "confidence": "high", "input_tokens": 10,
    }))
    .unwrap();
    let g2 = report(
        &e2,
        json!({ "group_by": "project", "metrics": ["tokens_in"] }),
    );
    assert_eq!(
        g2["tokens_confidence"], "medium",
        "reversing which measurement is recorded first must not change the worst grade: {g2}"
    );
}

/// #19 + D24: token measurements attributed to a cancelled task were still
/// genuinely spent, but a report is an aggregation, so they must not inflate the
/// default roll-up any more than the task's own count does. `all:true` is the
/// one way to see abandoned spend.
#[test]
fn report_summary_token_metrics_follow_the_d24_cancelled_scope() {
    let e = engine();
    e.project_create(&json!({ "name": "P" })).unwrap(); // D23
    e.task_add(&json!({ "title": "keep", "project": "P" }))
        .unwrap(); // ref 1
    e.task_add(&json!({ "title": "drop", "project": "P" }))
        .unwrap(); // ref 2
    add_tokens(&e, "1", 0, 100, 0, 0);
    add_tokens(&e, "2", 0, 500, 0, 0); // spent, then abandoned
    e.task_cancel(&json!({ "ref": "2" })).unwrap();

    let g = report(
        &e,
        json!({ "group_by": "project", "metrics": ["tokens_out"] }),
    );
    assert_eq!(
        g["tokens_out"], 100,
        "cancelled work's tokens must stay out of the default roll-up (D24)"
    );

    let g = report(
        &e,
        json!({ "group_by": "project", "all": true, "metrics": ["tokens_out"] }),
    );
    assert_eq!(
        g["tokens_out"], 600,
        "all:true reveals the cancelled task's spend"
    );
}

// ---- D24: report aggregations exclude cancelled by default -------------------

/// Seed one project `P` with one task per interesting status, each carrying a
/// 1-hour estimate so `est_total` reads back as a count of included rows.
fn engine_with_one_task_per_status() -> Engine {
    let e = engine();
    e.project_create(&json!({ "name": "P" })).unwrap(); // D23
    for title in ["pend", "act", "fin", "dead"] {
        e.task_add(&json!({ "title": title, "project": "P", "estimate": "PT1H" }))
            .unwrap();
    }
    // short ids 1..4 in insertion order.
    e.task_start(&json!({ "ref": "2" })).unwrap();
    e.task_done(&json!({ "ref": "3" })).unwrap();
    e.task_cancel(&json!({ "ref": "4" })).unwrap();
    e
}

fn report(e: &Engine, params: serde_json::Value) -> serde_json::Value {
    let rep = e.report_summary(&params).unwrap();
    rep["groups"]
        .as_array()
        .unwrap()
        .first()
        .cloned()
        .unwrap_or(json!({}))
}

/// D24: cancelling is tasqx's only way to get rid of a task (there is no hard
/// delete, DESIGN §7), so before this rule every throwaway task inflated the
/// headline `count`/`est_total`/`tracked_total` forever. An unfiltered report
/// must not count abandoned work.
#[test]
fn report_summary_excludes_cancelled_by_default() {
    let e = engine_with_one_task_per_status();
    // `tracked_total` is deliberately absent: elapsed time is 0s in a fresh
    // fixture, so it would assert nothing here. Its D24 behaviour is pinned by
    // engine/tests/tracked_time.rs::report_summary_tracked_total_drops_cancelled_but_keeps_done,
    // which forges `tracked_seconds` directly.
    let g = report(&e, json!({ "metrics": ["count", "est_total"] }));
    assert_eq!(g["count"], 3, "pending+active+done, not the cancelled one");
    assert_eq!(g["est_total"], "PT3H");
}

/// The other half of D24: `done` is real work and keeps counting. Excluding it
/// alongside `cancelled` would make `tracked_total` useless — tracked time is
/// overwhelmingly logged against tasks that are now finished.
#[test]
fn report_summary_still_counts_done_tasks() {
    let e = engine_with_one_task_per_status();
    let rep = e
        .report_summary(&json!({ "group_by": "status", "metrics": ["count"] }))
        .unwrap();
    let groups = rep["groups"].as_array().unwrap();
    let done = groups.iter().find(|g| g["status"] == "done");
    assert!(done.is_some(), "done must survive the default: {groups:?}");
    assert_eq!(done.unwrap()["count"], 1);
    assert!(
        groups.iter().all(|g| g["status"] != "cancelled"),
        "cancelled must not appear: {groups:?}"
    );
}

/// D24 rule 1: `--all` turns the default off entirely, which is the only way to
/// see abandoned work in an aggregation.
#[test]
fn report_summary_all_true_includes_cancelled_again() {
    let e = engine_with_one_task_per_status();
    let g = report(
        &e,
        json!({ "all": true, "metrics": ["count", "est_total"] }),
    );
    assert_eq!(g["count"], 4);
    assert_eq!(g["est_total"], "PT4H");
}

/// D24 rule 2 beats rule 3: an explicitly-typed filter is used literally. Typing
/// `tasqx report status:cancelled` and getting an empty table back reads as a
/// bug however well the default is documented.
#[test]
fn report_summary_honours_an_explicit_status_filter() {
    let e = engine_with_one_task_per_status();
    let g = report(
        &e,
        json!({ "filter": "status:cancelled", "metrics": ["count"] }),
    );
    assert_eq!(
        g["count"], 1,
        "the default must step aside, not narrow to nothing"
    );
}

/// Rule 2 also covers `@working`, which names a status set without using the
/// word `status`. Note what this test does and does not prove: `@working`
/// already restricts to pending+active, so the skip-cancelled default would
/// change nothing on top of it — the count is 2 either way. It pins that
/// `@working` is honoured literally; the structural-vs-lexical distinction it
/// motivates is guarded by filter::tests::tree_reads::constrains_status_sees_only_real_status_predicates.
#[test]
fn report_summary_honours_working_literally() {
    let e = engine_with_one_task_per_status();
    let g = report(&e, json!({ "filter": "@working", "metrics": ["count"] }));
    assert_eq!(g["count"], 2, "pending + active");
}

/// A store can still hold an unreadable estimate: stores predate the parser
/// guard, and `store.import` used to write these columns raw. `report` must
/// survive it — the reader returns None and the roll-up skips it, rather than
/// aborting the process.
///
/// Seeded by raw SQL rather than through `store.import`, which is now a strict
/// door (B2) and no longer able to produce this row. That is the point of the
/// pairing: writes refuse the value, reads still cope with one already stored.
#[test]
fn report_over_an_unreadable_estimate_does_not_panic() {
    let e = engine();
    e.project_create(&json!({ "name": "p" })).unwrap(); // D23
    e.task_add(&json!({ "title": "huge", "project": "p", "estimate": "PT4H" }))
        .unwrap();
    e.task_add(&json!({ "title": "real", "project": "p", "estimate": "PT4H" }))
        .unwrap();
    e.conn()
        .execute(
            "UPDATE tasks SET estimate = 'P7000000000000000000D' WHERE title = 'huge'",
            [],
        )
        .unwrap();
    let r = e
        .report_summary(&json!({ "metrics": ["count", "est_total"] }))
        .expect("report must not panic over an unreadable estimate");
    let row = &r["groups"][0];
    assert_eq!(row["count"], json!(2), "both rows are still counted");
    // The unreadable row contributes nothing; the real 4h survives rather than
    // being swallowed by a wrapped total.
    assert_eq!(row["est_total"], json!("PT4H"), "got {row:?}");
}

/// The same silent drop, one method over: `report.summary`'s `metrics`.
///
/// `SUMMARY_METRICS` was already published and the MCP schema already renders
/// it as an `enum` — so an agent is told the set is closed while the engine
/// filtered unknown names out with `filter_map` and answered `ok`. A caller
/// asking for `overdeu` got a table with the column missing and no reason to
/// doubt it. Fixed against the constant that already existed.
#[test]
fn an_unknown_metric_is_rejected_rather_than_filtered_out() {
    let e = engine();
    e.task_add(&json!({ "title": "a" })).unwrap();

    let err = e
        .report_summary(&json!({ "group_by": "project", "metrics": ["count", "overdeu"] }))
        .expect_err("an unknown metric must not be silently dropped");
    assert_eq!(err.code, ErrorCode::BadRequest);
    assert!(
        err.message.contains("overdeu"),
        "the error must name it: {}",
        err.message
    );
    for m in tasqx_core::engine::SUMMARY_METRICS {
        assert!(
            err.message.contains(m),
            "the error must list the way out ({m}): {}",
            err.message
        );
    }

    for m in tasqx_core::engine::SUMMARY_METRICS {
        e.report_summary(&json!({ "group_by": "project", "metrics": [m] }))
            .unwrap_or_else(|e| panic!("published metric {m} was rejected: {}", e.message));
    }
}
