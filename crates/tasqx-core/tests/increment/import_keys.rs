//! The keys a `store.import` document may carry, one level down (D34).

use crate::common::engine;
use crate::support::store_with_an_unrecognized_status;
use serde_json::{json, Value};
use tasqx_core::ErrorCode;

// ---- D34: the import document is strict one level down ----------------------

/// D33 closed the params object and stopped at the top level. A task object
/// inside `tasks` is the record itself, not an envelope, so a key it does not
/// read is data the import DROPS while answering `imported: 1`.
#[test]
fn an_unknown_key_on_an_imported_task_is_rejected_rather_than_ignored() {
    let e = engine();
    let err = e
        .store_import(&json!({ "tasks": [
            { "id": "019f6a0f-99df-7000-8000-000000000001", "short_id": 1, "title": "t",
              "tag": "red", "prioritee": "H" }
        ] }))
        .expect_err("a misspelled task field must not import as `ok`");
    assert_eq!(err.code, ErrorCode::BadRequest);
    assert!(
        err.message.contains("019f6a0f-99df-7000-8000-000000000001"),
        "name the task: {}",
        err.message
    );
    assert!(
        err.message.contains("tag"),
        "name the field: {}",
        err.message
    );
    assert!(
        err.message.contains("prioritee"),
        "name every field: {}",
        err.message
    );
    assert!(
        err.message.contains("tags"),
        "name the way out: {}",
        err.message
    );
    // Nothing landed: the refusal is not cosmetic.
    assert_eq!(e.task_list(&json!({})).unwrap()["count"], 0);
}

/// `urgency` is emitted by every export and deliberately NOT read back (it is
/// derived), so it must be accepted-and-ignored rather than refused — the one
/// case where "the code does not read it" is correct behaviour, not a drop.
#[test]
fn a_derived_export_only_field_is_accepted_by_the_import_key_gate() {
    let e = engine();
    e.store_import(&json!({ "tasks": [
        { "id": "019f6a0f-99df-7000-8000-000000000002", "short_id": 1, "title": "t",
          "urgency": 9.5, "status_unrecognized": false }
    ] }))
    .expect("a field an export emits must stay importable");
}

/// Worse than a drop: a non-object annotation entry MINTED a blank annotation
/// with a fresh uuid, so `[42, "note"]` became two empty rows and the note
/// itself vanished. `Value::get` answers `None` on a non-object, so every
/// field fell back to its default and nothing was refused.
#[test]
fn a_non_object_annotation_entry_is_rejected_rather_than_minting_a_blank_one() {
    let e = engine();
    let err = e
        .store_import(&json!({ "tasks": [
            { "id": "019f6a0f-99df-7000-8000-000000000003", "short_id": 1, "title": "t",
              "annotations": [42] }
        ] }))
        .expect_err("a non-object annotation must not become a blank annotation");
    assert_eq!(err.code, ErrorCode::BadRequest);
    assert!(
        err.message.contains("019f6a0f-99df-7000-8000-000000000003"),
        "name the task: {}",
        err.message
    );
    assert!(
        err.message.contains("annotations"),
        "name the field: {}",
        err.message
    );
    assert_eq!(e.task_list(&json!({})).unwrap()["count"], 0);
}

/// The same hole with the right container type: `{"text":"hello"}` imported as
/// one empty annotation, so the body the caller sent was lost at exit 0.
#[test]
fn an_unknown_key_on_an_imported_annotation_is_rejected_rather_than_ignored() {
    let e = engine();
    let err = e
        .store_import(&json!({ "tasks": [
            { "id": "019f6a0f-99df-7000-8000-000000000004", "short_id": 1, "title": "t",
              "annotations": [{ "text": "hello" }] }
        ] }))
        .expect_err("a misspelled annotation field must not import as `ok`");
    assert_eq!(err.code, ErrorCode::BadRequest);
    assert!(
        err.message.contains("text"),
        "name the field: {}",
        err.message
    );
    assert!(
        err.message.contains("body"),
        "name the way out: {}",
        err.message
    );
    assert_eq!(e.task_list(&json!({})).unwrap()["count"], 0);
}

