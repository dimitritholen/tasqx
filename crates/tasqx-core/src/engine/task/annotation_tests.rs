//! The notes a detail read returns: order, pages and limits.

use super::annotations::ANNOTATIONS_PAGE_SQL;
use super::next::{resume_rows_sql, OPENING_PARAGRAPH_SQL};
use super::test_fixtures::{stamp_annotations, with_annotations};
use super::*;

#[test]
fn task_get_returns_the_newest_annotations_when_a_limit_is_given() {
    let e = with_annotations(10);
    let out = e
        .task_get(&json!({ "ref": 1, "annotations_limit": 3 }))
        .unwrap();
    let bodies: Vec<&str> = out["annotations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["body"].as_str().unwrap())
        .collect();
    assert_eq!(bodies, ["note 7", "note 8", "note 9"]);
    assert_eq!(out["annotations_total"], json!(10));
}

/// An offset walks BACKWARDS from the newest, so the caller pages into
/// history without having to know how much of it there is first.
#[test]
fn annotations_offset_pages_back_through_the_history() {
    let e = with_annotations(10);
    let out = e
        .task_get(&json!({ "ref": 1, "annotations_limit": 3, "annotations_offset": 3 }))
        .unwrap();
    let bodies: Vec<&str> = out["annotations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["body"].as_str().unwrap())
        .collect();
    assert_eq!(bodies, ["note 4", "note 5", "note 6"]);
}

/// #30: `annotations(task_id, id)` serves every per-task note read in id
/// order, so none of them sorts a task's notes in a temporary b-tree.
///
/// `resume_rows` keeps one sort: its outer `ORDER BY a.id` ranks the
/// tasks in play by their newest note, a sort of the result rows (one per
/// open task) that no annotations index can serve. It was there before
/// the index and is not a per-task note read; what the index changes for
/// it is the correlated subquery that finds each task's newest note.
#[test]
fn per_task_note_reads_walk_the_task_id_index_without_a_temp_sort() {
    let e = with_annotations(3);
    let plan = |sql: &str| -> Vec<String> {
        let mut stmt = e
            .conn
            .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
            .unwrap();
        let unbound = vec![rusqlite::types::Null; stmt.parameter_count()];
        stmt.query_map(rusqlite::params_from_iter(unbound), |r| {
            r.get::<_, String>(3)
        })
        .unwrap()
        .map(Result::unwrap)
        .collect()
    };
    let uses_index = |steps: &[String]| {
        steps
            .iter()
            .any(|step| step.contains("USING INDEX idx_annotations_task_id (task_id=?)"))
    };
    for sql in [ANNOTATIONS_PAGE_SQL, OPENING_PARAGRAPH_SQL] {
        let steps = plan(sql);
        assert!(
            uses_index(&steps) && !steps.iter().any(|s| s.contains("TEMP B-TREE")),
            "{sql}\nmust walk annotations(task_id, id) with no temp sort: {steps:?}"
        );
    }
    let sql = resume_rows_sql();
    let steps = plan(&sql);
    let sorts: Vec<&String> = steps.iter().filter(|s| s.contains("TEMP B-TREE")).collect();
    assert!(
        uses_index(&steps) && sorts == ["USE TEMP B-TREE FOR ORDER BY"],
        "{sql}\nmust find each newest note through annotations(task_id, id), \
         sorting only the result rows: {steps:?}"
    );
}

/// The page is ordered by `id`, and `created` may not get a vote (D142).
///
/// Ordering by the `created` TEXT put an OLDER annotation above a newer
/// one: under SQLite's BINARY collation `'Z'` (0x5A) sorts above every
/// digit and above `'.'`, so `...10.1Z` > `...10.12Z` > `...10.123Z` even
/// though each is later than the last. A release run caught it — the
/// aarch64 runner is fast enough that ten annotations land inside one
/// millisecond, and any one whose last digit is a zero gets trimmed and
/// jumps the queue. The newest page then returns the wrong rows, and a
/// reader has no way to notice.
#[test]
fn annotations_page_orders_by_id_not_the_variable_length_created_text() {
    let e = with_annotations(4);
    // Chronological, and deliberately DESCENDING in BINARY text order for
    // the first three: 'Z' beats '2', which beats nothing at all.
    stamp_annotations(
        &e,
        &[
            "2026-01-01T00:00:10.1Z",
            "2026-01-01T00:00:10.12Z",
            "2026-01-01T00:00:10.123Z",
            "2026-01-01T00:00:11Z",
        ],
    );

    let page = |limit: u64, offset: u64| -> Vec<String> {
        let out = e
            .task_get(&json!({
                "ref": 1,
                "annotations_limit": limit,
                "annotations_offset": offset,
            }))
            .unwrap();
        out["annotations"]
            .as_array()
            .unwrap()
            .iter()
            .map(|a| a["body"].as_str().unwrap().to_string())
            .collect()
    };

    assert_eq!(
        page(2, 0),
        ["note 2", "note 3"],
        "the newest page is the last two WRITTEN, whatever their text stamps sort like"
    );
    assert_eq!(
        page(2, 2),
        ["note 0", "note 1"],
        "and the offset walks back over the other two, with no row shown twice or skipped"
    );
    assert_eq!(
        page(4, 0),
        ["note 0", "note 1", "note 2", "note 3"],
        "the whole history stays in the order it was written"
    );
}

/// Elision must be SAID, not merely done.
///
/// Silent truncation is worse than the 58 KB payload it replaces: a reader
/// who cannot tell a short history from a trimmed one draws conclusions
/// from the half they were given. This project has paid for that shape
/// repeatedly — a field that drives behaviour and appears on no read
/// surface — so the response names the total and the offset that fetches
/// the next page, and stops naming a next page once there is none.
#[test]
fn an_elided_history_names_its_total_and_the_offset_that_continues_it() {
    let e = with_annotations(10);
    let first = e
        .task_get(&json!({ "ref": 1, "annotations_limit": 4 }))
        .unwrap();
    assert_eq!(first["annotations_total"], json!(10));
    assert_eq!(first["annotations_next_offset"], json!(4));

    let last = e
        .task_get(&json!({ "ref": 1, "annotations_limit": 4, "annotations_offset": 8 }))
        .unwrap();
    assert_eq!(last["annotations"].as_array().unwrap().len(), 2);
    assert!(
        last["annotations_next_offset"].is_null(),
        "the oldest page must not advertise a page behind it"
    );
}

/// Absent means ALL, and it must keep meaning that.
///
/// The bound is transport policy, applied by the MCP server where the
/// payload limit lives (see `mcp::tools_call`); the JSON API itself may not
/// start dropping rows from an answer clients have been reading whole since
/// v1 was frozen. `0` therefore means zero rows, exactly as it does for
/// `task.list`'s `limit` — one sentinel spelling across the API.
#[test]
fn an_absent_limit_returns_the_whole_history_and_zero_returns_none() {
    let e = with_annotations(10);
    let all = e.task_get(&json!({ "ref": 1 })).unwrap();
    assert_eq!(all["annotations"].as_array().unwrap().len(), 10);
    assert_eq!(all["annotations_total"], json!(10));
    assert!(all["annotations_next_offset"].is_null());

    let none = e
        .task_get(&json!({ "ref": 1, "annotations_limit": 0 }))
        .unwrap();
    assert_eq!(none["annotations"].as_array().unwrap().len(), 0);
    assert_eq!(none["annotations_total"], json!(10));
}

/// A negative page size is refused at the edge, not cast into a huge one.
#[test]
fn a_negative_annotations_limit_is_refused() {
    let e = with_annotations(3);
    let err = e
        .task_get(&json!({ "ref": 1, "annotations_limit": -1 }))
        .unwrap_err();
    assert_eq!(err.code, crate::error::ErrorCode::BadRequest);
}
