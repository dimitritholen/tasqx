//! `report.summary`: what it counts, what it leaves out and what it says about it.

use super::*;

/// D109: `report.summary`'s `filter` is one of the three call sites that
/// share `validate_filter_projects` (`task.list`, `store.export` are the
/// other two) — an unknown/wrong-case `project:` must refuse here too,
/// not just on the read path most people reach for first.
#[test]
fn report_summary_refuses_a_project_filter_naming_no_live_project() {
    let e = Engine::open_in_memory().unwrap();
    e.project_create(&json!({ "name": "work" })).unwrap();
    e.task_add(&json!({ "title": "t", "project": "work" }))
        .unwrap();

    let err = e
        .report_summary(&json!({ "filter": "project:Work" }))
        .unwrap_err();
    assert_eq!(err.code, crate::error::ErrorCode::NotFound);
    assert!(err.message.contains("Work"), "{}", err.message);
}

/// #234 item 12: a cancelled task's token spend is dropped from the
/// default report with nothing saying it was excluded (D24 says nothing
/// about spend — it excludes cancelled tasks from COUNTS). This test
/// wants a way for a caller to learn the default view omitted spend, not
/// (yet) a change to what the default totals contain.
#[test]
fn report_names_cancelled_spend_it_left_out_of_the_default_totals() {
    let e = Engine::open_in_memory().unwrap();
    let sid = e.task_add(&json!({ "title": "abandoned" })).unwrap()["short_id"].clone();
    e.token_add(&json!({
        "ref": sid, "tool": "claude-code", "source": "self-report",
        "input_tokens": 500, "confidence": "medium",
    }))
    .unwrap();
    e.task_cancel(&json!({ "ref": sid })).unwrap();

    let default = e.report_summary(&json!({})).unwrap();
    assert_eq!(
        default["tokens_excluded_cancelled_tasks"],
        json!(1),
        "one cancelled task with spend was excluded, and the response must say so: {default}"
    );

    // `--all` includes it, and correspondingly nothing was excluded.
    let all = e.report_summary(&json!({ "all": true })).unwrap();
    assert_eq!(all["tokens_excluded_cancelled_tasks"], json!(0));
}

/// The same fixture `tests/increment/` uses for the B1 cluster: a row whose
/// `status` column holds text `Status::parse` rejects. `store.import`
/// accepted such a value until that cluster closed the hole, so this is a
/// real store shape an upgrade has to keep readable, not a hypothetical.
fn store_with_an_unrecognized_status() -> Engine {
    let e = Engine::open_in_memory().unwrap();
    e.task_add(&json!({ "title": "important work" })).unwrap();
    e.conn()
        .execute("UPDATE tasks SET status = 'Done'", [])
        .unwrap();
    e
}

/// `report.summary` aggregates tasks, tags, `blocked` and the token
/// measurements — never an annotation and never the edge list. Dropping
/// the table is what PROVES the read is gone (the same proof as
/// `task_list_never_touches_the_annotations_table` in task/list_read_tests.rs, and the
/// same stake: annotations grow with every note ever written while the
/// report does not, so a summary that scanned them got slower with the
/// log, forever).
#[test]
fn report_summary_never_touches_the_annotations_table() {
    let e = Engine::open_in_memory().unwrap();
    e.task_add(&json!({ "title": "work", "tags": ["a"] }))
        .unwrap();
    e.annotation_add(&json!({ "ref": 1, "body": "a note" }))
        .unwrap();
    e.conn().execute_batch("DROP TABLE annotations").unwrap();

    let out = e.report_summary(&json!({})).unwrap();
    assert_eq!(out["groups"][0]["count"], json!(1));
}

/// D28: `report.summary --group_by status` is a read surface like any other,
/// so it must name the stored text, not the placeholder. Grouping on
/// `t.status` bypassed `Task::status_text` — the single choke point that
/// exists so no surface can print `Pending` as though it were the fact — and
/// filed the row under `pending`. That is worse than a cosmetic mislabel:
/// `tasqx list` and `store.export` both call the same row `Done`, so the
/// report showed one extra open task whose name matched nothing the user
/// could find anywhere else.
#[test]
fn group_by_status_names_the_stored_text_not_the_placeholder() {
    let e = store_with_an_unrecognized_status();
    let out = e
        .report_summary(&json!({ "group_by": "status" }))
        .expect("the report must survive a status the reader cannot parse");
    let groups = out["groups"].as_array().unwrap();
    assert_eq!(groups.len(), 1, "one row in, one group out: {out}");
    assert_eq!(
        groups[0]["status"],
        json!("Done"),
        "report.summary laundered the anomaly into the placeholder"
    );
}

