//! An annotation, a check or a measurement belongs to one task.

use super::*;

/// D185 (task #802): annotation ids are global primary keys, and one
/// annotation belongs to exactly one task. A payload handing another
/// task's note id to a task of its own is refused rather than silently
/// moving the row — the owner would lose a note it still lists, and the
/// search index would follow the thief. Same rule with `merge` and
/// without; this is the plain restore path, and the check twin below is
/// the merge one.
#[test]
fn store_import_refuses_an_annotation_id_that_belongs_to_another_task() {
    let e = Engine::open_in_memory().expect("open");
    let owner = e
        .task_add(&json!({ "title": "owns the note" }))
        .expect("add");
    let note = e
        .annotation_add(&json!({ "ref": owner["short_id"].clone(), "body": "the owner's note" }))
        .expect("note")["annotation"]["id"]
        .as_str()
        .expect("annotation id")
        .to_string();
    let thief = e.task_add(&json!({ "title": "claims it" })).expect("add");

    let document = json!({ "tasks": [{
        "id": thief["id"],
        "short_id": thief["short_id"],
        "title": "claims it",
        "created": "2026-09-16T09:00:00Z",
        "modified": "2026-09-16T09:00:00Z",
        "_rev": 99,
        "annotations": [{ "id": note, "body": "the note, stolen" }],
    }] });
    let err = e
        .store_import(&document)
        .expect_err("one annotation belongs to exactly one task");
    assert_eq!(err.code, ErrorCode::BadRequest, "{}", err.message);
    for named in [note.as_str(), owner["id"].as_str().expect("id")] {
        assert!(
            err.message.contains(named),
            "the refusal must name the note and the task holding it ({named}): {}",
            err.message
        );
    }
    let after = e.store_export(&json!({})).expect("export");
    let held = after["tasks"]
        .as_array()
        .expect("tasks")
        .iter()
        .find(|t| t["id"] == owner["id"])
        .expect("the owner is still here")
        .clone();
    assert_eq!(
        held["annotations"][0]["body"],
        json!("the owner's note"),
        "a refused import moves nothing: {after}"
    );
}

/// The check twin of the annotation refusal above, through the `merge`
/// door: a check id is a global primary key too, and a payload cannot hand
/// one task's criterion — with its state and its evidence — to another.
#[test]
fn store_import_merge_refuses_a_check_id_that_belongs_to_another_task() {
    let e = Engine::open_in_memory().expect("open");
    let owner = e
        .task_add(&json!({ "title": "owns the criterion" }))
        .expect("add");
    let check = e
        .check_add(&json!({ "ref": owner["short_id"].clone(), "body": "the owner's criterion" }))
        .expect("check")["check"]["id"]
        .as_str()
        .expect("check id")
        .to_string();
    let thief = e.task_add(&json!({ "title": "claims it" })).expect("add");

    let document = json!({ "merge": true, "tasks": [{
        "id": thief["id"],
        "short_id": thief["short_id"],
        "title": "claims it",
        "created": "2026-09-16T09:00:00Z",
        "modified": "2026-09-16T09:00:00Z",
        "_rev": 99,
        "checks": [{ "id": check, "body": "the criterion, stolen", "state": "passed" }],
    }] });
    let err = e
        .store_import(&document)
        .expect_err("one check belongs to exactly one task");
    assert_eq!(err.code, ErrorCode::BadRequest, "{}", err.message);
    for named in [check.as_str(), owner["id"].as_str().expect("id")] {
        assert!(
            err.message.contains(named),
            "the refusal must name the check and the task holding it ({named}): {}",
            err.message
        );
    }
    let after = e.store_export(&json!({})).expect("export");
    let held = after["tasks"]
        .as_array()
        .expect("tasks")
        .iter()
        .find(|t| t["id"] == owner["id"])
        .expect("the owner is still here")
        .clone();
    assert_eq!(
        held["checks"][0]["body"],
        json!("the owner's criterion"),
        "a refused import moves nothing: {after}"
    );
    assert_eq!(held["checks"][0]["state"], json!("open"), "{after}");
}

