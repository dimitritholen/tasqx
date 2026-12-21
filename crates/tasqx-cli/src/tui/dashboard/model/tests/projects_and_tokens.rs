//! The join behind PROJECTS, TOKENS and EFFORT.

use serde_json::{json, Value};

use super::{build_with, group, project, project_list, summary, task_list, task_row, with};

/// A project with no tasks has no summary group at all. It still gets a row —
/// an empty project that vanished from the panel would read as deleted.
#[test]
fn a_project_with_no_tasks_still_gets_a_row() {
    let d = build_with(
        task_list(vec![]),
        summary(vec![]),
        project_list(vec![project("empty", true, false)]),
    );
    let row = d
        .projects
        .rows
        .iter()
        .find(|r| r.name() == Some("empty"))
        .expect("an empty project keeps its row");
    assert_eq!(row.open, 0);
    assert!(row.is_default);
}

/// An archived project that still holds tasks does get a summary group, so it
/// must be shown — flagged, and after the live ones.
#[test]
fn an_archived_project_that_still_holds_tasks_is_shown_last() {
    let tasks = task_list(vec![
        with(task_row(1, "live work"), "project", json!("live")),
        with(task_row(2, "old work"), "project", json!("retired")),
    ]);
    let d = build_with(
        tasks,
        summary(vec![
            group("live", "PT0S", "PT0S", [0; 4]),
            group("retired", "PT0S", "PT0S", [0; 4]),
        ]),
        project_list(vec![
            project("live", true, false),
            project("retired", false, true),
        ]),
    );
    let names: Vec<Option<&str>> = d.projects.rows.iter().map(|r| r.name()).collect();
    assert_eq!(
        names,
        vec![Some("live"), Some("retired")],
        "archived projects sort after live ones"
    );
    assert!(d.projects.rows[1].archived);
}

/// `report.summary`'s `count` excludes cancelled work (D24) while the snapshot
/// does not. The panel counts from the SNAPSHOT, so a PROJECTS row can never
/// disagree with NEXT UP about the same project.
#[test]
fn the_project_open_count_comes_from_the_snapshot_not_from_the_summary() {
    let tasks = task_list(vec![
        with(task_row(1, "open"), "project", json!("work")),
        with(
            with(task_row(2, "cancelled"), "status", json!("cancelled")),
            "project",
            json!("work"),
        ),
    ]);
    // The summary says count:1 — D24 dropped the cancelled row.
    let d = build_with(
        tasks,
        summary(vec![group("work", "PT1H", "PT30M", [0; 4])]),
        project_list(vec![project("work", true, false)]),
    );
    let row = &d.projects.rows[0];
    assert_eq!(row.open, 1, "one open task, counted from the snapshot");
    assert_eq!(row.est_secs, 3600, "durations still come from the summary");
    assert_eq!(row.tracked_secs, 1800);
}

/// `(none)` is how the summary spells the project-less bucket — and it is also
/// a name a user can really create. The real project wins the key.
#[test]
fn the_none_bucket_maps_to_no_project_unless_a_real_project_is_named_that() {
    let d = build_with(
        task_list(vec![with(task_row(1, "loose"), "project", Value::Null)]),
        summary(vec![group("(none)", "PT0S", "PT0S", [0; 4])]),
        project_list(vec![]),
    );
    assert!(
        d.projects.rows.iter().any(|r| r.name().is_none()),
        "with no real `(none)` project the bucket is the project-less one"
    );

    let d = build_with(
        task_list(vec![with(task_row(1, "odd"), "project", json!("(none)"))]),
        summary(vec![group("(none)", "PT0S", "PT0S", [0; 4])]),
        project_list(vec![project("(none)", false, false)]),
    );
    assert!(
        d.projects.rows.iter().any(|r| r.name() == Some("(none)")),
        "a real project named `(none)` keeps its own identity"
    );
}

/// The four buckets stay apart, in the fixed D48 order, and are never summed
/// into one number — `tokens_total` was removed on purpose (D50).
#[test]
fn the_four_token_buckets_stay_in_order_and_are_never_blended() {
    let d = build_with(
        task_list(vec![with(task_row(1, "spendy"), "project", json!("work"))]),
        summary(vec![group("work", "PT0S", "PT0S", [900, 80, 7, 5])]),
        project_list(vec![project("work", true, false)]),
    );
    assert_eq!(d.tokens.rows.len(), 1);
    assert_eq!(
        d.tokens.rows[0].buckets,
        [900, 80, 7, 5],
        "cacheR, cacheW, in, out — the D48 order"
    );
    assert_eq!(d.tokens.totals, [900, 80, 7, 5]);
}

/// A project that spent nothing is not a row in TOKENS. A list of zeroes is
/// noise on a panel whose whole job is to say where the spend went.
#[test]
fn a_project_that_spent_no_tokens_is_left_out_of_the_tokens_panel() {
    let d = build_with(
        task_list(vec![
            with(task_row(1, "spendy"), "project", json!("work")),
            with(task_row(2, "free"), "project", json!("side")),
        ]),
        summary(vec![
            group("work", "PT0S", "PT0S", [10, 0, 0, 0]),
            group("side", "PT0S", "PT0S", [0, 0, 0, 0]),
        ]),
        project_list(vec![
            project("work", true, false),
            project("side", false, false),
        ]),
    );
    let names: Vec<Option<&str>> = d.tokens.rows.iter().map(|r| r.name()).collect();
    assert_eq!(names, vec![Some("work")]);
    assert_eq!(
        d.projects.rows.len(),
        2,
        "but both projects keep their PROJECTS row"
    );
}

