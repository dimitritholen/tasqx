//! Every write that changes memory leaves the copy and the index right.

use rusqlite::params;
use serde_json::json;

use super::super::rank::{Kind, SemanticFilter};
use super::fixtures::{
    add_doc, add_note, add_task, everything, finds, found, id, moved, note_id, rows, Scratch,
    GIRAFFE, ORCHARD, VOLCANO,
};
use crate::embed::MODEL_ID;
use crate::engine::undo::revert;
use crate::Engine;

/// Two engines on one file: each sees the other's commits (`data_version`)
/// and its own (`total_changes`) on the next search after a warm one.
#[test]
fn the_cache_follows_other_connections_and_its_own_writes() {
    let s = Scratch::new("cache");
    let a = Engine::open(&s.db()).unwrap();
    let b = Engine::open(&s.db()).unwrap();
    let first = add_doc(&a, "Wildlife", GIRAFFE);
    assert!(found(&a, GIRAFFE, Kind::Doc, &first), "warm");

    let second = add_doc(&b, "Geology", VOLCANO);
    assert!(
        found(&a, VOLCANO, Kind::Doc, &second),
        "another connection's add"
    );

    // B embeds the edit itself this time, so A only reloads.
    b.memory_update(&json!({ "id": first, "body": ORCHARD }))
        .unwrap();
    assert!(found(&b, ORCHARD, Kind::Doc, &first));
    moved(&a, Kind::Doc, &first, GIRAFFE, ORCHARD);

    // A's own write, which A's data_version does not see.
    a.memory_remove(&json!({ "id": second })).unwrap();
    assert!(!found(&a, VOLCANO, Kind::Doc, &second), "own remove");
    let third = add_doc(&a, "Wildlife", GIRAFFE);
    assert!(found(&a, GIRAFFE, Kind::Doc, &third), "own add");

    // And B, warm since before those, sees A's.
    assert!(!found(&b, VOLCANO, Kind::Doc, &second));
    assert!(found(&b, GIRAFFE, Kind::Doc, &third));
}

/// The copy is keyed on memory's generation, so writes a semantic list
/// cannot see — a timer, a tag, a task's title, a token count — leave it
/// warm, and a task's project, which scopes its notes, does not.
#[test]
fn the_cache_survives_writes_memory_cannot_see() {
    let e = Engine::open_in_memory().unwrap();
    e.project_create(&json!({ "name": "zoo" })).unwrap();
    e.project_create(&json!({ "name": "farm" })).unwrap();
    let task = id(&e
        .task_add(&json!({ "title": "t", "project": "zoo" }))
        .unwrap());
    let note = add_note(&e, &task, GIRAFFE);
    let zoo = SemanticFilter {
        project: Some("zoo"),
        ..everything()
    };
    let in_zoo = |e: &Engine| {
        e.semantic_candidates(GIRAFFE, &zoo)
            .hits
            .iter()
            .any(|h| h.owner_id == note)
    };
    assert!(in_zoo(&e));
    let loads = e.vectors.borrow().loads;

    e.task_add(&json!({ "title": "another" })).unwrap();
    e.task_start(&json!({ "ref": task })).unwrap();
    e.task_stop(&json!({ "ref": task })).unwrap();
    e.tag_add(&json!({ "ref": task, "tags": ["x"] })).unwrap();
    e.task_modify(&json!({ "ref": task, "set": { "title": "renamed" } }))
        .unwrap();
    e.token_add(&json!({
        "ref": task, "tool": "claude_code", "source": "self-report", "input_tokens": 5,
        "confidence": "medium"
    }))
    .unwrap();
    assert!(in_zoo(&e));
    assert_eq!(e.vectors.borrow().loads, loads, "no reload");

    e.task_modify(&json!({ "ref": task, "set": { "project": "farm" } }))
        .unwrap();
    assert!(!in_zoo(&e), "the note follows its task's project");
    assert_eq!(e.vectors.borrow().loads, loads + 1);
}

