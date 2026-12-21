//! What `task.list` reads from the store, and that both reads agree.

use super::list::unmatchable_stored_statuses;
use super::list_lean::lean_scan_sql;
use super::list_window::sort_window;
use super::snapshot_rows::{not_skipped, snapshot_rows_sql, tag_join_sql};
use super::test_fixtures::{seeded, BusyStore};
use super::*;

/// #94: D268's status pre-filter left the closed rows out of the answer
/// but not out of the read. `status NOT IN (...)` cannot use
/// `idx_tasks_status`, so SQLite planned `SCAN tasks` and stepped over
/// every closed row of a store's history to find its open ones. Each read
/// the pre-filter narrows must search the index instead, and still keep a
/// stored status no variant spells, wherever it sorts against the known
/// names (`Weird` before them all, `dz` between two, `zz` after them all).
#[test]
fn a_closed_heavy_store_reads_its_open_rows_through_the_status_index() {
    let e = Engine::open_in_memory().unwrap();
    e.task_add(&json!({ "title": "the one open task" }))
        .unwrap();
    e.conn
        .execute_batch(
            "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 100000) \
             INSERT INTO tasks (id, short_id, title, status, created, modified, completed) \
             SELECT printf('closed-%06d', i), i + 10, 'closed ' || i, \
                    CASE WHEN i % 3 = 0 THEN 'cancelled' ELSE 'done' END, \
                    '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z', '2026-02-01T00:00:00Z' \
             FROM n;
             INSERT INTO tasks (id, short_id, title, status, created, modified) VALUES \
               ('odd-1', 2, 'stored Weird', 'Weird', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z'), \
               ('odd-2', 3, 'stored dz', 'dz', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z'), \
               ('odd-3', 4, 'stored zz', 'zz', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');",
        )
        .unwrap();

    let now = crate::clock::now();
    for text in ["@working", "status:pending", "status:active"] {
        let skip = unmatchable_stored_statuses(&Filter::parse(text, now).unwrap());
        assert!(!skip.is_empty(), "{text} must rule a status out");
        for sql in [
            lean_scan_sql(&skip),
            snapshot_rows_sql(&not_skipped(&skip, "WHERE", "status")),
            tag_join_sql(&skip),
        ] {
            let mut stmt = e
                .conn
                .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
                .unwrap();
            let plan: Vec<String> = stmt
                .query_map([], |r| r.get::<_, String>(3))
                .unwrap()
                .map(Result::unwrap)
                .collect();
            assert!(
                !plan.iter().any(|step| step.starts_with("SCAN tasks")),
                "{text}: {sql}\nplans a scan of every task: {plan:?}"
            );
        }
    }

    let listed = e.task_list(&json!({ "filter": "@working" })).unwrap();
    let mut titles: Vec<&str> = listed["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["title"].as_str().unwrap())
        .collect();
    titles.sort_unstable();
    assert_eq!(
        titles,
        [
            "stored Weird",
            "stored dz",
            "stored zz",
            "the one open task"
        ],
        "an unknown stored status reads as pending and must stay listed"
    );
}

#[test]
fn task_list_never_touches_the_annotations_table() {
    let e = seeded();
    // Dropping the table is what PROVES the read is gone: a statement
    // count can be met while still scanning a table end to end, and it is
    // the scan — not the statement — that costs a `tasqx list` its time on
    // a store with thousands of annotations.
    e.conn().execute_batch("DROP TABLE annotations").unwrap();

    let out = e.task_list(&json!({ "sort": ["short_id"] })).unwrap();
    assert_eq!(out["count"], 2);
    // `blocked` is read from `dependencies` and must SURVIVE the trim:
    // gating the wrong statement away would silently break `@blocked`
    // filtering and the `blocked` field of every listed row.
    assert_eq!(out["tasks"][0]["blocked"], json!(false));
    assert_eq!(out["tasks"][1]["blocked"], json!(true));
}

#[test]
fn task_list_never_touches_the_token_usage_table() {
    let e = seeded();
    // The same proof as for annotations, for the gate added when token
    // accounting merged — and the stake is higher: `token_usage` gains a
    // row per attributed turn and is never pruned, so a `tasqx list` that
    // scanned it would get slower with every agent turn ever recorded.
    // `seeded()` deliberately writes no measurement, so counting rows here
    // would pass on a broken gate; dropping the table makes the read
    // impossible instead of merely cheap.
    e.conn().execute_batch("DROP TABLE token_usage").unwrap();

    let out = e.task_list(&json!({ "sort": ["short_id"] })).unwrap();
    assert_eq!(out["count"], 2);
}

/// The store [`a_projected_row_is_the_full_row_cut_to_its_fields`] reads:
/// tags, a dependency, a live claim, a token measurement, an unrecognised
/// status, and an estimate per task so `sort: ["estimate"]` (outside
/// `LEAN_SORT_KEYS`, so the full read) orders them by short id.
fn projection_store() -> Engine {
    let e = Engine::open_in_memory().unwrap();
    let first = e
        .task_add(
            &json!({ "title": "first", "tags": ["b", "a"], "due": "2030-01-02",
                          "priority": "H", "estimate": "PT1H" }),
        )
        .unwrap();
    e.task_add(&json!({ "title": "second", "estimate": "PT2H" }))
        .unwrap();
    e.task_add(&json!({ "title": "third", "estimate": "PT3H" }))
        .unwrap();
    e.dependency_add(&json!({ "ref": 2, "depends_on": first["id"] }))
        .unwrap();
    e.task_claim(&json!({ "ref": 1, "actor": "agent-1" }))
        .unwrap();
    e.token_add(&json!({
        "ref": 1,
        "source": crate::tokens::SOURCE_SELF_REPORT,
        "tool": "claude-code",
        "confidence": "medium",
        "input_tokens": 500,
        "output_tokens": 100,
    }))
    .unwrap();
    e.conn()
        .execute("UPDATE tasks SET status = 'zombie' WHERE short_id = 3", [])
        .unwrap();
    e
}

/// `task.list`'s rows with the values a run cannot repeat replaced by
/// placeholders: the ids and the stamps the clock wrote.
fn repeatable_rows(listed: &Value) -> Value {
    let mut rows = listed["tasks"].clone();
    for row in rows.as_array_mut().unwrap() {
        let row = row.as_object_mut().unwrap();
        for key in ["id", "created", "modified", "claim_expires"] {
            if let Some(v) = row.get_mut(key).filter(|v| v.is_string()) {
                *v = json!(format!("<{key}>"));
            }
        }
    }
    rows
}

/// D275: a `fields` row is built key by key rather than cut out of the
/// whole row. Every key, asked for alone and all together, on the lean
/// read and on the full one, must give exactly the rows below — captured
/// from the build before D275, when a projection was the whole row cut
/// down — so drift shared by the whole row and the projection (a key on
/// a row that should not carry it, a lost `null`) fails here too.
#[test]
fn a_projected_row_is_the_full_row_cut_to_its_fields() {
    let e = projection_store();
    let whole = json!([
        {
            "_rev": 2, "active_since": null, "blocked": false, "budget_tokens": null,
            "claim_expires": "<claim_expires>", "claimed_by": "agent-1", "completed": null,
            "created": "<created>", "depends_on": [], "due": "2030-01-02T00:00:00Z",
            "estimate": "PT1H", "id": "<id>", "modified": "<modified>", "priority": "H",
            "project": null, "recurrence": null, "remind": null, "scheduled": null,
            "short_id": 1, "status": "pending", "tags": ["a", "b"], "title": "first",
            "tokens": { "cache_creation_tokens": 0, "cache_read_tokens": 0,
                        "input_tokens": 500, "output_tokens": 100, "total_tokens": 0 },
            "tracked": "PT0S", "tracked_adjustment": "PT0S", "urgency": 6.0, "wait": null
        },
        {
            "_rev": 2, "active_since": null, "blocked": true, "budget_tokens": null,
            "claim_expires": null, "claimed_by": null, "completed": null,
            "created": "<created>", "depends_on": [1], "due": null, "estimate": "PT2H",
            "id": "<id>", "modified": "<modified>", "priority": null, "project": null,
            "recurrence": null, "remind": null, "scheduled": null, "short_id": 2,
            "status": "pending", "tags": [], "title": "second",
            "tokens": { "cache_creation_tokens": 0, "cache_read_tokens": 0,
                        "input_tokens": 0, "output_tokens": 0, "total_tokens": 0 },
            "tracked": "PT0S", "tracked_adjustment": "PT0S", "urgency": 0.0, "wait": null
        },
        {
            "_rev": 1, "active_since": null, "blocked": false, "budget_tokens": null,
            "claim_expires": null, "claimed_by": null, "completed": null,
            "created": "<created>", "depends_on": [], "due": null, "estimate": "PT3H",
            "id": "<id>", "modified": "<modified>", "priority": null, "project": null,
            "recurrence": null, "remind": null, "scheduled": null, "short_id": 3,
            "status": "zombie", "status_unrecognized": true, "tags": [], "title": "third",
            "tokens": { "cache_creation_tokens": 0, "cache_read_tokens": 0,
                        "input_tokens": 0, "output_tokens": 0, "total_tokens": 0 },
            "tracked": "PT0S", "tracked_adjustment": "PT0S", "urgency": 0.0, "wait": null
        }
    ]);
    let cut = |keys: &[&str]| -> Value {
        whole
            .as_array()
            .unwrap()
            .iter()
            .map(|row| {
                Value::Object(
                    keys.iter()
                        .filter_map(|&k| row.get(k).map(|v| (k.to_string(), v.clone())))
                        .collect(),
                )
            })
            .collect()
    };
    let all: Vec<&str> = TASK_FIELDS.iter().map(String::as_str).collect();
    // `short_id` is a lean sort key, `estimate` is not: one read each.
    for sort in ["short_id", "estimate"] {
        let list = |params: Value| {
            let mut params = params;
            params["sort"] = json!([sort]);
            repeatable_rows(&e.task_list(&params).unwrap())
        };
        assert_eq!(list(json!({ "fields": all })), whole, "sort {sort}");
        for key in &all {
            assert_eq!(
                list(json!({ "fields": [key] })),
                cut(&[key]),
                "`fields: [{key}]`, sort {sort}"
            );
        }
        // The default row is the whole row without its two opt-in keys.
        let default: Vec<&str> = all
            .iter()
            .copied()
            .filter(|k| !["depends_on", "tokens"].contains(k))
            .collect();
        assert_eq!(list(json!({})), cut(&default), "default row, sort {sort}");
        // A tag filter still reads the tags a projection leaves out.
        assert_eq!(
            list(json!({ "filter": "+a", "fields": ["short_id"] })),
            json!([{ "short_id": 1 }]),
            "tag filter under a projection without tags, sort {sort}"
        );
    }
}

/// D275: a projection that does not name `tags` never reads them, on the
/// lean read and on the full one. A tag stored as a blob cannot be read
/// as text, so any read of it fails the call.
#[test]
fn a_projection_without_tags_never_reads_them() {
    let e = projection_store();
    e.conn()
        .execute("UPDATE tags SET name = x'ff' WHERE name = 'a'", [])
        .unwrap();
    for sort in ["short_id", "estimate"] {
        let listed = e
            .task_list(&json!({ "fields": ["short_id"], "sort": [sort] }))
            .unwrap_or_else(|err| panic!("sort {sort}: {err:?}"));
        assert_eq!(
            listed["tasks"],
            json!([{ "short_id": 1 }, { "short_id": 2 }, { "short_id": 3 }])
        );
        assert!(
            e.task_list(&json!({ "fields": ["tags"], "sort": [sort] }))
                .is_err(),
            "sort {sort}: asking for `tags` must still read them"
        );
    }
}

/// #13: the partial sort keeps exactly the window a full sort, then the
/// offset and the limit, kept — at every width, including the edges.
#[test]
fn sort_window_keeps_the_window_a_full_sort_keeps() {
    for len in 0..12u64 {
        // A fixed shuffle with repeated primary keys, so the tiebreak
        // decides some places, as `compare_by`'s `short_id` does.
        let rows: Vec<(u64, u64)> = (0..len).map(|i| ((i * 7) % 5, (i * 11) % len)).collect();
        for offset in 0..14 {
            for limit in 0..14 {
                let mut full = rows.clone();
                full.sort();
                full.drain(..offset.min(full.len()));
                full.truncate(limit);
                let mut window = rows.clone();
                sort_window(&mut window, offset, limit, Ord::cmp);
                assert_eq!(window, full, "len {len}, offset {offset}, limit {limit}");
            }
        }
    }
}

/// Task #92: `@working`'s archive lookup and its scan read one snapshot.
/// A second connection archives a project and adds a task the moment the
/// lookup finishes. One snapshot shows either the project's task and not
/// the new one (before both writes) or the new one and not the project's
/// (after both). A lookup outside the read scope saw the first state and
/// the scan the second, so the list carried both. The hook's outcome is
/// kept, because rusqlite swallows a panic in a trace callback, and a
/// second list proves the writes landed and the first snapshot ended.
#[test]
fn working_reads_its_archive_lookup_and_its_scan_from_one_snapshot() {
    use std::sync::{Arc, Mutex};
    let s = BusyStore::new("list-scope");
    let mut e = Engine::open(&s.db()).unwrap();
    e.project_create(&json!({ "name": "home" })).unwrap();
    e.project_create(&json!({ "name": "shelf" })).unwrap();
    e.task_add(&json!({ "title": "on the shelf", "project": "shelf" }))
        .unwrap();
    let outcome: Arc<Mutex<Option<Result<(), String>>>> = Arc::new(Mutex::new(None));
    let hook = Arc::clone(&outcome);
    let db = s.db();
    e.conn_mut()
        .trace_v2(
            rusqlite::trace::TraceEventCodes::SQLITE_TRACE_PROFILE,
            Some(move |ev: rusqlite::trace::TraceEvent<'_>| {
                let rusqlite::trace::TraceEvent::Profile(stmt, _) = ev else {
                    return;
                };
                let mut slot = hook.lock().unwrap();
                if !stmt.sql().contains("FROM projects WHERE archived = 1") || slot.is_some() {
                    return;
                }
                let write = || -> Result<(), String> {
                    let other = Engine::open(&db).map_err(|e| e.message)?;
                    other
                        .project_archive(&json!({ "name": "shelf" }))
                        .map_err(|e| e.message)?;
                    other
                        .task_add(&json!({ "title": "added later", "project": "home" }))
                        .map_err(|e| e.message)?;
                    Ok(())
                };
                let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(write))
                    .unwrap_or_else(|_| Err("the writer panicked".into()));
                *slot = Some(done);
            }),
        )
        .unwrap();
    let titles = |e: &Engine| -> Vec<String> {
        e.task_list(&json!({ "filter": "@working" })).unwrap()["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["title"].as_str().unwrap().to_owned())
            .collect()
    };

    let first = titles(&e);
    let written = outcome.lock().unwrap().clone();
    assert_eq!(written, Some(Ok(())), "the second connection's writes");
    assert_eq!(first, ["on the shelf"], "one snapshot, before both writes");
    assert_eq!(
        titles(&e),
        ["added later"],
        "the next list sees both writes"
    );
}