/// #217: `report.summary` carries the group's WORST confidence (D50's trust
/// hierarchy) in `tokens_confidence` whenever a token metric was requested,
/// but the dashboard model dropped it on the floor when joining a group into
/// a `TokenRow` — `tasqx --json dashboard | grep -c confidence` found zero
/// hits even against a store the daemon had flagged low-confidence.
#[test]
fn a_token_rows_confidence_survives_the_summary_join() {
    let mut low = group("work", "PT0S", "PT0S", [900, 80, 7, 5]);
    low["tokens_confidence"] = json!("low");
    let d = build_with(
        task_list(vec![with(task_row(1, "spendy"), "project", json!("work"))]),
        summary(vec![low]),
        project_list(vec![project("work", true, false)]),
    );
    assert_eq!(
        d.tokens.rows[0].confidence(),
        Some("low"),
        "the group's low confidence never reached the TokenRow"
    );
}

/// A group with no `tokens_confidence` field (no token metric requested, or a
/// store with nothing to measure) must not fabricate one.
#[test]
fn a_token_row_with_no_confidence_field_reports_none() {
    let d = build_with(
        task_list(vec![with(task_row(1, "spendy"), "project", json!("work"))]),
        summary(vec![group("work", "PT0S", "PT0S", [900, 80, 7, 5])]),
        project_list(vec![project("work", true, false)]),
    );
    assert_eq!(d.tokens.rows[0].confidence(), None);
}

/// EFFORT sums the estimate over OPEN rows, not over the store.
///
/// `report.summary`'s `est_total` is scoped by D24, which counts finished work
/// — so it answers "how much was ever estimated". This panel asks "how much is
/// left", and the two differ by everything already done. Taking the summary's
/// number would have been one line shorter and a different question.
#[test]
fn effort_counts_the_estimate_left_not_the_estimate_ever() {
    let d = build_with(
        task_list(vec![
            with(task_row(1, "open"), "estimate", json!("PT2H")),
            with(
                with(task_row(2, "finished"), "estimate", json!("PT10H")),
                "status",
                json!("done"),
            ),
        ]),
        summary(vec![group("work", "PT12H", "PT0S", [0, 0, 0, 0])]),
        project_list(vec![project("work", true, false)]),
    );
    assert_eq!(
        d.effort.est_open_secs, 7200,
        "only the open task's two hours are left to do"
    );
    assert!(
        d.effort.by_project.iter().all(|(_, est, _)| *est == 7200),
        "the finished task's ten hours must not reach the per-project rows: {:?}",
        d.effort.by_project
    );
}

/// #209: one bucket at `i64::MAX` blows `TokenRow::total`'s `sum()` past
/// `i64::MAX`, which wraps to a large NEGATIVE number in release and panics
/// under debug's overflow checks — either way sorting the biggest spender to
/// the BOTTOM of the one panel that exists to surface it, or worse.
#[test]
fn a_token_rows_total_saturates_instead_of_wrapping_negative() {
    let dash = build_with(
        task_list(vec![task_row(1, "a task")]),
        summary(vec![
            group("honest", "PT0S", "PT0S", [100, 100, 100, 100]),
            group("tokentest", "PT0S", "PT0S", [0, 0, i64::MAX, 1]),
        ]),
        project_list(vec![
            project("honest", false, false),
            project("tokentest", false, false),
        ]),
    );
    let rows = &dash.tokens.rows;
    let biggest = rows
        .iter()
        .find(|r| r.name() == Some("tokentest"))
        .expect("the overflowing project must still get a row");
    assert!(
        biggest.total() > 0,
        "an overflowed total must saturate positive, not wrap negative: {}",
        biggest.total()
    );
    assert_eq!(
        rows[0].name(),
        Some("tokentest"),
        "the biggest spender must sort FIRST, not last behind a negative wraparound"
    );
}

/// EFFORT's rows stand in the order of the estimate they show, so the projects
/// behind the total come before those with only time tracked.
#[test]
fn effort_ranks_its_rows_by_the_estimate_it_shows() {
    let row = |n: i64, project: &str, est: Option<&str>, tracked: &str| {
        let mut t = with(task_row(n, project), "project", json!(project));
        t["estimate"] = json!(est);
        t["tracked"] = json!(tracked);
        t
    };
    let tasks = vec![
        row(1, "a", None, "PT8H"),
        row(2, "b", None, "PT9H"),
        row(3, "small", Some("PT1H"), "PT0S"),
        row(4, "big", Some("PT2H"), "PT0S"),
    ];
    let d = build_with(task_list(tasks), summary(vec![]), project_list(vec![]));
    let names: Vec<&str> = d
        .effort
        .by_project
        .iter()
        .map(|(n, _, _)| n.as_deref().unwrap())
        .collect();
    assert_eq!(names, ["big", "small", "b", "a"]);
}
