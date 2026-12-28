//! `task.done`: the next instance and the tasks it releases.

use super::test_fixtures::seeded;
use super::*;

/// A recurring task with neither `due` nor `scheduled` used to anchor its
/// spawn on the raw completion `Timestamp` — nanosecond precision, drifting
/// a little further every cycle, and truncated unreadably in the DUE
/// column (audit #231.2: `2026-09-12T10:43:05.798165338Z`). Every other
/// date the store produces is a clean midnight or clock minute; the spawn
/// must land on the same kind of boundary — midnight UTC of the completion
/// day, advanced by the rule — not on whatever instant `task.done` happened
/// to run at.
#[test]
fn recurrence_with_no_due_spawns_on_a_clean_date_boundary() {
    let e = Engine::open_in_memory().unwrap();
    e.task_add(&json!({ "title": "rec", "recurrence": "every 3 days" }))
        .unwrap();
    let done = e.task_done(&json!({ "ref": 1 })).unwrap();
    let due = done["spawned"]["due"]
        .as_str()
        .expect("the spawn must carry a due");
    assert!(
        due.ends_with("T00:00:00Z"),
        "spawned due is not a clean midnight boundary: {due}"
    );
}

/// Finding #628 (D170): completing a recurring task spawned the next
/// occurrence with FIELDS only — ledger #604 -> #625 lost its description
/// and would have lost its acceptance criteria. The spawn carries the
/// predecessor's oldest note verbatim, every check reset to open with no
/// evidence, and `spawned_from`; its brief quotes what was delivered last
/// time.
#[test]
fn a_recurrence_spawn_carries_the_description_the_checks_and_its_predecessor() {
    let e = Engine::open_in_memory().unwrap();
    e.task_add(&json!({ "title": "ledger", "recurrence": "every week" }))
        .unwrap();
    e.annotation_add(&json!({ "ref": 1, "body": "Reconcile the ledger.\n\nSee the sheet." }))
        .unwrap();
    e.check_add(&json!({ "ref": 1, "body": "totals match" }))
        .unwrap();
    e.check_add(&json!({ "ref": 1, "body": "sheet archived" }))
        .unwrap();
    e.annotation_add(&json!({ "ref": 1, "body": "Balanced to the cent.\n\nDetail." }))
        .unwrap();
    let first_check = e.task_get(&json!({ "ref": 1 })).unwrap()["checks"][0]["id"].clone();
    let done = e
        .task_done(&json!({
            "ref": 1, "checks_passed": [first_check], "evidence": "sheet v3"
        }))
        .unwrap();
    let spawn = done["spawned"]["short_id"].as_i64().unwrap();

    let got = e.task_get(&json!({ "ref": spawn })).unwrap();
    let prev = e.task_get(&json!({ "ref": 1 })).unwrap();
    let notes = got["annotations"].as_array().unwrap();
    assert_eq!(notes.len(), 1, "only the description is copied: {got}");
    assert_eq!(notes[0]["body"], prev["annotations"][0]["body"]);
    assert_ne!(
        notes[0]["id"], prev["annotations"][0]["id"],
        "a new note, new id"
    );
    let checks = got["checks"].as_array().unwrap();
    assert_eq!(checks.len(), 2, "every check is copied: {got}");
    for (copy, orig) in checks.iter().zip(prev["checks"].as_array().unwrap()) {
        assert_eq!(copy["body"], orig["body"]);
        assert_eq!(copy["state"], "open");
        assert_eq!(copy["evidence"], Value::Null);
        assert_ne!(copy["id"], orig["id"]);
    }
    assert_eq!(
        prev["checks"][0]["evidence"], "sheet v3",
        "the original is untouched"
    );
    assert_eq!(got["spawned_from"], json!(1));
    assert_eq!(
        prev["spawned_from"],
        Value::Null,
        "a first occurrence has none"
    );

    // Written after the completion, so it is not the pinned delivery
    // note (D165) and "Last time" must not quote it.
    e.annotation_add(&json!({ "ref": 1, "body": "an afterthought" }))
        .unwrap();
    let brief = e.task_brief(&json!({ "ref": spawn })).unwrap();
    assert_eq!(brief["last_time"]["short_id"], json!(1));
    assert_eq!(brief["last_time"]["delivered"], "Balanced to the cent.");
    let first = e.task_brief(&json!({ "ref": 1 })).unwrap();
    assert!(
        first.get("last_time").is_none(),
        "only a spawn has a last time"
    );

    // A store.export / store.import round trip keeps the link.
    let doc = e.store_export(&json!({})).unwrap();
    let row = doc["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["short_id"] == json!(spawn))
        .unwrap()
        .clone();
    assert_eq!(row["spawned_from"], prev["id"]);
    let fresh = Engine::open_in_memory().unwrap();
    fresh.store_import(&doc).unwrap();
    assert_eq!(
        fresh.task_get(&json!({ "ref": spawn })).unwrap()["spawned_from"],
        json!(1)
    );
}

/// A storage fault on the `short_id` read must SURFACE, not silently vanish
/// a dependent from the `unblocked` list. The row provably exists — its id
/// came from a JOIN in the same transaction — so the only thing an
/// error-swallowing read can ever swallow is a genuine fault, shipped as a
/// wrong list at `ok: true`. Same ruling as `ensure_tag_link`
/// (storage/tags.rs): `.optional()?`, not `.ok()` — only an absent row is
/// absence.
#[test]
fn compute_unblocked_surfaces_a_storage_fault_instead_of_dropping_the_dependent() {
    let e = seeded();
    // Resolve the blocker through the front door; its response is the
    // healthy-store baseline the fault case is measured against.
    let done = e.task_done(&json!({ "ref": 1 })).unwrap();
    assert_eq!(done["unblocked"], json!([2]));
    let done_id: String = e
        .conn()
        .query_row("SELECT id FROM tasks WHERE short_id = 1", [], |r| r.get(0))
        .unwrap();

    // The injected fault: the one column the guarded read needs goes
    // missing while every other read in the function still works — the
    // dependents JOIN and the blocker COUNT touch t.id and t.status only.
    e.conn()
        .execute_batch("ALTER TABLE tasks RENAME COLUMN short_id TO short_id_gone")
        .unwrap();
    let tx = e.conn().unchecked_transaction().unwrap();
    assert!(
        Engine::compute_unblocked(&tx, &done_id).is_err(),
        "a fault must be an error, not an empty unblocked list"
    );
}

/// `blocked` was derived from the BLOCKER's status alone, so a dependent
/// that closes while its blocker is still open kept reporting
/// `blocked: true` forever — on `task.get` and on every `task.list` row.
/// Reproduces tasqx audit #158.
#[test]
fn completing_a_task_whose_blocker_is_still_open_clears_the_blocked_flag() {
    // D150 refuses this completion without `force`, which is the whole
    // point of that ruling — the state under test here is what the store
    // then says about the closed dependent.
    let e = seeded(); // #1 blocker (pending), #2 depends on #1
    let done = e.task_done(&json!({ "ref": 2, "force": true })).unwrap();
    assert_eq!(done["status"], json!("done"));

    let got = e.task_get(&json!({ "ref": 2 })).unwrap();
    assert_eq!(
        got["blocked"],
        json!(false),
        "a closed task must never report blocked, no matter its blocker's status"
    );

    // The same fact must hold on the bulk read every `list`/`@blocked`
    // filter is built on, not only on the single-task read.
    let listed = e.task_list(&json!({ "sort": ["short_id"] })).unwrap();
    let row2 = listed["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["short_id"] == json!(2))
        .unwrap();
    assert_eq!(row2["blocked"], json!(false));
}

/// How this time went is no description of the next time (D391). An older note
/// is, also when the call that completed the task wrote one too.
#[test]
fn a_spawn_does_not_get_the_delivery_note() {
    for older in [None, Some("What it is.")] {
        let e = Engine::open_in_memory().unwrap();
        e.task_add(&json!({ "title": "ledger", "recurrence": "every week" }))
            .unwrap();
        if let Some(body) = older {
            e.annotation_add(&json!({ "ref": 1, "body": body }))
                .unwrap();
        }
        e.task_done(&json!({ "ref": 1, "annotation": "Balanced." }))
            .unwrap();
        let next = e.task_get(&json!({ "ref": 2 })).unwrap();
        let notes = next["annotations"].as_array().unwrap().iter();
        let bodies: Vec<_> = notes.filter_map(|n| n["body"].as_str()).collect();
        assert_eq!(bodies, Vec::from_iter(older));
    }
}

/// The hints only decorate the answer. One that cannot be read comes after the
/// commit, so the completion stands, for a person and for a merge.
#[test]
fn a_hint_that_fails_takes_no_completion_back() {
    let completions: [fn(&Engine, &str) -> bool; 2] = [
        |e, _| e.task_done(&json!({ "ref": 1 })).is_err(),
        |e, note| {
            e.task_done_merged(&json!({ "ref": 1 }), Some(note))
                .is_err()
        },
    ];
    let statuses = completions.map(|complete| {
        let e = Engine::open_in_memory().unwrap();
        e.task_add(&json!({ "title": "one" })).unwrap();
        let note = json!({ "ref": 1, "body": "delivered" });
        let note = e.annotation_add(&note).unwrap()["annotation"]["id"].clone();
        // Only the hints of a completion without a token count read this table.
        let gone = "ALTER TABLE token_usage RENAME TO gone";
        e.conn.execute_batch(gone).unwrap();
        assert!(complete(&e, note.as_str().unwrap()), "the hint failed");
        let status = "SELECT status FROM tasks WHERE short_id = 1";
        let read = |r: &rusqlite::Row| r.get::<_, String>(0);
        e.conn.query_row(status, [], read).unwrap()
    });
    assert_eq!(statuses, ["done", "done"]);
}