/// A non-object task entry was refused, but by the WRONG rule: `req_str` said
/// "missing or empty required field: id" for a payload whose problem is that it
/// is a string. The message sent the reader hunting for an `id` key in a value
/// that can never have one.
#[test]
fn a_non_object_task_entry_is_refused_naming_its_type() {
    let e = engine();
    let err = e.store_import(&json!({ "tasks": ["nope"] })).unwrap_err();
    assert_eq!(err.code, ErrorCode::BadRequest);
    assert!(
        err.message.contains("object"),
        "name what was expected: {}",
        err.message
    );
    assert!(
        !err.message.contains("missing"),
        "do not misdiagnose it as absence: {}",
        err.message
    );
}

/// D34's drift guard, and the reason the key table is safe to exist at all: it
/// is checked against a REAL export rather than against a reading of the
/// import code, so a field added to `export_task` tomorrow either joins the
/// table or turns the suite red. A second copy nothing compares is the failure
/// this project keeps paying for (D30: derive it).
///
/// Both directions matter. A key an export emits and the table omits makes the
/// round trip D12 guarantees fail outright — the strict gate would refuse our
/// own output. A key the table declares and no export emits is a name nothing
/// will ever send, i.e. a typo that has quietly become part of the contract.
#[test]
fn the_import_key_table_matches_the_keys_an_export_actually_emits() {
    use std::collections::BTreeSet;

    let keys = |t: &serde_json::Value| -> BTreeSet<String> {
        t.as_object()
            .expect("an exported task is an object")
            .keys()
            .cloned()
            .collect()
    };

    // A task carrying every optional field, so the export emits every key it
    // can — an export of a bare task would silently under-report the set.
    let e = engine();
    e.project_create(&json!({ "name": "work" })).unwrap();
    let t = e
        .task_add(&json!({
            "title": "everything", "project": "work", "priority": "H", "due": "2030-01-01",
            // Both dates PAST: a future `wait` OR `scheduled` makes the task
            // backlog (D29) and `done` is then a conflict, leaving `completed`
            // null — the one key this test most needs populated.
            "scheduled": "2020-01-02", "wait": "2020-01-01", "estimate": "4h",
            "tags": ["red"], "recurrence": "every 3 days", "remind": "-1h"
        }))
        .unwrap();
    let sid = t["short_id"].clone();
    e.annotation_add(&json!({ "ref": sid, "body": "note" }))
        .unwrap();
    // `tokens` is emitted only when a task has measurements (the
    // status_unrecognized rule), so the maximal fixture needs one.
    e.token_add(&json!({
        "ref": sid, "tool": "claude-code", "source": "log-parse",
        "model": "claude-fable-5", "input_tokens": 1, "confidence": "high"
    }))
    .unwrap();
    // `git_refs` (D239) is emitted only on a task that has one.
    e.git_event(&json!({ "event": "closed", "branch": "task/1-x", "task": sid }))
        .unwrap();
    e.task_done(&json!({ "ref": sid })).unwrap();

    let document = e.store_export(&json!({})).unwrap();
    let exported = document["tasks"][0].clone();
    let mut emitted = keys(&exported);
    // `spawned_from` (D170) is emitted only on a recurrence spawn — and the
    // completion above spawned one, the second task in the document.
    emitted.extend(keys(&document["tasks"][1]));
    // `status_unrecognized` appears only on an anomalous row, so it needs the
    // one store that can produce it.
    let (bad, _) = store_with_an_unrecognized_status();
    emitted.extend(keys(&bad.store_export(&json!({})).unwrap()["tasks"][0]));

    // The two timing keys are conditional in the same way: `tracked_seconds`
    // appears only on a non-zero total and `active_since` only while a task is
    // running. Elapsed wall-clock is 0s in a test and there is no public way to
    // forge a total, so the store that emits both is seeded through `import` —
    // which also makes this guard prove the round trip accepts what it emits.
    let timed = engine();
    timed
        .store_import(&json!({ "tasks": [{
            "id": "019f0000-0000-7000-8000-0000000000t1",
            "short_id": 1,
            "title": "running",
            "status": "active",
            "tracked_seconds": 60,
            "tracked_adjustment_seconds": -30,
            "active_since": "2020-01-01T00:00:00Z",
            // D236: a claim is emitted only on a claimed task, expired or not.
            "claimed_by": "agent-1",
            "claim_expires": "2020-01-01T01:00:00Z",
        }]}))
        .unwrap();
    emitted.extend(keys(&timed.store_export(&json!({})).unwrap()["tasks"][0]));

    let declared: BTreeSet<String> = tasqx_core::engine::IMPORT_TASK_KEYS
        .iter()
        .map(|s| s.to_string())
        .collect();
    assert_eq!(
        declared, emitted,
        "IMPORT_TASK_KEYS and store.export disagree — a key an export emits but the table omits \
         makes the gate refuse our own output (D12), and a key the table declares but no export \
         emits is a name nothing will ever send"
    );

    let ann_declared: BTreeSet<String> = tasqx_core::engine::IMPORT_ANNOTATION_KEYS
        .iter()
        .map(|s| s.to_string())
        .collect();
    assert_eq!(
        ann_declared,
        keys(&exported["annotations"][0]),
        "IMPORT_ANNOTATION_KEYS drifted"
    );

    // Same contract one child table over. `extra` is deliberately outside the
    // gate until something writes it (see IMPORT_TOKEN_KEYS), so this stays an
    // equality against what an export actually emits.
    let tok_declared: BTreeSet<String> = tasqx_core::engine::IMPORT_TOKEN_KEYS
        .iter()
        .map(|s| s.to_string())
        .collect();
    assert_eq!(
        tok_declared,
        keys(&exported["tokens"][0]),
        "IMPORT_TOKEN_KEYS drifted"
    );
}