/// #803 (Qodo review of PR #129): the guard above used to run per task,
/// inside `import_annotations`, AFTER the non-merge path had already
/// DELETEd the current task's own children. The owner is listed FIRST in
/// this payload, dropping the note as an ordinary wholesale edit (no
/// `merge`) — which the old code let free the id before the claimant,
/// listed second, was even read. Refused now, before either task is
/// written, because the theft is decided against the store as it stood
/// before this call, not against whatever the loop has deleted so far.
#[test]
fn store_import_refuses_an_annotation_the_owner_dropped_before_a_later_task_claims_it() {
    let e = Engine::open_in_memory().expect("open");
    let owner = e
        .task_add(&json!({ "title": "owns the note" }))
        .expect("add");
    let note = e
        .annotation_add(&json!({ "ref": owner["short_id"].clone(), "body": "the owner's note" }))
        .expect("note")["annotation"]["id"]
        .as_str()
        .expect("annotation id")
        .to_string();
    let claimant = e.task_add(&json!({ "title": "claims it" })).expect("add");

    let export = e.store_export(&json!({})).expect("export");
    let exported = export["tasks"].as_array().expect("tasks");
    let mut owner_row = exported
        .iter()
        .find(|t| t["id"] == owner["id"])
        .expect("owner exported")
        .clone();
    let mut claimant_row = exported
        .iter()
        .find(|t| t["id"] == claimant["id"])
        .expect("claimant exported")
        .clone();
    owner_row["annotations"] = json!([]);
    claimant_row["annotations"] = json!([{ "id": note, "body": "the note, stolen" }]);
    // Owner first, unchanged.
    let document = json!({ "tasks": [owner_row, claimant_row] });

    let err = e.store_import(&document).expect_err(
        "the owner dropping its own note must not let a later payload task claim the id",
    );
    assert_eq!(err.code, ErrorCode::BadRequest, "{}", err.message);
    for named in [note.as_str(), owner["id"].as_str().expect("id")] {
        assert!(
            err.message.contains(named),
            "the refusal must name the note and the task holding it ({named}): {}",
            err.message
        );
    }
    let after = e.store_export(&json!({})).expect("export");
    let held = after["tasks"]
        .as_array()
        .expect("tasks")
        .iter()
        .find(|t| t["id"] == owner["id"])
        .expect("the owner is still here")
        .clone();
    assert_eq!(
        held["annotations"][0]["body"],
        json!("the owner's note"),
        "a refused import moves and deletes nothing: {after}"
    );
}

/// The mirror of the test above, row order reversed: the claimant is
/// listed FIRST and the owner — still holding the note, unchanged —
/// second. The old per-task guard caught this direction already, since
/// the owner's delete had not run yet when the claimant was processed;
/// the preflight refuses it the same way, before either task is written,
/// so the answer no longer depends on which order the payload happens to
/// list the two tasks in.
#[test]
fn store_import_refuses_an_annotation_a_task_claims_before_the_owner_is_read() {
    let e = Engine::open_in_memory().expect("open");
    let owner = e
        .task_add(&json!({ "title": "owns the note" }))
        .expect("add");
    let note = e
        .annotation_add(&json!({ "ref": owner["short_id"].clone(), "body": "the owner's note" }))
        .expect("note")["annotation"]["id"]
        .as_str()
        .expect("annotation id")
        .to_string();
    let claimant = e.task_add(&json!({ "title": "claims it" })).expect("add");

    let export = e.store_export(&json!({})).expect("export");
    let exported = export["tasks"].as_array().expect("tasks");
    let owner_row = exported
        .iter()
        .find(|t| t["id"] == owner["id"])
        .expect("owner exported")
        .clone();
    let mut claimant_row = exported
        .iter()
        .find(|t| t["id"] == claimant["id"])
        .expect("claimant exported")
        .clone();
    claimant_row["annotations"] = json!([{ "id": note, "body": "the note, stolen" }]);
    // Claimant first this time.
    let document = json!({ "tasks": [claimant_row, owner_row] });

    let err = e
        .store_import(&document)
        .expect_err("a claimant listed before its owner must still be refused");
    assert_eq!(err.code, ErrorCode::BadRequest, "{}", err.message);
    assert!(err.message.contains(note.as_str()), "{}", err.message);
    let after = e.store_export(&json!({})).expect("export");
    let held = after["tasks"]
        .as_array()
        .expect("tasks")
        .iter()
        .find(|t| t["id"] == owner["id"])
        .expect("the owner is still here")
        .clone();
    assert_eq!(
        held["annotations"][0]["body"],
        json!("the owner's note"),
        "a refused import moves nothing: {after}"
    );
}

