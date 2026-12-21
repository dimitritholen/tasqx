//! `task.list`: its limits, its project filter and its sort keys.

use super::list::{resolve_task_list_limit, DEFAULT_TASK_LIST_LIMIT, MAX_TASK_LIST_LIMIT};
use super::test_fixtures::seeded;
use super::*;
use crate::ErrorCode;

/// `limit: 0` must not answer `next_offset` equal to the offset just
/// requested — a naive pager that loops `while next_offset != null` on
/// that shape never terminates, because the same offset comes back
/// forever while `total` stays outstanding.
#[test]
fn task_list_limit_zero_does_not_loop_a_pager() {
    let e = seeded();
    let out = e.task_list(&json!({ "limit": 0 })).unwrap();
    assert_eq!(out["count"], 0);
    assert!(out["total"].as_u64().unwrap() > 0);
    assert_eq!(
        out["next_offset"],
        Value::Null,
        "limit:0 returned an empty page but pointed the caller right back \
         at the offset they just sent, so the documented pager loop \
         `while next_offset != null: offset = next_offset` never ends"
    );
}

/// D110: `task.list` over a caller who names no `limit` at all no longer
/// answers the whole store — measured at 10,000 tasks, 4.55 MB and
/// roughly 1.1M tokens for one response, with nothing saying anything was
/// left out. The default now lives in the engine (D63/D70's placement,
/// transport-only, is superseded), so `task.list` directly — the path
/// `api`/the CLI drive — is bounded exactly like the MCP transport
/// already bounded its own callers.
#[test]
fn task_list_with_no_limit_named_gets_the_engine_default_page() {
    let e = Engine::open_in_memory().unwrap();
    for i in 0..(DEFAULT_TASK_LIST_LIMIT + 20) {
        e.task_add(&json!({ "title": format!("task {i}") }))
            .unwrap();
    }
    let out = e.task_list(&json!({})).unwrap();
    assert_eq!(
        out["count"].as_u64().unwrap(),
        DEFAULT_TASK_LIST_LIMIT,
        "an absent `limit` must page at the engine default, not answer every row"
    );
    assert_eq!(
        out["total"].as_u64().unwrap(),
        DEFAULT_TASK_LIST_LIMIT + 20,
        "`total` still counts every matching row, so the caller can tell a page from the store"
    );
    assert_eq!(
        out["next_offset"],
        json!(DEFAULT_TASK_LIST_LIMIT),
        "next_offset must name where the rest of the store starts"
    );
}

/// D110's other half: a caller who NAMES a `limit` past
/// [`MAX_TASK_LIST_LIMIT`] is clamped rather than honoured, on D43's
/// precedent — otherwise `limit: 999999999` is the escape hatch that
/// turns the default page's protection back off just by spelling a
/// number instead of omitting the field.
#[test]
fn task_list_clamps_an_absurdly_large_named_limit() {
    assert_eq!(
        resolve_task_list_limit(&json!({})).unwrap(),
        DEFAULT_TASK_LIST_LIMIT
    );
    assert_eq!(resolve_task_list_limit(&json!({ "limit": 0 })).unwrap(), 0);
    assert_eq!(
        resolve_task_list_limit(&json!({ "limit": 25 })).unwrap(),
        25
    );
    assert_eq!(
        resolve_task_list_limit(&json!({ "limit": MAX_TASK_LIST_LIMIT })).unwrap(),
        MAX_TASK_LIST_LIMIT
    );
    assert_eq!(
        resolve_task_list_limit(&json!({ "limit": MAX_TASK_LIST_LIMIT + 1 })).unwrap(),
        MAX_TASK_LIST_LIMIT
    );
    assert_eq!(
        resolve_task_list_limit(&json!({ "limit": 999_999_999_u64 })).unwrap(),
        MAX_TASK_LIST_LIMIT
    );
    assert_eq!(
        resolve_task_list_limit(&json!({ "limit": u64::MAX })).unwrap(),
        MAX_TASK_LIST_LIMIT
    );

    let e = Engine::open_in_memory().unwrap();
    e.task_add(&json!({ "title": "one task" })).unwrap();
    let out = e.task_list(&json!({ "limit": 999_999_999_u64 })).unwrap();
    assert_eq!(out["count"], json!(1));
    assert_eq!(out["next_offset"], Value::Null);
}

