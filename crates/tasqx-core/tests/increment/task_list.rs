//! `task.list`: the filter grammar (D8), the sort keys and the fields it projects.

use crate::common::engine;
use crate::support::{count, plus_hours};
use serde_json::json;
use tasqx_core::ErrorCode;

// ---- A2: due comparison is by INSTANT, not lexicographic ---------------------

#[test]
fn due_before_after_compare_as_instants() {
    let e = engine();
    e.task_add(&json!({ "title": "due tomorrow", "due": plus_hours(24) }))
        .unwrap();

    let next_week = plus_hours(24 * 7);
    let yesterday = plus_hours(-24);

    // Tomorrow is before next week => matches.
    let r = e
        .task_list(&json!({ "filter": format!("due.before:{next_week}") }))
        .unwrap();
    assert_eq!(count(&r), 1);

    // Tomorrow is NOT before yesterday => no match.
    let r = e
        .task_list(&json!({ "filter": format!("due.before:{yesterday}") }))
        .unwrap();
    assert_eq!(count(&r), 0);

    // due.after is the mirror.
    let r = e
        .task_list(&json!({ "filter": format!("due.after:{yesterday}") }))
        .unwrap();
    assert_eq!(count(&r), 1);
}

#[test]
fn due_comparison_respects_timezone_offset_not_string_order() {
    // The classic gotcha: a due instant written in +12:00 is lexicographically
    // *after* a Z bound but temporally *before* it. Instant comparison must
    // match due.before; a naive string `<` would not.
    let e = engine();
    // 2026-07-16T06:00:00+12:00 == 2026-07-15T18:00:00Z
    e.task_add(&json!({ "title": "offset", "due": "2026-07-16T06:00:00+12:00" }))
        .unwrap();

    let r = e
        .task_list(&json!({ "filter": "due.before:2026-07-15T20:00:00Z" }))
        .unwrap();
    assert_eq!(
        count(&r),
        1,
        "18:00Z is before 20:00Z regardless of string form"
    );

    let r = e
        .task_list(&json!({ "filter": "due.before:2026-07-15T12:00:00Z" }))
        .unwrap();
    assert_eq!(count(&r), 0, "18:00Z is not before 12:00Z");
}

#[test]
fn unknown_filter_token_is_rejected_rather_than_widening_the_result() {
    // The inverse of what this test used to pin. Unknown tokens were the
    // always-true term, so `staus:pending` (missing 't') returned BOTH tasks —
    // a typo in a filter handed back more rows than the correct filter would,
    // and nothing said so. A filter exists to narrow; the one failure mode it
    // must not have is silently widening.
    let e = engine();
    e.task_add(&json!({ "title": "one" })).unwrap();
    e.task_add(&json!({ "title": "two" })).unwrap();

    for bogus in ["staus:pending", "unknown:token"] {
        let err = e.task_list(&json!({ "filter": bogus })).expect_err(bogus);
        assert_eq!(
            err.code,
            ErrorCode::BadRequest,
            "{bogus} must be a bad_request"
        );
        assert!(
            err.message.contains(bogus),
            "the message must name the token: {}",
            err.message
        );
    }

    // The empty filter is NOT a malformed one: no filter means no filtering,
    // and breaking that would break every unfiltered list in the tool.
    let r = e.task_list(&json!({ "filter": "" })).unwrap();
    assert_eq!(count(&r), 2);
    let r = e.task_list(&json!({})).unwrap();
    assert_eq!(count(&r), 2);

    // A valid filter still narrows, so the guard cannot be satisfied by a
    // parser that simply rejects everything.
    let r = e.task_list(&json!({ "filter": "status:pending" })).unwrap();
    assert_eq!(count(&r), 2);
    let r = e.task_list(&json!({ "filter": "status:done" })).unwrap();
    assert_eq!(count(&r), 0);
}

#[test]
fn a_dangling_operator_or_unbalanced_paren_is_rejected() {
    // Same silent-widening shape, reached through the grammar rather than a
    // token: `+api or` used to parse as `+api OR <always-true>`, i.e. every
    // task, and `(+api or +infra` dropped the missing paren without a word.
    let e = engine();
    e.task_add(&json!({ "title": "one" })).unwrap();

    for bad in ["+api or", "(+api or +infra", "+api)", "()"] {
        let err = e.task_list(&json!({ "filter": bad })).expect_err(bad);
        assert_eq!(
            err.code,
            ErrorCode::BadRequest,
            "{bad} must be a bad_request"
        );
    }
}

// ---- D8: boolean or + parentheses grouping ----------------------------------