/// Two DIFFERENT payload tasks naming the same annotation id — no store
/// ever held it, so `child_owner`'s own-store check has nothing to say,
/// and only a same-payload claims map catches it. The document is
/// incoherent on its own terms, the same shape the `short_id` claims loop
/// already refuses.
#[test]
fn store_import_refuses_two_payload_tasks_claiming_one_annotation_id() {
    let e = Engine::open_in_memory().expect("open");
    let a = e
        .task_add(&json!({ "title": "first claimant" }))
        .expect("add");
    let b = e
        .task_add(&json!({ "title": "second claimant" }))
        .expect("add");
    let shared = crate::clock::uuid_v7().to_string();

    let export = e.store_export(&json!({})).expect("export");
    let exported = export["tasks"].as_array().expect("tasks");
    let mut a_row = exported
        .iter()
        .find(|t| t["id"] == a["id"])
        .expect("a exported")
        .clone();
    let mut b_row = exported
        .iter()
        .find(|t| t["id"] == b["id"])
        .expect("b exported")
        .clone();
    a_row["annotations"] = json!([{ "id": shared, "body": "claimed by a" }]);
    b_row["annotations"] = json!([{ "id": shared, "body": "claimed by b" }]);
    let document = json!({ "tasks": [a_row, b_row] });

    let err = e
        .store_import(&document)
        .expect_err("one annotation id cannot address two tasks");
    assert_eq!(err.code, ErrorCode::Conflict, "{}", err.message);
    for named in [shared.as_str(), a["id"].as_str().expect("id")] {
        assert!(err.message.contains(named), "{}", err.message);
    }
    let after = e.store_export(&json!({})).expect("export");
    assert!(
        after["tasks"]
            .as_array()
            .expect("tasks")
            .iter()
            .all(|t| t["annotations"].as_array().expect("annotations").is_empty()),
        "a refused import writes nothing: {after}"
    );
}

/// D185 (task #802): a merge skips a measurement this task already holds,
/// which is what makes importing one document twice a no-op — but the skip
/// must not swallow a payload that lists one `tokens[].id` TWICE. That
/// document cannot be applied: one measurement id is one row of spend, and
/// taking the first silently drops the second.
#[test]
fn store_import_merge_refuses_a_token_id_repeated_in_one_payload() {
    let a = Engine::open_in_memory().expect("open a");
    let added = a
        .task_add(&json!({ "title": "spends tokens" }))
        .expect("add");
    a.token_add(&json!({
        "ref": added["short_id"].clone(),
        "tool": "claude-code",
        "source": "self-report",
        "confidence": "medium",
        "input_tokens": 100,
    }))
    .expect("token.add");
    let mut payload = a.store_export(&json!({})).expect("export");
    let b = Engine::open_in_memory().expect("open b");
    b.store_import(&payload).expect("seed b");
    payload["merge"] = json!(true);

    let measurements = |e: &Engine| -> usize {
        e.store_export(&json!({})).expect("export")["tasks"][0]["tokens"]
            .as_array()
            .map_or(0, Vec::len)
    };
    b.store_import(&payload)
        .expect("the same measurement arriving again is a skip, not an error");
    assert_eq!(measurements(&b), 1, "and it is skipped exactly once");

    let m = payload["tasks"][0]["tokens"][0].clone();
    let mid = m["id"].as_str().expect("measurement id").to_string();
    payload["tasks"][0]["tokens"] = json!([m.clone(), m]);
    let err = b
        .store_import(&payload)
        .expect_err("one measurement id, one row");
    assert_eq!(err.code, ErrorCode::BadRequest, "{}", err.message);
    assert!(
        err.message.contains(&mid),
        "the refusal must name the repeated id: {}",
        err.message
    );
    assert_eq!(measurements(&b), 1, "a refused import writes nothing");
}