#[test]
fn memory_add_update_and_remove_leave_the_index_right() {
    let e = Engine::open_in_memory().unwrap();
    let doc = add_doc(&e, "Notes", GIRAFFE);
    assert!(found(&e, GIRAFFE, Kind::Doc, &doc));
    e.memory_update(&json!({ "id": doc, "body": VOLCANO }))
        .unwrap();
    moved(&e, Kind::Doc, &doc, GIRAFFE, VOLCANO);
    // A title-only edit re-embeds too: every chunk carries the title.
    e.memory_update(&json!({ "id": doc, "title": ORCHARD }))
        .unwrap();
    assert_eq!(
        rows(&e.conn, &doc),
        0,
        "the title is embedded text, so its change drops the vectors"
    );
    finds(&e, VOLCANO);
    assert!(
        rows(&e.conn, &doc) >= 1,
        "and the next search embeds it again"
    );
    e.memory_remove(&json!({ "id": doc })).unwrap();
    assert!(finds(&e, VOLCANO).is_empty());
    assert_eq!(rows(&e.conn, &doc), 0);
}

#[test]
fn an_update_that_changes_nothing_embedded_keeps_the_vectors() {
    let e = Engine::open_in_memory().unwrap();
    e.project_create(&json!({ "name": "zoo" })).unwrap();
    let doc = add_doc(&e, "Notes", GIRAFFE);
    finds(&e, GIRAFFE);
    let before = rows(&e.conn, &doc);
    e.memory_update(&json!({ "id": doc, "project": "zoo", "standing": true }))
        .unwrap();
    assert_eq!(
        rows(&e.conn, &doc),
        before,
        "project and standing are not text"
    );

    let import = || {
        id(&e
            .memory_import(&json!({ "docs": [{
                "title": "n.md", "body": VOLCANO, "source": "docs/n.md"
            }]}))
            .unwrap()["docs"][0])
    };
    let imported = import();
    finds(&e, VOLCANO);
    let before = rows(&e.conn, &imported);
    assert!(before >= 1);
    assert_eq!(import(), imported);
    assert_eq!(
        rows(&e.conn, &imported),
        before,
        "an identical re-import keeps them"
    );
}

#[test]
fn memory_import_and_refresh_leave_the_index_right() {
    let s = Scratch::new("import");
    let e = Engine::open_in_memory().unwrap();
    let path = s.0.join("a.md");
    let import = |text: &str| -> String {
        std::fs::write(&path, text).unwrap();
        let meta = std::fs::metadata(&path).unwrap();
        id(&e
            .memory_import(&json!({ "docs": [{
                "title": "a.md",
                "body": text,
                "source": "docs/a.md",
                "origin_path": path.to_string_lossy(),
                "origin_mtime": crate::memory_doc::unix_seconds(&meta).unwrap(),
                "origin_size": meta.len(),
            }]}))
            .unwrap()["docs"][0])
    };
    let doc = import(GIRAFFE);
    assert!(found(&e, GIRAFFE, Kind::Doc, &doc));
    assert_eq!(import(VOLCANO), doc, "a re-import is the same doc");
    moved(&e, Kind::Doc, &doc, GIRAFFE, VOLCANO);

    // The file changes under the store; refresh re-reads it. A longer text
    // so the size differs whatever the mtime's resolution.
    let longer = format!("{ORCHARD} {ORCHARD}");
    std::fs::write(&path, &longer).unwrap();
    let out = e.memory_refresh(&json!({})).unwrap();
    assert_eq!(out["refreshed"].as_array().map(Vec::len), Some(1), "{out}");
    moved(&e, Kind::Doc, &doc, VOLCANO, &longer);
}

#[test]
fn annotation_add_update_and_remove_leave_the_index_right() {
    let e = Engine::open_in_memory().unwrap();
    let task = add_task(&e, "t");
    let note = add_note(&e, &task, GIRAFFE);
    assert!(found(&e, GIRAFFE, Kind::Annotation, &note));
    e.annotation_update(&json!({ "ref": task, "annotation_id": note, "body": VOLCANO }))
        .unwrap();
    moved(&e, Kind::Annotation, &note, GIRAFFE, VOLCANO);
    e.annotation_remove(&json!({ "ref": task, "annotation_id": note }))
        .unwrap();
    assert!(!found(&e, VOLCANO, Kind::Annotation, &note));
    assert_eq!(rows(&e.conn, &note), 0);
}

