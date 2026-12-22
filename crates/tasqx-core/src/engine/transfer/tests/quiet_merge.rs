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
    assert_eq!(first["events_logged"], json!(5), "{first}");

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
