//! Whether a project is archived, after a merge of two stores that both have it
//! (D372).

use super::*;

/// Two stores with the live projects `work`, the default, and `side`.
fn two_stores() -> (Engine, Engine) {
    let a = Engine::open_in_memory().unwrap();
    for name in ["work", "side"] {
        a.project_create(&json!({ "name": name })).unwrap();
    }
    let b = Engine::open_in_memory().unwrap();
    merge_into(&b, &a);
    tick(&[&a, &b]);
    (a, b)
}

fn archive(e: &Engine, name: &str) {
    e.project_archive(&json!({ "name": name })).unwrap();
}

fn unarchive(e: &Engine, name: &str) {
    e.project_unarchive(&json!({ "name": name })).unwrap();
}

fn is_archived(e: &Engine, name: &str) -> bool {
    let all = e
        .project_list(&json!({ "include_archived": true }))
        .unwrap();
    let all = all["projects"].as_array().unwrap();
    let row = all.iter().find(|p| p["name"] == name).expect("the project");
    row["archived"] == true
}

/// Merge until both have seen the other, as two computers that sync do, and
/// check that a further round changes and logs nothing.
fn settle(a: &Engine, b: &Engine) {
    merge_into(a, b);
    merge_into(b, a);
    for (into, from) in [(a, b), (b, a)] {
        let again = merge_into(into, from);
        assert_eq!(again["events_logged"], json!(0), "at rest: {again}");
        assert_eq!(again["events_imported"], json!(0), "at rest: {again}");
    }
}

#[test]
fn an_archive_here_outlives_an_older_copy_and_travels() {
    let (a, b) = two_stores();
    archive(&a, "side");
    settle(&a, &b);
    assert!(is_archived(&a, "side") && is_archived(&b, "side"));

    tick(&[&a, &b]);
    unarchive(&b, "side");
    settle(&b, &a);
    assert!(!is_archived(&a, "side") && !is_archived(&b, "side"));
}

#[test]
fn the_later_of_two_changes_wins_in_both_directions() {
    for b_syncs_first in [false, true] {
        let (a, b) = two_stores();
        archive(&a, "side");
        tick(&[&a, &b]);
        archive(&b, "side");
        tick(&[&a, &b]);
        unarchive(&b, "side");
        let (first, second) = if b_syncs_first { (&b, &a) } else { (&a, &b) };
        settle(first, second);
        assert!(!is_archived(&a, "side") && !is_archived(&b, "side"));
    }
}

/// The id breaks the tie, the same way whichever store reads the two logs.
#[test]
fn two_changes_at_one_instant_end_the_same_everywhere() {
    let ends: Vec<bool> = [false, true]
        .into_iter()
        .map(|swap| {
            let event = |n: u8, op: &str| {
                json!({
                    "id": format!("01900000-0000-7000-8000-00000000000{n}"),
                    "entity": "project", "entity_id": "p", "op": op,
                    "payload": { "name": "side" }, "ts": "2026-12-23T10:00:00Z",
                })
            };
            let doc = |archived: bool, event: Value| {
                json!({
                    "tasks": [], "merge": true, "events": [event],
                    "projects": [{ "id": "p", "name": "side", "archived": archived }],
                })
            };
            let mut docs = [
                doc(true, event(1, "archive")),
                doc(false, event(2, "unarchive")),
            ];
            if swap {
                docs.reverse();
            }
            let e = Engine::open_in_memory().unwrap();
            for doc in &docs {
                e.store_import(doc).unwrap();
            }
            is_archived(&e, "side")
        })
        .collect();
    assert_eq!(ends, [false, false]);
}

