//! D393: `task.bulk` runs the same changes on several tasks, as one step.

mod common;

use common::{add, add_with, call, engine, ok};
use serde_json::{json, Value};
use tasqx_core::{Engine, ErrorCode};

fn bulk(tasks: &[i64], changes: Value) -> Value {
    let tasks: Vec<_> = tasks.iter().map(|n| json!({ "ref": n })).collect();
    json!({ "tasks": tasks, "changes": changes })
}

fn change(method: &str, params: Value) -> Value {
    json!({ "method": method, "params": params })
}

fn refused(e: &Engine, params: Value) -> tasqx_core::ApiError {
    call(e, "task.bulk", params).expect_err("refused")
}

fn task(e: &Engine, n: i64) -> Value {
    ok(e, "task.get", json!({ "ref": n }))
}

fn statuses(e: &Engine, tasks: &[i64]) -> Vec<String> {
    let status = |n: &i64| task(e, *n)["status"].as_str().unwrap().to_string();
    tasks.iter().map(status).collect()
}

/// Every row of every table, the search index's own included.
fn whole(e: &Engine) -> Vec<String> {
    let sql = "SELECT name FROM sqlite_schema WHERE type = 'table' ORDER BY name";
    let mut names = e.conn().prepare(sql).unwrap();
    let names = names.query_map([], |r| r.get::<_, String>(0)).unwrap();
    let mut rows = Vec::new();
    for table in names.map(Result::unwrap) {
        let mut all = e.conn().prepare(&format!("SELECT * FROM {table}")).unwrap();
        let n = all.column_count();
        let mut found = all.query([]).unwrap();
        while let Some(row) = found.next().unwrap() {
            let cells: Vec<_> = (0..n).map(|i| format!("{:?}", row.get_ref(i))).collect();
            rows.push(format!("{table} {}", cells.join(" ")));
        }
    }
    rows
}

/// Ten tasks on which finishing writes as much as it can: a next occurrence
/// with a copied note, a reminder, a running clock.
fn ten(e: &Engine) -> Vec<i64> {
    let rich = json!({
        "due": "2027-01-05T17:00:00Z", "remind": "-1h", "recurrence": "every week",
        "tags": ["web"], "annotation": "how to do it",
    });
    let mut tasks = vec![add_with(e, "first", rich)];
    tasks.extend((2..=10).map(|i| add(e, &format!("task {i}"))));
    ok(e, "task.start", json!({ "ref": tasks[1] }));
    tasks
}

fn finish_and_tag() -> Value {
    json!([
        change("task.modify", json!({ "set": { "priority": "H" } })),
        change("tag.add", json!({ "tags": ["urgent"] })),
        change("task.done", json!({})),
    ])
}

#[test]
fn several_changes_on_several_tasks_are_one_step_and_one_undo() {
    let e = engine();
    let tasks = [add(&e, "a"), add(&e, "b"), add(&e, "c")];
    let changes = json!([
        change(
            "task.modify",
            json!({ "set": { "priority": "H", "due": "2027-01-05" } })
        ),
        change("tag.add", json!({ "tags": ["urgent"] })),
    ]);
    let answer = ok(&e, "task.bulk", bulk(&tasks, changes));
    assert_eq!(
        (&answer["count"], &answer["dry_run"]),
        (&json!(3), &json!(false))
    );
    let row = &answer["tasks"][1];
    assert_eq!(
        (&row["short_id"], &row["title"]),
        (&json!(tasks[1]), &json!("b"))
    );
    assert_eq!(row["_rev"], task(&e, tasks[1])["_rev"]);
    assert_eq!(row["results"][0]["set"]["priority"], "H");
    assert_eq!(row["results"][1]["tags"], json!(["urgent"]));

    let steps = ok(&e, "event.steps", json!({ "limit": 1 }));
    assert_eq!(steps["steps"][0]["events"].as_array().unwrap().len(), 6);
    ok(&e, "event.revert", json!({}));
    for n in tasks {
        let t = task(&e, n);
        assert_eq!((&t["priority"], &t["due"]), (&Value::Null, &Value::Null));
        assert_eq!(t["tags"], json!([]));
    }
}