#[test]
fn filter_or_and_parentheses() {
    let e = engine();
    e.task_add(&json!({ "title": "t api", "tags": ["api"] }))
        .unwrap();
    e.task_add(&json!({ "title": "t infra", "tags": ["infra"] }))
        .unwrap();
    e.task_add(&json!({ "title": "t other", "tags": ["other"] }))
        .unwrap();

    // Explicit or.
    let r = e.task_list(&json!({ "filter": "+api or +infra" })).unwrap();
    assert_eq!(count(&r), 2);

    // Parenthesised or, AND-ed with a status predicate.
    let r = e
        .task_list(&json!({ "filter": "(+api or +infra) and status:pending" }))
        .unwrap();
    assert_eq!(count(&r), 2);

    // Implicit AND still means AND: no task has both tags.
    let r = e.task_list(&json!({ "filter": "+api +infra" })).unwrap();
    assert_eq!(count(&r), 0);

    // Precedence: and binds tighter than or.
    // "+api or +infra and +other" == api OR (infra AND other) => only the api task.
    let r = e
        .task_list(&json!({ "filter": "+api or +infra and +other" }))
        .unwrap();
    assert_eq!(count(&r), 1);
    assert_eq!(r["tasks"][0]["title"], "t api");
}

// ---- E3: the computed `blocked` flag survives into the projection -----------

/// `task.list` computed `blocked` for every row (the filter grammar needs it),
/// used it, then threw it away — so `@blocked` could FILTER on a fact that
/// `fields:["blocked"]` could not RETURN. A caller could ask "which of these are
/// blocked" only by issuing one `task.get` per row.
///
/// The export shape is deliberately NOT part of this: `store.export` builds its
/// own §3 object, and D12 makes an unfiltered export a byte-identical round
/// trip. That is asserted here rather than assumed.
#[test]
fn blocked_is_projectable_from_task_list_without_disturbing_export() {
    let e = engine();
    let blocker = e.task_add(&json!({ "title": "blocker" })).unwrap();
    let dependent = e.task_add(&json!({ "title": "dependent" })).unwrap();
    e.dependency_add(&json!({
        "ref": dependent["short_id"].clone(),
        "depends_on": blocker["short_id"].clone(),
    }))
    .unwrap();

    let listed = e
        .task_list(&json!({ "fields": ["short_id", "blocked"], "sort": ["short_id"] }))
        .unwrap();
    let tasks = listed["tasks"].as_array().unwrap();
    assert_eq!(tasks.len(), 2);
    assert_eq!(
        tasks[0]["blocked"], false,
        "the blocker itself is not blocked: {listed}"
    );
    assert_eq!(
        tasks[1]["blocked"], true,
        "the dependent IS blocked and must say so: {listed}"
    );

    // The filter and the projection must be reading the same fact, not two
    // implementations of it that can drift apart.
    let filtered = e
        .task_list(&json!({ "filter": "@blocked", "fields": ["short_id"] }))
        .unwrap();
    assert_eq!(count(&filtered), 1);
    assert_eq!(filtered["tasks"][0]["short_id"], tasks[1]["short_id"]);

    // D12: export -> import -> export is byte-identical, and `blocked` (a
    // derived fact, not stored state) never enters the document.
    let mut first = e.store_export(&json!({})).unwrap();
    for t in first["tasks"].as_array().unwrap() {
        assert!(
            t.get("blocked").is_none(),
            "export must not carry the derived blocked flag: {t}"
        );
    }
    let e2 = engine();
    e2.store_import(&json!({ "tasks": first["tasks"].clone() }))
        .unwrap();
    let mut second = e2.store_export(&json!({})).unwrap();
    // #176 added `events` to the document; this test imports a bare `{tasks}`
    // payload ON PURPOSE, to isolate the `blocked` projection from the rest of
    // the document, so `e2` never had `e`'s `add`/`dependency.add` events to
    // replay — its own `events` is legitimately `[]`. Blanked on both sides
    // before the comparison, the same way this narrower payload was already
    // never going to carry `projects` or `docs` either.
    first["events"] = json!([]);
    second["events"] = json!([]);
    assert_eq!(
        serde_json::to_string(&first).unwrap(),
        serde_json::to_string(&second).unwrap(),
        "carrying blocked into the list projection changed the export round trip"
    );
}

// ---- E7: an unknown sort key is refused, not silently ignored ---------------