/// An older store or a document made by hand (D37).
#[test]
fn without_an_archive_in_either_log_the_document_says_it() {
    let (a, _) = two_stores();
    let mut doc = json!({
        "tasks": [], "merge": true, "projects": [{ "name": "side", "archived": true }],
    });
    a.store_import(&doc).unwrap();
    assert!(is_archived(&a, "side"));
    doc["projects"][0]["archived"] = json!(false);
    a.store_import(&doc).unwrap();
    assert!(!is_archived(&a, "side"));

    archive(&a, "side");
    a.store_import(&doc).unwrap();
    assert!(is_archived(&a, "side"), "a document without a history");
}

#[test]
fn a_restore_still_takes_the_flag_of_the_document() {
    let (a, _) = two_stores();
    let before = a.store_export(&json!({})).unwrap();
    archive(&a, "side");
    a.store_import(&before).unwrap();
    assert!(!is_archived(&a, "side"));
}

/// D22: `work` is the default of both. The archive clears it on the other
/// store too, and the copy that still names it is no reason to refuse.
#[test]
fn an_archived_default_is_cleared_on_the_other_store() {
    let (a, b) = two_stores();
    archive(&a, "work");
    merge_into(&a, &b);
    assert_eq!(a.default_project().unwrap(), None);
    merge_into(&b, &a);
    assert_eq!(b.default_project().unwrap(), None);
    settle(&a, &b);
    assert!(is_archived(&a, "work") && is_archived(&b, "work"));
}

/// 0.18.0 exports a default that a merge has just archived.
#[test]
fn a_merge_skips_a_default_that_its_own_document_archives() {
    let mut doc = json!({
        "tasks": [], "default_project": "old",
        "projects": [{ "name": "old", "archived": true }],
    });
    let e = Engine::open_in_memory().unwrap();
    let refused = e.store_import(&doc).expect_err("a restore refuses it");
    assert!(refused.message.contains("cannot be the default"));
    doc["merge"] = json!(true);
    let merged = e.store_import(&doc).unwrap();
    assert_eq!(merged["default_project"], Value::Null, "{merged}");
    assert_eq!(e.default_project().unwrap(), None);
}

/// `use` and `create` are only possible on a project that is open.
#[test]
fn a_project_chosen_or_made_there_after_the_archive_is_open() {
    let (a, b) = two_stores();
    archive(&a, "side");
    tick(&[&a, &b]);
    b.project_use(&json!({ "name": "side" })).unwrap();
    settle(&a, &b);
    assert!(!is_archived(&a, "side") && !is_archived(&b, "side"));
    assert_eq!(b.default_project().unwrap().as_deref(), Some("side"));

    let (a, _) = two_stores();
    archive(&a, "side");
    tick(&[&a]);
    let b = Engine::open_in_memory().unwrap();
    b.project_create(&json!({ "name": "side" })).unwrap();
    settle(&b, &a);
    assert!(!is_archived(&a, "side") && !is_archived(&b, "side"));
}

#[test]
fn an_archive_stands_while_the_other_store_adds_tasks_to_the_project() {
    let (a, b) = two_stores();
    archive(&a, "side");
    tick(&[&a, &b]);
    b.task_add(&json!({ "title": "Late", "project": "side" }))
        .unwrap();
    settle(&a, &b);
    for e in [&a, &b] {
        assert!(is_archived(e, "side"));
        assert_eq!(exported_task_count(e), 1);
    }
}

/// 0.18.0 takes the flag of the copy it pulls and keeps its own event: the
/// document then says one thing and its log another.
#[test]
fn the_log_wins_over_the_flag_that_an_older_tasqx_wrote() {
    let (a, b) = two_stores();
    archive(&b, "side");
    let mut doc = b.store_export(&json!({})).unwrap();
    for project in doc["projects"].as_array_mut().unwrap() {
        project["archived"] = json!(false);
    }
    doc["merge"] = json!(true);
    a.store_import(&doc).unwrap();
    assert!(is_archived(&a, "side"));

    let new = Engine::open_in_memory().unwrap();
    new.store_import(&doc).unwrap();
    assert!(is_archived(&new, "side"), "a store that had none of it");
}