/// The counterpart, kept adjacent so a future "just use status_raw" shortcut
/// cannot pass by accident: on a well-formed row `status_text` is the
/// canonical name, and the group key must stay exactly the lowercase word
/// the filter grammar and the HTML report's CSS classes already use.
#[test]
fn group_by_status_still_names_recognized_statuses_canonically() {
    let e = Engine::open_in_memory().unwrap();
    e.task_add(&json!({ "title": "a" })).unwrap();
    let out = e.report_summary(&json!({ "group_by": "status" })).unwrap();
    assert_eq!(out["groups"][0]["status"], json!("pending"));
}

/// Audit #190, reproduced directly: a task worked a 7.5h interval in July
/// and a 1h interval in August, then completed in September. Before D97,
/// the only date-scoped report (`completed.after:`/`completed.before:`)
/// had no way to ask "how much of this was July's" — it could only bank
/// the WHOLE `tracked_seconds` (8h30m) onto whichever month completion
/// fell in, and every other month saw none of it. `since`/`until` must
/// see each interval in its own month, and the completion month — which
/// had no actual work — must see none.
#[test]
fn since_until_window_tracked_seconds_by_interval_not_by_completion_month() {
    let e = Engine::open_in_memory().unwrap();
    let id = e.task_add(&json!({ "title": "cross-month work" })).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();

    // Interval 1: 2026-07-05 10:00 -> 17:30 (PT7H30M).
    e.conn()
        .execute(
            "INSERT INTO events (id, entity, entity_id, op, payload, ts) VALUES \
         ('evt-1-start', 'task', ?1, 'start', \
         '{\"interval_started\":\"2026-07-05T10:00:00Z\"}', '2026-07-05T10:00:00Z')",
            params![id],
        )
        .unwrap();
    e.conn()
        .execute(
            "INSERT INTO events (id, entity, entity_id, op, payload, ts) VALUES \
         ('evt-1-stop', 'task', ?1, 'stop', '{\"tracked\":\"PT7H30M\"}', \
         '2026-07-05T17:30:00Z')",
            params![id],
        )
        .unwrap();
    // Interval 2: 2026-08-20 09:00 -> 10:00 (PT1H).
    e.conn()
        .execute(
            "INSERT INTO events (id, entity, entity_id, op, payload, ts) VALUES \
         ('evt-2-start', 'task', ?1, 'start', \
         '{\"interval_started\":\"2026-08-20T09:00:00Z\"}', '2026-08-20T09:00:00Z')",
            params![id],
        )
        .unwrap();
    e.conn()
        .execute(
            "INSERT INTO events (id, entity, entity_id, op, payload, ts) VALUES \
         ('evt-2-stop', 'task', ?1, 'stop', '{\"tracked\":\"PT1H\"}', \
         '2026-08-20T10:00:00Z')",
            params![id],
        )
        .unwrap();
    e.conn()
        .execute(
            "UPDATE tasks SET tracked_seconds = 30600, status = 'done', \
             completed = '2026-09-09T12:00:00Z' WHERE id = ?1",
            params![id],
        )
        .unwrap();

    let metrics = json!(["tracked_total"]);

    let july = e
        .report_summary(
            &json!({ "since": "2026-07-01", "until": "2026-08-01", "metrics": metrics }),
        )
        .unwrap();
    assert_eq!(
        july["groups"][0]["tracked_total"],
        json!("PT7H30M"),
        "July's window must see only July's interval: {july}"
    );

    let august = e
        .report_summary(
            &json!({ "since": "2026-08-01", "until": "2026-09-01", "metrics": metrics }),
        )
        .unwrap();
    assert_eq!(
        august["groups"][0]["tracked_total"],
        json!("PT1H"),
        "August's window must see only August's interval: {august}"
    );

    // September is the COMPLETION month, and the bug's exact failure: no
    // actual work happened there, so a correct window must answer PT0S —
    // never the whole PT8H30M lifetime total the old completion-scoped
    // report would have banked here.
    let september = e
        .report_summary(
            &json!({ "since": "2026-09-01", "until": "2026-10-01", "metrics": metrics }),
        )
        .unwrap();
    assert_eq!(
        september["groups"][0]["tracked_total"],
        json!("PT0S"),
        "September had no work at all; the completion month must not inherit the lifetime total: {september}"
    );

    // Unwindowed (no since/until): unchanged, lifetime-total behaviour.
    let lifetime = e.report_summary(&json!({ "metrics": metrics })).unwrap();
    assert_eq!(lifetime["groups"][0]["tracked_total"], json!("PT8H30M"));
}

