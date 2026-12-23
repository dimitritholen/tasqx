//! D366: a merge that brings nothing writes nothing about itself. A sync
//! merges a whole store each time, and a daemon can do that all day.

use super::*;

/// How many events `e` holds.
fn log_length(e: &Engine) -> i64 {
    let count = "SELECT COUNT(*) FROM events";
    e.conn.query_row(count, [], |r| r.get(0)).unwrap()
}

fn merge(into: &Engine, from: &Engine) -> Value {
    let mut doc = from.store_export(&json!({})).expect("export");
    doc["merge"] = json!(true);
    into.store_import(&doc).expect("merge")
}

/// A store with one of each thing that a merge can bring.
fn filled() -> Engine {
    let e = Engine::open_in_memory().unwrap();
    e.project_create(&json!({ "name": "home" })).unwrap();
    for title in ["Water", "Feed"] {
        let task = json!({ "title": title, "project": "home" });
        e.task_add(&task).unwrap();
    }
    let doc = json!({ "title": "Doc", "body": "text", "source": "a.md" });
    e.memory_add(&doc).unwrap();
    e.note_add(&json!({ "body": "Milk" })).unwrap();
    e
}

#[test]
fn a_merge_that_brings_nothing_leaves_the_log_alone() {
    let a = filled();
    let b = Engine::open_in_memory().unwrap();
    let first = merge(&b, &a);
    assert_eq!(first["events_logged"], json!(6), "{first}");

    let before = log_length(&b);
    let again = merge(&b, &a);
    assert_eq!(again["events_logged"], json!(0), "{again}");
    assert_eq!(log_length(&b), before);
}

#[test]
fn a_merge_says_what_it_changed_and_no_more() {
    let a = filled();
    let b = Engine::open_in_memory().unwrap();
    merge(&b, &a);
    tick(&[&a, &b]);
    a.annotation_add(&json!({ "ref": 1, "body": "note" }))
        .unwrap();
    let brought = merge(&b, &a);
    assert_eq!(brought["events_logged"], json!(1), "{brought}");
}

/// The same document as a restore still records every row (#1116).
#[test]
fn a_restore_still_logs_each_row() {
    let a = filled();
    let doc = a.store_export(&json!({})).unwrap();
    let restored = a.store_import(&doc).unwrap();
    assert_eq!(restored["events_logged"], json!(5), "{restored}");
}

/// Review round 1: a sync and an open screen know of a write by its event, and
/// a document need not have a history.
#[test]
fn a_link_and_a_default_that_come_without_history_are_logged() {
    let a = filled();
    let b = Engine::open_in_memory().unwrap();
    let mut doc = a.store_export(&json!({})).unwrap();
    doc["merge"] = json!(true);
    doc["default_project"] = Value::Null;
    b.store_import(&doc).unwrap();

    let task = |i: usize| format!("task:{}", doc["tasks"][i]["id"].as_str().unwrap());
    let link = json!({
        "id": "01900000-0000-7000-8000-000000000001",
        "created_at": "2026-12-22T10:00:00Z",
        "from": task(0), "to": task(1), "relation": "references",
    });
    let mut brings = doc.clone();
    brings.as_object_mut().unwrap().remove("events");
    brings["links"] = json!([link]);
    let brought = b.store_import(&brings).unwrap();
    assert_eq!(brought["events_logged"], json!(1), "{brought}");
    let again = b.store_import(&brings).unwrap();
    assert_eq!(again["events_logged"], json!(0), "{again}");
    brings["links"][0]["metadata"] = json!({ "why": "x" });
    let changed = b.store_import(&brings).unwrap();
    assert_eq!(changed["events_logged"], json!(1), "{changed}");

    brings["default_project"] = json!("home");
    let default = b.store_import(&brings).unwrap();
    assert_eq!(default["events_logged"], json!(1), "{default}");
    let again = b.store_import(&brings).unwrap();
    assert_eq!(again["events_logged"], json!(0), "{again}");
}

/// Task #315: a merge moves the project events that an earlier one left under an
/// id which no project here has, and it knows them by their id alone.
#[test]
fn a_project_event_with_the_id_of_another_event_leaves_that_one_alone() {
    let e = filled();
    let events = |e: &Engine, entity: &str| {
        let events = e.store_export(&json!({})).unwrap()["events"].clone();
        let events = events.as_array().unwrap().iter();
        let of = events.filter(|event| event["entity"] == entity);
        of.cloned().collect::<Vec<_>>()
    };
    let tasks = events(&e, "task");
    let mut stray = events(&e, "project")[0].clone();
    stray["id"] = tasks[0]["id"].clone();
    let doc = json!({ "merge": true, "tasks": [], "events": [stray] });
    e.store_import(&doc).unwrap();
    assert_eq!(events(&e, "task"), tasks);

    let project = events(&e, "project")[0].clone();
    let file = "UPDATE events SET entity_id = 'not here' WHERE id = ?1";
    e.conn
        .execute(file, params![project["id"].as_str()])
        .unwrap();
    let doc = json!({ "merge": true, "tasks": [], "events": [project] });
    e.store_import(&doc).unwrap();
    assert_eq!(events(&e, "project"), [project], "it still moves its own");
}