/// `compare_by` matched known keys and fell through to `Ordering::Equal` for
/// everything else, so `sort:["bogus"]` returned rows in whatever order the
/// remaining keys (or none) produced — a different question answered with exit
/// 0. Same family as D27's unknown filter token: on a READ path nothing is lost
/// by refusing, and the caller learns immediately instead of trusting an order
/// that was never applied.
#[test]
fn an_unknown_sort_key_is_rejected_and_every_published_one_works() {
    let e = engine();
    e.task_add(&json!({ "title": "a" })).unwrap();
    e.task_add(&json!({ "title": "b" })).unwrap();

    let err = e
        .task_list(&json!({ "sort": ["bogus"] }))
        .expect_err("an unknown sort key must not be silently ignored");
    assert_eq!(err.code, ErrorCode::BadRequest);
    assert!(
        err.message.contains("bogus"),
        "the error must name the offending key: {}",
        err.message
    );
    for k in tasqx_core::engine::SORT_KEYS {
        assert!(
            err.message.contains(k),
            "the error must list the way out ({k}): {}",
            err.message
        );
    }

    // A descending prefix must not smuggle an unknown key past the check.
    let err = e
        .task_list(&json!({ "sort": ["-nope"] }))
        .expect_err("`-nope` must be refused too");
    assert!(
        err.message.contains("nope"),
        "the `-` prefix must be stripped before naming: {}",
        err.message
    );

    // Every published key is genuinely sortable — the constant must not grow a
    // name that `compare_by` does not implement, which would re-open the same
    // silent drop through the front door.
    for k in tasqx_core::engine::SORT_KEYS {
        for spelling in [k.to_string(), format!("-{k}")] {
            let r = e
                .task_list(&json!({ "sort": [spelling.clone()] }))
                .unwrap_or_else(|e| {
                    panic!("published sort key {spelling} was rejected: {}", e.message)
                });
            assert_eq!(count(&r), 2, "sort by {spelling} lost rows");
        }
    }
}

// ---- G1: an unknown `fields` key is refused, not silently dropped -----------

/// The projection loop did `if let Some(v) = full.get(k)` and dropped anything
/// that missed, so `fields:["short_id","titel"]` returned rows without the
/// field, `ok: true`, and no way to tell a typo from an empty column. A script
/// built on it renders blanks forever.
///
/// Fourth instance of one shape (D27's filter token, `!priority`, SORT_KEYS):
/// on a READ path nothing is lost by refusing — the caller retypes — while a
/// silent wrong answer is unfalsifiable.
#[test]
fn an_unknown_fields_key_is_rejected_and_every_published_one_projects() {
    let e = engine();
    e.task_add(&json!({ "title": "write the report" })).unwrap();

    let err = e
        .task_list(&json!({ "fields": ["short_id", "titel"] }))
        .expect_err("an unknown field must not be silently dropped");
    assert_eq!(err.code, ErrorCode::BadRequest);
    assert!(
        err.message.contains("titel"),
        "the error must name the offending key: {}",
        err.message
    );
    assert!(
        err.message.contains("title"),
        "the error must list the way out: {}",
        err.message
    );

    // Every published name really is a key the projection emits, and asking for
    // it returns it. `status_unrecognized` and the two of a
    // stalled task are absent from an
    // ordinary row by design (D28); the first is proven separately below, the
    // second in tests/stalled.rs.
    for f in tasqx_core::engine::TASK_FIELDS.iter() {
        let r = e
            .task_list(&json!({ "fields": [f] }))
            .unwrap_or_else(|e| panic!("published field {f} was rejected: {}", e.message));
        assert_eq!(count(&r), 1, "projecting {f} lost rows");
        if !["status_unrecognized", "stalled_since", "started_by"].contains(&f.as_str()) {
            assert!(
                r["tasks"][0].get(f).is_some(),
                "published field {f} projected nothing"
            );
        }
    }

    // Cross-check between two independently maintained constants: every key you
    // may SORT by must also be a key you may ASK FOR. Neither side derives from
    // the other, so this fails if either drifts.
    for k in tasqx_core::engine::SORT_KEYS {
        assert!(
            tasqx_core::engine::TASK_FIELDS.iter().any(|f| f == k),
            "sort key {k} is not a projectable field"
        );
    }
}

/// D210 / #1119: the filter reaches the title through `task.list`, so an MCP or
/// API caller gets the same bare-word, phrase and `status:any` reading.
#[test]
fn task_list_filters_on_title_words_and_status_any() {
    let e = engine();
    e.task_add(&json!({ "title": "Weekly planning review" }))
        .unwrap();
    e.task_add(&json!({ "title": "Memory explorer polish" }))
        .unwrap();
    let done = e
        .task_add(&json!({ "title": "Memory chore 100%" }))
        .unwrap();
    e.task_done(&json!({ "ref": done["short_id"].clone() }))
        .unwrap();

    let titles = |filter: &str| -> Vec<String> {
        let r = e.task_list(&json!({ "filter": filter })).unwrap();
        r["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["title"].as_str().unwrap().to_string())
            .collect()
    };
    assert_eq!(titles("weekly REVIEW"), ["Weekly planning review"]);
    assert_eq!(titles("\"memory explorer\""), ["Memory explorer polish"]);
    assert_eq!(
        titles("title:\"explorer polish\""),
        ["Memory explorer polish"]
    );
    assert_eq!(titles("memory status:any").len(), 2);
    assert_eq!(titles("100% status:all"), ["Memory chore 100%"]);
    assert_eq!(titles("1_0 status:any").len(), 0, "_ is not a wildcard");
    let err = e
        .task_list(&json!({ "filter": "due.before:" }))
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::BadRequest);
}
