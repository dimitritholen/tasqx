//! `task.next`: the work to resume.

use super::*;

/// #30: a removed note keeps its row with an empty body (D113), so a
/// resume that picked "the newest row" showed `body: ""` and hid the
/// note an agent actually left last. It must pick the newest LIVE note,
/// and a task whose only note is removed has nothing to resume from.
#[test]
fn resume_shows_the_newest_live_note_never_a_removed_one() {
    let e = Engine::open_in_memory().unwrap();
    e.task_add(&json!({ "title": "kept" })).unwrap();
    e.task_add(&json!({ "title": "emptied" })).unwrap();
    e.annotation_add(&json!({ "ref": 1, "body": "the live one" }))
        .unwrap();
    let gone = e
        .annotation_add(&json!({ "ref": 1, "body": "taken back" }))
        .unwrap();
    let only = e
        .annotation_add(&json!({ "ref": 2, "body": "also taken back" }))
        .unwrap();
    for (task, note) in [(1, &gone), (2, &only)] {
        e.annotation_remove(&json!({ "ref": task, "annotation_id": note["annotation"]["id"] }))
            .unwrap();
    }

    let out = e.task_next(&json!({ "resume": true })).unwrap();
    let recent = out["recent"].as_array().unwrap();
    let notes: Vec<(i64, &str)> = recent
        .iter()
        .map(|t| {
            (
                t["short_id"].as_i64().unwrap(),
                t["note"]["body"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        notes,
        [(1, "the live one")],
        "the previous live note, and no row for a task with none left: {out}"
    );
}