/// Audit #224, reproduced directly: a task completed weeks before the
/// report's window, but one of its token measurements was RECORDED
/// (`created`) inside the window — the log-parse-after-the-fact shape the
/// audit found. Before D97 the only date-scoped axis was `completed.*`,
/// so a report scoped to "this week" excluded the task entirely and its
/// whole spend vanished, even though the spend was measured this week.
#[test]
fn since_until_windows_token_buckets_by_measurement_date_not_completion_date() {
    let e = Engine::open_in_memory().unwrap();
    let id = e
        .task_add(&json!({ "title": "old task, fresh measurement" }))
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    e.conn()
        .execute(
            "UPDATE tasks SET status = 'done', completed = '2026-08-21T10:00:00Z' \
             WHERE id = ?1",
            params![id],
        )
        .unwrap();
    e.conn()
        .execute(
            "INSERT INTO token_usage (id, task_id, tool, source, model, input_tokens, \
         output_tokens, cache_read_tokens, cache_creation_tokens, confidence, created) \
         VALUES ('tok-1', ?1, 'claude-code', 'log-parse', NULL, 0, 0, 103441261, 0, \
         'medium', '2026-09-09T12:00:00Z')",
            params![id],
        )
        .unwrap();

    // The bug: a completion-scoped "this week" report never sees this
    // task at all, so its 103.4M cache-read tokens are silently absent.
    let by_completion = e
        .report_summary(&json!({
            "filter": "completed.after:2026-09-02",
            "metrics": ["tokens_cache_read"],
        }))
        .unwrap();
    assert!(
        by_completion["groups"].as_array().unwrap().is_empty(),
        "sanity check: completion-scoped filtering excludes this task, \
         which is exactly the defect since/until exists to route around: {by_completion}"
    );

    // The fix: windowing by WHEN THE MEASUREMENT LANDED finds it.
    let by_measurement = e
        .report_summary(&json!({
            "since": "2026-09-02",
            "metrics": ["tokens_cache_read"],
        }))
        .unwrap();
    assert_eq!(
        by_measurement["groups"][0]["tokens_cache_read"],
        json!(103_441_261),
        "a measurement recorded this week must count toward this week's report \
         regardless of when its task completed: {by_measurement}"
    );

    // And a window that EXCLUDES the measurement's instant must see none
    // of it, proving this is real windowing and not just "ignore since".
    let before = e
        .report_summary(&json!({
            "until": "2026-09-09",
            "metrics": ["tokens_cache_read"],
        }))
        .unwrap();
    assert_eq!(
        before["groups"][0]["tokens_cache_read"],
        json!(0),
        "a window ending before the measurement must not count it: {before}"
    );
}

/// #217: D50's trust hierarchy lives in `source`/`confidence` on each
/// measurement, but `report.summary` used to sum the four buckets and drop
/// both — a group whose entire volume came from a low-confidence discovery
/// pass read exactly like one built from verified `otel` correlations. The
/// aggregate must carry the group's WORST confidence forward, so a reader
/// of the rolled-up number can still tell it is not fully trustworthy.
#[test]
fn report_summary_carries_the_groups_worst_confidence() {
    // Two tasks in one group, so the worst confidence carried forward is
    // not tangled with D188's per-task self-report rule (see the sibling
    // tests below for that).
    let e = Engine::open_in_memory().unwrap();
    let a = e.task_add(&json!({ "title": "a" })).unwrap()["short_id"].clone();
    let b = e.task_add(&json!({ "title": "b" })).unwrap()["short_id"].clone();
    e.token_add(&json!({
        "ref": a, "tool": "claude-code", "source": "otel",
        "input_tokens": 10, "confidence": "high",
    }))
    .unwrap();
    e.token_add(&json!({
        "ref": b, "tool": "claude-code", "source": "log-parse",
        "input_tokens": 5, "confidence": "low",
    }))
    .unwrap();

    let out = e
        .report_summary(&json!({ "group_by": "project", "metrics": ["tokens_in"] }))
        .unwrap();
    assert_eq!(
        out["groups"][0]["tokens_confidence"],
        json!("low"),
        "the low measurement must not be laundered away by the high one: {out}"
    );
    assert_eq!(
        out["groups"][0]["tokens_in"],
        json!(15),
        "both tasks' measurements still sum across the group: {out}"
    );
}