#[test]
fn a_refusal_in_the_middle_leaves_no_trace() {
    let e = engine();
    let tasks = ten(&e);
    let outside = add(&e, "outside");
    let edge = json!({ "ref": tasks[4], "depends_on": outside });
    ok(&e, "dependency.add", edge);
    let before = whole(&e);
    assert!(
        before.iter().any(|row| row.contains("_fts")),
        "the index is in it"
    );

    let no = refused(&e, bulk(&tasks, finish_and_tag()));
    assert_eq!(no.code, ErrorCode::Conflict);
    assert_eq!(whole(&e), before);

    let last = ok(&e, "event.steps", json!({ "limit": 1 }))["steps"][0]["step"].clone();
    ok(&e, "tag.add", json!({ "ref": outside, "tags": ["x"] }));
    let next = ok(&e, "event.steps", json!({ "limit": 1 }))["steps"][0]["step"].clone();
    assert_eq!(next.as_i64(), last.as_i64().map(|n| n + 1));
}

#[test]
fn a_dry_run_answers_as_the_call_would_and_keeps_nothing() {
    let e = engine();
    let tasks = ten(&e);
    let before = whole(&e);
    let mut ask = bulk(&tasks, finish_and_tag());
    ask["dry_run"] = json!(true);
    let dry = ok(&e, "task.bulk", ask.clone());
    assert_eq!(whole(&e), before);

    ask["dry_run"] = json!(false);
    let real = ok(&e, "task.bulk", ask);
    assert_eq!(
        (&dry["dry_run"], &dry["count"]),
        (&json!(true), &real["count"])
    );
    let spawned = |a: &Value| a["tasks"][0]["results"][2]["spawned"]["short_id"].clone();
    assert!(spawned(&real).is_i64());
    assert_eq!(spawned(&dry), spawned(&real));
    let done = &real["tasks"][0]["results"][2];
    assert!(
        done.get("tokens_hint").is_none(),
        "advice on one completion: {done}"
    );
}

#[test]
fn the_refusal_names_every_task_that_refuses() {
    let e = engine();
    let tasks = [add(&e, "a"), add(&e, "b"), add(&e, "c"), 44, 45];
    for n in [tasks[0], tasks[2]] {
        ok(&e, "task.cancel", json!({ "ref": n }));
    }
    let no = refused(&e, bulk(&tasks, json!([change("task.cancel", json!({}))])));
    assert_eq!(no.code, ErrorCode::NotFound, "the code of the first");
    assert_eq!(
        no.message,
        "nothing was changed: no task with short_id 44; no task with short_id 45; #1, #3: \
         cannot cancel a cancelled task (only triage|backlog|pending|active -> cancelled)"
    );
    let rows = no.data.unwrap()["refused"].clone();
    let named: Vec<_> = rows
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["short_id"].as_i64())
        .collect();
    assert_eq!(named, [None, None, Some(1), Some(3)]);
    assert_eq!(statuses(&e, &[tasks[1]]), ["pending"]);
}

fn named(no: &tasqx_core::ApiError) -> Vec<i64> {
    let rows = no.data.as_ref().unwrap()["refused"].as_array().unwrap();
    rows.iter().filter_map(|r| r["short_id"].as_i64()).collect()
}

/// One that waits on a task that refuses is judged on its own: it could go once
/// that task can. What is wrong with it by itself is still named.
#[test]
fn a_refusal_neither_drags_along_nor_hides_the_ones_after_it() {
    let e = engine();
    let outside = add(&e, "outside");
    let first = add_with(&e, "first", json!({ "tags": ["x"] }));
    let waits = |on: Value| json!({ "depends_on": on, "tags": ["x"] });
    let fine = add_with(&e, "fine", waits(json!([first])));
    let blocked = add_with(&e, "blocked", waits(json!([first, outside])));
    let tasks = [first, fine, blocked];
    ok(&e, "task.claim", json!({ "ref": first, "actor": "codex" }));
    let done = change("task.done", json!({}));
    let no = refused(&e, bulk(&tasks, json!([done])));
    assert_eq!(named(&no), [first, blocked], "{}", no.message);

    // Now the first is finished, and refuses after that.
    ok(
        &e,
        "task.release",
        json!({ "ref": first, "actor": "codex" }),
    );
    ok(&e, "tag.remove", json!({ "ref": first, "tags": ["x"] }));
    let before = whole(&e);
    let untag = change("tag.remove", json!({ "tags": ["x"] }));
    let no = refused(&e, bulk(&tasks, json!([done, untag])));
    assert_eq!(named(&no), [first, blocked], "{}", no.message);
    assert_eq!(whole(&e), before);
}