/// D12's contract, re-checked against the strict gate: the export the gate now
/// polices is still exactly what the gate accepts, byte for byte.
#[test]
fn the_import_key_gate_leaves_an_unfiltered_round_trip_byte_identical() {
    let a = engine();
    a.project_create(&json!({ "name": "work" })).unwrap();
    let t = a
        .task_add(&json!({
            "title": "everything", "project": "work", "priority": "H", "due": "2030-01-01",
            "estimate": "4h", "tags": ["red", "blue"], "remind": "-1h"
        }))
        .unwrap();
    a.annotation_add(&json!({ "ref": t["short_id"].clone(), "body": "note" }))
        .unwrap();
    let export_a = a.store_export(&json!({})).unwrap();

    let b = engine();
    // D37: the WHOLE document, which is what an export now is. Handing back only
    // its `tasks` array is the legacy shape, and it round-trips its tasks but not
    // its projects — see the sibling below, where that difference is the point.
    b.store_import(&export_a).unwrap();
    assert_eq!(export_a, b.store_export(&json!({})).unwrap());
}

/// D37's compatibility half, pinned: a document with NO `projects` section — the
/// only shape any tasqx before this one ever wrote — must still import, and must
/// still leave a coherent store behind. Its tasks come back byte-identical; its
/// projects cannot, because the document never carried their identity, so the
/// row is inferred and says so through `projects_created`.
#[test]
fn a_document_with_no_projects_section_round_trips_its_tasks_and_infers_the_rest() {
    let a = engine();
    a.project_create(&json!({ "name": "work", "description": "day job" }))
        .unwrap();
    a.task_add(&json!({ "title": "everything", "project": "work" }))
        .unwrap();
    let export_a = a.store_export(&json!({})).unwrap();

    let b = engine();
    let r = b
        .store_import(&json!({ "tasks": export_a["tasks"].clone() }))
        .unwrap();
    assert_eq!(
        r["projects_created"],
        json!(["work"]),
        "the inferred row must be reported: {r}"
    );
    assert_eq!(r["projects_imported"], json!(0));

    let export_b = b.store_export(&json!({})).unwrap();
    assert_eq!(
        export_b["tasks"], export_a["tasks"],
        "the task half is still byte-identical"
    );
    // What a legacy document genuinely cannot carry, and therefore does not:
    // the description, the identity, and the default.
    assert_eq!(export_b["projects"][0]["name"], json!("work"));
    assert_eq!(export_b["projects"][0]["description"], Value::Null);
    assert_eq!(export_b["projects"][0]["archived"], json!(false));
    assert_eq!(export_b["default_project"], Value::Null);
    // But the store is usable: the name the import accepted is a name `add`
    // accepts, which is the whole reason the row is minted instead of refused.
    a.task_add(&json!({ "title": "x", "project": "work" }))
        .expect("source");
    b.task_add(&json!({ "title": "x", "project": "work" }))
        .expect("restored store must work too");
}