/// D188: a task whose HIGH measurement came from a transcript or
/// telemetry (not a self-report) drops its self-report rows from a
/// roll-up — the transcript superseded them, and summing both would bill
/// the identical spend twice.
#[test]
fn report_summary_drops_a_self_report_superseded_by_a_high_measurement() {
    let e = Engine::open_in_memory().unwrap();
    let sid = e.task_add(&json!({ "title": "a" })).unwrap()["short_id"].clone();
    e.token_add(&json!({
        "ref": sid, "tool": "claude-code", "source": "log-parse",
        "input_tokens": 10, "confidence": "high",
    }))
    .unwrap();
    e.token_add(&json!({
        "ref": sid, "tool": "claude-code", "source": "self-report",
        "input_tokens": 5, "confidence": "medium",
    }))
    .unwrap();

    let out = e
        .report_summary(&json!({ "group_by": "project", "metrics": ["tokens_in"] }))
        .unwrap();
    assert_eq!(
        out["groups"][0]["tokens_in"],
        json!(10),
        "only the HIGH row counts, not 10+5: {out}"
    );
    assert_eq!(
        out["groups"][0]["tokens_confidence"],
        json!("high"),
        "{out}"
    );
}

/// D188 supersedes a SELF-REPORT only: two self-reports on one task are
/// separate spend and still sum, whatever their confidence.
#[test]
fn report_summary_still_sums_two_self_reports_of_different_confidence() {
    let e = Engine::open_in_memory().unwrap();
    let sid = e.task_add(&json!({ "title": "a" })).unwrap()["short_id"].clone();
    for (n, conf) in [(10, "medium"), (5, "low")] {
        e.token_add(&json!({
            "ref": sid, "tool": "claude-code", "source": "self-report",
            "input_tokens": n, "confidence": conf,
        }))
        .unwrap();
    }

    let out = e
        .report_summary(&json!({ "group_by": "project", "metrics": ["tokens_in"] }))
        .unwrap();
    assert_eq!(out["groups"][0]["tokens_in"], json!(15), "{out}");
}

/// A reopened task can bank a HIGH located cycle and a LOW discovery
/// cycle: two real, separate spends. Neither is a self-report, so both
/// count — and the group's confidence is the worst of them.
#[test]
fn report_summary_counts_a_high_and_a_low_measured_cycle_on_one_task() {
    let e = Engine::open_in_memory().unwrap();
    let sid = e.task_add(&json!({ "title": "a" })).unwrap()["short_id"].clone();
    for (n, conf) in [(10, "high"), (5, "low")] {
        e.token_add(&json!({
            "ref": sid, "tool": "claude-code", "source": "log-parse",
            "input_tokens": n, "confidence": conf,
        }))
        .unwrap();
    }

    let out = e
        .report_summary(&json!({ "group_by": "project", "metrics": ["tokens_in"] }))
        .unwrap();
    assert_eq!(out["groups"][0]["tokens_in"], json!(15), "{out}");
    assert_eq!(out["groups"][0]["tokens_confidence"], json!("low"), "{out}");
}

/// The field is metadata about the token metrics specifically: a caller
/// who never asked for a token figure gets no confidence marker either,
/// so the two always travel together.
#[test]
fn report_summary_omits_confidence_when_no_token_metric_was_requested() {
    let e = Engine::open_in_memory().unwrap();
    let sid = e.task_add(&json!({ "title": "a" })).unwrap()["short_id"].clone();
    e.token_add(&json!({
        "ref": sid, "tool": "claude-code", "source": "log-parse",
        "input_tokens": 5, "confidence": "low",
    }))
    .unwrap();

    let out = e
        .report_summary(&json!({ "group_by": "project", "metrics": ["count"] }))
        .unwrap();
    assert!(
        out["groups"][0].get("tokens_confidence").is_none(),
        "confidence leaked without a token metric requested: {out}"
    );
}