/// An explicit `limit` UNDER the default page is still honoured exactly —
/// D110 only changes the ABSENT case, never second-guesses a caller who
/// named a smaller number on purpose.
#[test]
fn task_list_honours_an_explicit_limit_under_the_default() {
    let e = seeded();
    let out = e.task_list(&json!({ "limit": 1 })).unwrap();
    assert_eq!(out["count"], json!(1));
}

/// D109: `project:` in a filter used to answer `No tasks.` at exit 0 for
/// BOTH an unknown name and a right name typed in the wrong case, the
/// same silence `status:pendign` answered before D34. A `project:` value
/// naming nothing in the live projects table is now `not_found`, on the
/// write side's own exact-match strictness (D23).
#[test]
fn task_list_refuses_a_project_filter_naming_no_live_project() {
    let e = Engine::open_in_memory().unwrap();
    e.project_create(&json!({ "name": "FIN-9695" })).unwrap();
    e.task_add(&json!({ "title": "t", "project": "FIN-9695" }))
        .unwrap();

    // Wrong case: the project exists, but not spelled this way.
    let err = e
        .task_list(&json!({ "filter": "project:fin-9695" }))
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::NotFound);
    assert!(err.message.contains("fin-9695"), "{}", err.message);

    // Genuinely unknown name.
    let err = e
        .task_list(&json!({ "filter": "project:nope-does-not-exist" }))
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::NotFound);
    assert!(
        err.message.contains("nope-does-not-exist"),
        "{}",
        err.message
    );

    // The exact, correctly-cased name still matches, as always.
    let out = e
        .task_list(&json!({ "filter": "project:FIN-9695" }))
        .unwrap();
    assert_eq!(out["count"], json!(1));
}

/// #215: the only way to reach a task's token spend was `task.get` one
/// ref at a time — `task.list` had no `tokens` field and no `-tokens`
/// sort key, so "which tickets cost the most" cost one round-trip per
/// task on a store where the SQL underneath answers it in one GROUP BY.
#[test]
fn task_list_sorts_and_projects_by_token_spend() {
    let e = Engine::open_in_memory().unwrap();
    e.task_add(&json!({ "title": "cheap" })).unwrap();
    e.task_add(&json!({ "title": "expensive" })).unwrap();
    // #1 (cheap) gets a small measurement, #2 (expensive) a large one, so
    // `-tokens` must put #2 first.
    e.token_add(&json!({
        "ref": 1, "source": "self-report", "tool": "claude-code",
        "confidence": "medium", "input_tokens": 10, "output_tokens": 5,
    }))
    .unwrap();
    e.token_add(&json!({
        "ref": 2, "source": "self-report", "tool": "claude-code",
        "confidence": "medium", "input_tokens": 1000, "output_tokens": 500,
        "cache_read_tokens": 2000, "cache_creation_tokens": 300,
    }))
    .unwrap();

    let out = e
        .task_list(&json!({ "sort": ["-tokens"], "fields": ["short_id", "tokens"] }))
        .unwrap();
    let tasks = out["tasks"].as_array().unwrap();
    assert_eq!(tasks.len(), 2);
    assert_eq!(
        tasks[0]["short_id"],
        json!(2),
        "the pricier task sorts first"
    );
    assert_eq!(
        tasks[0]["tokens"],
        json!({
            "input_tokens": 1000,
            "output_tokens": 500,
            "cache_read_tokens": 2000,
            "cache_creation_tokens": 300,
            "total_tokens": 0,
        }),
        "the four buckets, never a blended total (D48), and the D167 unsplit count apart"
    );
    assert_eq!(
        tasks[1]["tokens"],
        json!({
            "input_tokens": 10,
            "output_tokens": 5,
            "cache_read_tokens": 0,
            "cache_creation_tokens": 0,
            "total_tokens": 0,
        })
    );

    // Default listing (no `fields`) still omits `tokens`, exactly like
    // `depends_on` — a projection nobody asked for costs nothing.
    let default_out = e.task_list(&json!({})).unwrap();
    assert!(
        default_out["tasks"][0].get("tokens").is_none(),
        "tokens must stay opt-in on the default row"
    );
}