#[test]
fn a_long_refusal_is_cut_in_the_message_and_whole_in_the_data() {
    let e = engine();
    let tasks: Vec<_> = (0..15).map(|i| add(&e, &format!("t{i}"))).collect();
    let set = json!({ "set": { "project": "none" } });
    let no = refused(&e, bulk(&tasks, json!([change("task.modify", set)])));
    assert!(no.message.contains("#10 and 5 more: "), "{}", no.message);
    assert_eq!(no.data.unwrap()["refused"].as_array().unwrap().len(), 15);
}

/// Whatever order they are given in, and with a repeating task among them.
#[test]
fn a_task_and_what_it_waits_on_are_finished_together_and_come_back_together() {
    let e = engine();
    let weekly = json!({ "due": "2027-01-05", "recurrence": "every week" });
    let first = add_with(&e, "first", weekly);
    let then = add_with(&e, "then", json!({ "depends_on": [first] }));
    let last = add_with(&e, "last", json!({ "depends_on": [then] }));
    let tasks = [last, then, first];
    let before = ok(&e, "task.list", json!({}));

    ok(
        &e,
        "task.bulk",
        bulk(&tasks, json!([change("task.done", json!({}))])),
    );
    assert_eq!(statuses(&e, &tasks), ["done"; 3]);
    let open = ok(&e, "task.list", json!({ "filter": "status:pending" }));
    assert_eq!(
        open["tasks"].as_array().unwrap().len(),
        1,
        "the next occurrence"
    );

    ok(&e, "event.revert", json!({}));
    assert_eq!(statuses(&e, &tasks), ["pending"; 3]);
    let after = ok(&e, "task.list", json!({}));
    assert_eq!(
        after["total"], before["total"],
        "the next occurrence went along"
    );
    let waits = task(&e, last)["blocked"].clone();
    assert_eq!(waits, true);
}

#[test]
fn a_task_named_twice_is_changed_once() {
    let e = engine();
    let a = add(&e, "a");
    let done = json!([change("task.done", json!({}))]);
    let answer = ok(&e, "task.bulk", bulk(&[a, a], done));
    assert_eq!(answer["count"], 1);
}

#[test]
fn each_task_has_a_revision_of_its_own() {
    let e = engine();
    let (a, b) = (add(&e, "a"), add(&e, "b"));
    ok(&e, "tag.add", json!({ "ref": b, "tags": ["x"] }));
    let ask = |rev: i64| {
        json!({
            "tasks": [{ "ref": a, "expected_rev": 1 }, { "ref": b, "expected_rev": rev }],
            "changes": [change("tag.add", json!({ "tags": ["y"] }))],
        })
    };
    let no = refused(&e, ask(1));
    assert!(
        no.message
            .contains("#2: expected_rev 1 but task is at rev 2"),
        "{}",
        no.message
    );
    assert_eq!(task(&e, a)["tags"], json!([]));
    ok(&e, "task.bulk", ask(2));
}

#[test]
fn a_claim_holds_for_the_whole_call_until_it_is_forced() {
    let e = engine();
    let tasks = [add(&e, "a"), add(&e, "b")];
    ok(
        &e,
        "task.claim",
        json!({ "ref": tasks[1], "actor": "codex" }),
    );
    let ask = |force: bool| {
        let params = json!({ "force_claim": force });
        bulk(&tasks, json!([change("task.done", params)]))
    };
    let no = refused(&e, ask(false));
    assert!(no.message.contains("codex"), "{}", no.message);
    assert_eq!(statuses(&e, &tasks), ["pending"; 2]);
    ok(&e, "task.bulk", ask(true));
    assert_eq!(statuses(&e, &tasks), ["done"; 2]);
}

#[test]
fn a_call_that_no_task_can_take_is_refused_before_the_lock() {
    let e = engine();
    let (a, b) = (add(&e, "a"), add(&e, "b"));
    let one = |method: &str, params: Value| bulk(&[a, b], json!([change(method, params)]));
    let cases = [
        (
            bulk(&[], json!([change("task.done", json!({}))])),
            "at least one",
        ),
        (bulk(&[a], json!([])), "at least one"),
        (one("task.start", json!({})), "cannot run on several tasks"),
        (
            one("task.done", json!({ "total_tokens": 5 })),
            "unknown key `total_tokens`",
        ),
        (
            one("task.done", json!({ "annotation": "x" })),
            "unknown key `annotation`",
        ),
        (one("task.cancel", json!({ "ref": 1 })), "unknown key `ref`"),
        (
            one("task.modify", json!({ "set": { "title": "x" } })),
            "same title",
        ),
        (
            one("task.modify", json!({ "set": {} })),
            "at least one field",
        ),
        (one("tag.add", json!({ "tags": [] })), "non-empty `tags`"),
        (one("tag.remove", json!([])), "must be an object"),
        (
            json!({ "tasks": [a], "changes": [change("task.done", json!({}))] }),
            "must be an object",
        ),
    ];
    for (ask, says) in cases {
        let no = refused(&e, ask);
        assert_eq!(no.code, ErrorCode::BadRequest, "{}", no.message);
        assert!(no.message.contains(says), "{} lacks {says}", no.message);
    }
}