#[test]
fn undoing_a_note_operation_leaves_the_index_right() {
    let e = Engine::open_in_memory().unwrap();
    let task = add_task(&e, "t");
    let note = add_note(&e, &task, GIRAFFE);

    e.annotation_update(&json!({ "ref": task, "annotation_id": note, "body": VOLCANO }))
        .unwrap();
    assert!(found(&e, VOLCANO, Kind::Annotation, &note));
    revert(&e, &json!({})).expect("undo the update");
    moved(&e, Kind::Annotation, &note, VOLCANO, GIRAFFE);

    // `annotation.remove` is not undoable (D113): nothing to restore.
    let second = add_note(&e, &task, ORCHARD);
    assert!(found(&e, ORCHARD, Kind::Annotation, &second));
    revert(&e, &json!({})).expect("undo the add");
    assert!(!found(&e, ORCHARD, Kind::Annotation, &second), "gone again");
}

/// `store.import` replaces a task's notes by deleting and re-inserting them
/// and updates a doc in place; both modes leave the index right.
///
/// A merge takes the payload's note only when its task's `modified` is the
/// later one (D185), and the wall clock can step backwards between the first
/// import and the edit (a VM's time sync does), stamping the edit earlier:
/// the merge then rightly keeps the stored text. The payload says it is the
/// later copy outright rather than trusting the clock to agree.
#[test]
fn store_import_leaves_the_index_right_in_both_modes() {
    for merge in [false, true] {
        let from = Engine::open_in_memory().unwrap();
        let task = add_task(&from, "t");
        let note = add_note(&from, &task, GIRAFFE);
        let doc = add_doc(&from, "Notes", GIRAFFE);
        let into = Engine::open_in_memory().unwrap();
        into.store_import(&from.store_export(&json!({})).unwrap())
            .unwrap();
        assert!(
            found(&into, GIRAFFE, Kind::Annotation, &note),
            "merge={merge}"
        );
        assert!(found(&into, GIRAFFE, Kind::Doc, &doc), "merge={merge}");

        from.annotation_update(&json!({ "ref": task, "annotation_id": note, "body": VOLCANO }))
            .unwrap();
        from.memory_update(&json!({ "id": doc, "body": VOLCANO }))
            .unwrap();
        let fresh_task = add_task(&from, "u");
        let fresh_note = add_note(&from, &fresh_task, ORCHARD);
        let mut export = from.store_export(&json!({})).unwrap();
        export["merge"] = json!(merge);
        let held = into.task_get(&json!({ "ref": task })).unwrap()["modified"]
            .as_str()
            .and_then(crate::datetime::parse_ts)
            .expect("the stored task's modified");
        let later = held + jiff::SignedDuration::from_secs(1);
        export["tasks"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|t| t["id"] == json!(task))
            .expect("the task is exported")["modified"] = json!(later.to_string());
        into.store_import(&export).unwrap();

        moved(&into, Kind::Annotation, &note, GIRAFFE, VOLCANO);
        moved(&into, Kind::Doc, &doc, GIRAFFE, VOLCANO);
        assert!(
            found(&into, ORCHARD, Kind::Annotation, &fresh_note),
            "merge={merge}"
        );
    }
}