/// #663/D173: `estimate` and `tracked` join `SORT_KEYS` so grooming can
/// sort by size, not just urgency. Both are magnitudes with a "no value"
/// case — no `estimate` at all, or `tracked_seconds == 0` because the
/// task was never started — and that case sorts LAST whichever way `-`
/// points, the same promise `due` and `priority` keep (#775) through
/// `opt_cmp_last`, despite `compare_by`'s blanket `desc` reversal (D173's finding). Proven both directions so a
/// regression that only flips the ascending half would still go red.
#[test]
fn task_list_sorts_by_estimate_and_tracked_with_untracked_last() {
    let e = Engine::open_in_memory().unwrap();
    e.task_add(&json!({ "title": "small", "estimate": "PT30M" }))
        .unwrap();
    e.task_add(&json!({ "title": "big", "estimate": "PT4H" }))
        .unwrap();
    e.task_add(&json!({ "title": "unestimated" })).unwrap();

    let short_ids = |out: &Value| -> Vec<i64> {
        out["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["short_id"].as_i64().unwrap())
            .collect()
    };

    let desc = e
        .task_list(&json!({ "sort": ["-estimate"], "fields": ["short_id"] }))
        .unwrap();
    assert_eq!(
        short_ids(&desc),
        [2, 1, 3],
        "-estimate: biggest first, the unestimated task last"
    );
    let asc = e
        .task_list(&json!({ "sort": ["estimate"], "fields": ["short_id"] }))
        .unwrap();
    assert_eq!(
        short_ids(&asc),
        [1, 2, 3],
        "estimate: smallest first, the unestimated task STILL last"
    );

    // `tracked_seconds` is never literally absent — 0 (never started) is
    // the "no value" case `-estimate` above spelled as `None`.
    e.task_modify(&json!({ "ref": "1", "set": { "tracked": "PT2H" } }))
        .unwrap();
    e.task_modify(&json!({ "ref": "2", "set": { "tracked": "PT10M" } }))
        .unwrap();
    // #3 stays untracked.

    let desc = e
        .task_list(&json!({ "sort": ["-tracked"], "fields": ["short_id"] }))
        .unwrap();
    assert_eq!(
        short_ids(&desc),
        [1, 2, 3],
        "-tracked: most-tracked first, the untracked task last"
    );
    let asc = e
        .task_list(&json!({ "sort": ["tracked"], "fields": ["short_id"] }))
        .unwrap();
    assert_eq!(
        short_ids(&asc),
        [2, 1, 3],
        "tracked: least-tracked first, the untracked task STILL last"
    );
}

/// #76.1: `fields: []` used to mean "restrict every row to nothing",
/// returning `{}` per row, while OMITTING `fields` entirely meant no
/// restriction — an empty list and no list are different requests in
/// every other params object this engine reads, but here they answered
/// oppositely. The schema says `fields` "restrict[s] each row to these
/// fields"; an empty list names none, so it must behave exactly like
/// omitting the param, not like a maximal restriction.
#[test]
fn task_list_empty_fields_is_no_restriction() {
    let e = Engine::open_in_memory().unwrap();
    e.task_add(&json!({ "title": "unrestricted" })).unwrap();

    let omitted = e.task_list(&json!({})).unwrap();
    let empty = e.task_list(&json!({ "fields": [] })).unwrap();
    assert_eq!(
        empty["tasks"], omitted["tasks"],
        "`fields: []` must return full rows, identically to omitting `fields`, \
         not `{{}}` per row"
    );
    assert!(
        empty["tasks"][0].get("title").is_some(),
        "an empty `fields` list must not strip every field: {empty}"
    );
}