#[test]
fn one_task_can_get_a_title() {
    let e = engine();
    let a = add(&e, "a");
    let title = json!([change("task.modify", json!({ "set": { "title": "new" } }))]);
    let answer = ok(&e, "task.bulk", bulk(&[a], title));
    assert_eq!(answer["tasks"][0]["title"], "new");
}

#[test]
fn an_id_that_reads_as_a_number_is_not_taken_for_another_task() {
    let from = engine();
    let (a, b) = (add(&from, "a"), add(&from, "b"));
    let mut doc = ok(&from, "store.export", json!({}));
    let id = doc["tasks"][0]["id"].as_str().unwrap().to_string();
    assert_eq!(doc["tasks"][0]["short_id"], a);
    let text = doc.to_string().replace(&id, &b.to_string());
    doc = serde_json::from_str(&text).unwrap();
    let e = engine();
    ok(&e, "store.import", doc);

    let changes = json!([
        change("task.modify", json!({ "set": { "priority": "H" } })),
        change("tag.add", json!({ "tags": ["x", "y"] })),
        change("tag.remove", json!({ "tags": ["y"] })),
        change("task.done", json!({})),
    ]);
    ok(&e, "task.bulk", bulk(&[a], changes));
    assert_eq!(statuses(&e, &[a, b]), ["done", "pending"]);
    assert_eq!(task(&e, a)["tags"], json!(["x"]));
    assert_eq!(task(&e, b)["_rev"], 1);
}

#[test]
fn one_task_named_in_two_ways_is_one_task() {
    let e = engine();
    let a = add(&e, "a");
    let id = task(&e, a)["id"].clone();
    let ask = json!({
        "tasks": [{ "ref": a }, { "ref": a.to_string() }, { "ref": id }],
        "changes": [change("task.modify", json!({ "set": { "title": "new" } }))],
    });
    let answer = ok(&e, "task.bulk", ask);
    assert_eq!(answer["count"], 1);
    assert_eq!(task(&e, a)["title"], "new");
}

#[test]
fn every_revision_given_for_a_task_counts_and_a_stale_one_names_it_once() {
    let e = engine();
    let (a, b) = (add(&e, "a"), add(&e, "b"));
    ok(&e, "task.cancel", json!({ "ref": a }));
    ok(
        &e,
        "dependency.add",
        json!({ "ref": b, "depends_on": add(&e, "c") }),
    );
    let twice = |revs: [i64; 2]| {
        json!({
            "tasks": [
                { "ref": a, "expected_rev": revs[0] },
                { "ref": a.to_string(), "expected_rev": revs[1] },
                { "ref": b },
            ],
            "changes": [change("task.done", json!({}))],
        })
    };
    let now = task(&e, a)["_rev"].as_i64().unwrap();
    for revs in [[now, 7], [7, now], [7, 8]] {
        let no = refused(&e, twice(revs));
        assert_eq!(named(&no), [a, b], "{revs:?}: {}", no.message);
        let why = no.data.as_ref().unwrap()["refused"][0]["message"].to_string();
        assert!(why.contains("expected_rev"), "{why}");
    }
}

#[test]
fn a_task_that_waits_on_a_stale_one_is_not_named_for_it() {
    let e = engine();
    let (a, b) = (add(&e, "a"), add(&e, "b"));
    ok(&e, "dependency.add", json!({ "ref": b, "depends_on": a }));
    let ask = json!({
        "tasks": [{ "ref": b }, { "ref": a, "expected_rev": 7 }],
        "changes": [change("task.done", json!({}))],
    });
    assert_eq!(named(&refused(&e, ask)), [a]);
}

#[test]
fn a_ref_that_names_no_task_is_said_once() {
    let e = engine();
    let no = refused(&e, bulk(&[9, 9], json!([change("task.cancel", json!({}))])));
    assert_eq!(no.data.unwrap()["refused"].as_array().unwrap().len(), 1);
}