/// D191's fold rekeys the dropped copy's notes onto the survivor: the old
/// id's vectors go with the old id, and the note is found under its new one.
///
/// The survivor is the older id, and an id is a clock read that a wall clock
/// stepping backwards can mint out of order, so the two stores take their
/// roles from the ids they minted rather than from which spawned first.
#[test]
fn the_recurrence_fold_s_rekey_leaves_the_index_right() {
    let one = Engine::open_in_memory().unwrap();
    let r = id(&one
        .task_add(&json!({
            "title": "R", "recurrence": "every 3 days", "due": "2026-09-25T00:00:00Z"
        }))
        .unwrap());
    let two = Engine::open_in_memory().unwrap();
    two.store_import(&one.store_export(&json!({})).unwrap())
        .unwrap();
    two.task_done(&json!({ "ref": r })).unwrap();
    one.task_done(&json!({ "ref": r })).unwrap();
    let spawned = |e: &Engine| -> String {
        e.store_export(&json!({})).unwrap()["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["spawned_from"] == json!(r))
            .map(id)
            .unwrap()
    };
    // A holds the older copy, which survives; B's is folded into it.
    let (a, b) = if spawned(&two) < spawned(&one) {
        (&two, &one)
    } else {
        (&one, &two)
    };
    let dropped = spawned(b);
    let old_note = add_note(b, &dropped, GIRAFFE);
    assert!(found(b, GIRAFFE, Kind::Annotation, &old_note));
    let kept = spawned(a);
    assert!(kept < dropped, "precondition: A's copy survives");
    let mut export = b.store_export(&json!({})).unwrap();
    export["merge"] = json!(true);
    let out = a.store_import(&export).unwrap();
    assert_eq!(
        out["deduplicated"].as_array().map(Vec::len),
        Some(1),
        "{out}"
    );

    let survivor = a.task_get(&json!({ "ref": kept })).unwrap();
    let new_note = note_id(&survivor, GIRAFFE);
    assert_ne!(new_note, old_note, "the fold rekeyed it");
    assert_eq!(finds(a, GIRAFFE), [(Kind::Annotation, new_note)]);
    assert_eq!(rows(&a.conn, &old_note), 0);
}

/// The rekey itself, on rows the index already holds: an `UPDATE` of the
/// id drops the old id's vectors, and the next search embeds the new id.
#[test]
fn a_rekeyed_note_is_found_under_its_new_id_only() {
    let e = Engine::open_in_memory().unwrap();
    let task = add_task(&e, "t");
    let old = add_note(&e, &task, GIRAFFE);
    assert!(found(&e, GIRAFFE, Kind::Annotation, &old));
    let new = crate::clock::uuid_v7().to_string();
    e.conn
        .execute(
            "UPDATE annotations SET id = ?1 WHERE id = ?2",
            params![new, old],
        )
        .unwrap();
    assert_eq!(finds(&e, GIRAFFE), [(Kind::Annotation, new)]);
    assert_eq!(rows(&e.conn, &old), 0);
}

/// A recurrence spawn copies the oldest live note onto the next occurrence
/// as a new row: the copy is found under its own id.
#[test]
fn a_recurrence_spawn_s_copied_note_is_found() {
    let e = Engine::open_in_memory().unwrap();
    let r = id(&e
        .task_add(&json!({
            "title": "R", "recurrence": "every 3 days", "due": "2026-09-25T00:00:00Z"
        }))
        .unwrap());
    let original = add_note(&e, &r, GIRAFFE);
    assert_eq!(finds(&e, GIRAFFE), [(Kind::Annotation, original.clone())]);
    let done = e.task_done(&json!({ "ref": r })).unwrap();
    let next = done["spawned"]["id"]
        .as_str()
        .map(str::to_string)
        .unwrap_or_else(|| {
            e.store_export(&json!({})).unwrap()["tasks"]
                .as_array()
                .unwrap()
                .iter()
                .find(|t| t["spawned_from"] == json!(r))
                .map(id)
                .unwrap()
        });
    let copy = note_id(&e.task_get(&json!({ "ref": next })).unwrap(), GIRAFFE);
    let hits = finds(&e, GIRAFFE);
    assert!(hits.contains(&(Kind::Annotation, original)), "{hits:?}");
    assert!(hits.contains(&(Kind::Annotation, copy)), "{hits:?}");
}

#[test]
fn store_export_carries_no_vectors() {
    let e = Engine::open_in_memory().unwrap();
    add_doc(&e, "Wildlife", GIRAFFE);
    let task = add_task(&e, "t");
    add_note(&e, &task, VOLCANO);
    finds(&e, GIRAFFE);
    let export = e.store_export(&json!({})).unwrap();
    let text = export.to_string();
    assert!(
        !text.contains("memory_vectors") && !text.contains(MODEL_ID),
        "{text}"
    );
    for (key, _) in export.as_object().unwrap() {
        assert!(!key.contains("vector"), "{key}");
    }
    // And an import of it builds the vectors afresh.
    let into = Engine::open_in_memory().unwrap();
    into.store_import(&export).unwrap();
    assert!(!finds(&into, GIRAFFE).is_empty());
}
