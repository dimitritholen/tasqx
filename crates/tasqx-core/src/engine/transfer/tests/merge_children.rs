//! A merge keeps the notes, checks, tags and edges of both sides.

use super::*;

/// D185: the destination's own notes and checks survive a merge, and the
/// payload's arrive beside them. Without `merge` the child tables are
/// DELETEd and reinserted from the payload (D138), so whichever side's
/// export lost the `_rev` race lost every note written since — the defect
/// that made two live stores unmergeable in either direction.
#[test]
fn store_import_merge_keeps_notes_and_checks_written_on_both_sides() {
    let a = Engine::open_in_memory().expect("open a");
    let added = a.task_add(&json!({ "title": "shared work" })).expect("add");
    let sid = added["short_id"].as_i64().expect("short_id");
    a.annotation_add(&json!({ "ref": sid, "body": "N0 the original context" }))
        .expect("N0");
    a.check_add(&json!({ "ref": sid, "body": "C0 the original criterion" }))
        .expect("C0");

    // One export seeds the second machine, so both hold the same task
    // under the same id, with the same annotation and check.
    let seed = a.store_export(&json!({})).expect("export the seed");
    let b = Engine::open_in_memory().expect("open b");
    b.store_import(&seed).expect("seed b");

    a.annotation_add(&json!({ "ref": sid, "body": "NA written on machine A" }))
        .expect("NA");
    a.check_add(&json!({ "ref": sid, "body": "CA claimed on machine A" }))
        .expect("CA");
    b.annotation_add(&json!({ "ref": sid, "body": "NB written on machine B" }))
        .expect("NB");
    b.check_add(&json!({ "ref": sid, "body": "CB claimed on machine B" }))
        .expect("CB");

    let mut payload = a.store_export(&json!({})).expect("export a");
    payload["merge"] = json!(true);
    b.store_import(&payload).expect("a merge must not refuse");

    let after = b.store_export(&json!({})).expect("export b");
    let bodies: Vec<&str> = after["tasks"][0]["annotations"]
        .as_array()
        .expect("annotations")
        .iter()
        .filter_map(|a| a["body"].as_str())
        .collect();
    for note in [
        "N0 the original context",
        "NA written on machine A",
        "NB written on machine B",
    ] {
        assert_eq!(
            bodies.iter().filter(|b| **b == note).count(),
            1,
            "{note} must survive exactly once: {bodies:?}"
        );
    }
    assert_eq!(bodies.len(), 3, "and nothing else: {bodies:?}");

    let checks: Vec<&str> = after["tasks"][0]["checks"]
        .as_array()
        .expect("checks")
        .iter()
        .filter_map(|c| c["body"].as_str())
        .collect();
    for claim in [
        "C0 the original criterion",
        "CA claimed on machine A",
        "CB claimed on machine B",
    ] {
        assert_eq!(
            checks.iter().filter(|c| **c == claim).count(),
            1,
            "{claim} must survive exactly once: {checks:?}"
        );
    }
    assert_eq!(checks.len(), 3, "and nothing else: {checks:?}");
}

/// Two stores holding one task, with one annotation under one id and two
/// different bodies. The store is seeded from the payload, so the ids
/// match; `payload_modified` then decides which side wrote last, and it
/// is the TASK's stamp because an annotation carries only `created`.
fn one_note_under_two_bodies(payload_modified: &str) -> (Engine, Value) {
    let a = Engine::open_in_memory().expect("open a");
    let added = a.task_add(&json!({ "title": "shared work" })).expect("add");
    a.annotation_add(&json!({
        "ref": added["short_id"].clone(),
        "body": "the body the store holds",
    }))
    .expect("note");
    let mut payload = a.store_export(&json!({})).expect("export");
    let b = Engine::open_in_memory().expect("open b");
    b.store_import(&payload).expect("seed b");
    payload["tasks"][0]["annotations"][0]["body"] = json!("the body the payload carries");
    payload["tasks"][0]["modified"] = json!(payload_modified);
    payload["merge"] = json!(true);
    (b, payload)
}

/// The annotations of the merged task, body-only, in export order.
fn merged_note_bodies(b: &Engine) -> Vec<String> {
    b.store_export(&json!({})).expect("export b")["tasks"][0]["annotations"]
        .as_array()
        .expect("annotations")
        .iter()
        .map(|a| a["body"].as_str().expect("body").to_string())
        .collect()
}

/// D185 (task #802): an annotation carries `created` and nothing else, so
/// there is no per-row stamp to resolve a note both stores hold under one
/// id — it follows the task-level winner. The store won here, so an older
/// replica's copy of the note does not overwrite the edit written since.
#[test]
fn store_import_merge_keeps_the_stored_note_body_when_the_store_won() {
    let (b, payload) = one_note_under_two_bodies("2000-01-01T00:00:00Z");
    b.store_import(&payload).expect("a merge must not refuse");
    assert_eq!(
        merged_note_bodies(&b),
        ["the body the store holds"],
        "one id is one note, and the store's copy is the later write"
    );
}

/// The other side of the same rule: the payload's task is the later write,
/// so its copy of the note stands.
#[test]
fn store_import_merge_takes_the_payload_note_body_when_the_payload_won() {
    let (b, payload) = one_note_under_two_bodies("2099-01-01T00:00:00Z");
    b.store_import(&payload).expect("a merge must not refuse");
    assert_eq!(
        merged_note_bodies(&b),
        ["the body the payload carries"],
        "one id is one note, and the payload's copy is the later write"
    );
}

/// D185 (task #802): a check carries its OWN `modified`, so it resolves on
/// that stamp rather than on the task-level winner. The payload's task is
/// the later write here — its title lands — and its copy of the check is
/// still the older one, so a `passed` this store recorded is not rolled
/// back by a machine that never saw it pass. The reverse import proves the
/// same stamp lets a newer check through while the store holds the task.
#[test]
fn store_import_merge_updates_a_check_only_when_its_own_modified_is_newer() {
    let a = Engine::open_in_memory().expect("open a");
    let added = a
        .task_add(&json!({ "title": "the title both stores start with" }))
        .expect("add");
    let sid = added["short_id"].clone();
    a.check_add(&json!({ "ref": sid, "body": "the criterion" }))
        .expect("check");
    let mut payload = a.store_export(&json!({})).expect("export");
    let b = Engine::open_in_memory().expect("open b");
    b.store_import(&payload).expect("seed b");
    let cid = payload["tasks"][0]["checks"][0]["id"].clone();
    b.check_set(&json!({
        "ref": sid,
        "check_id": cid,
        "state": "passed",
        "evidence": "the proof only b saw",
    }))
    .expect("passed on b");

    payload["tasks"][0]["title"] = json!("the title the payload wrote later");
    payload["tasks"][0]["modified"] = json!("2099-01-01T00:00:00Z");
    payload["tasks"][0]["checks"][0]["evidence"] = json!("nothing was proven here");
    payload["tasks"][0]["checks"][0]["modified"] = json!("2000-01-01T00:00:00Z");
    // The title above is hand-written, with no `modify` event behind it;
    // a payload with no log falls back to D185's task-level `modified`
    // (D189), which is what makes the payload the task-level winner here.
    payload["events"] = json!([]);
    payload["merge"] = json!(true);
    b.store_import(&payload).expect("a merge must not refuse");

    let after = b.store_export(&json!({})).expect("export b");
    assert_eq!(
        after["tasks"][0]["title"],
        json!("the title the payload wrote later"),
        "precondition: the payload is the task-level winner: {after}"
    );
    assert_eq!(
        after["tasks"][0]["checks"][0]["state"],
        json!("passed"),
        "an older check must not roll the stored state back: {after}"
    );
    assert_eq!(
        after["tasks"][0]["checks"][0]["evidence"],
        json!("the proof only b saw"),
        "nor take its evidence: {after}"
    );

    // The reverse. The task's stamp is now a tie, so the STORE holds the
    // scalars, and the check still lands because its own stamp is later.
    payload["tasks"][0]["checks"][0]["modified"] = json!("2100-01-01T00:00:00Z");
    b.store_import(&payload).expect("a merge must not refuse");
    let after = b.store_export(&json!({})).expect("export b");
    assert_eq!(
        after["tasks"][0]["checks"][0]["state"],
        json!("open"),
        "a newer check is the later write, whoever holds the task: {after}"
    );
    assert_eq!(
        after["tasks"][0]["checks"][0]["evidence"],
        json!("nothing was proven here"),
        "and it carries its own evidence with it: {after}"
    );
}

/// #803 (Qodo review of PR #129): `checks[].created`/`modified` used to
/// be read raw with `opt_str_nonempty`, so `parse_ts` turned a malformed
/// value into `None` and the merge comparison above
/// (`parse_ts(&modified) <= parse_ts(&held)`) read that as OLDER than
/// anything the store already held — a check whose payload carried the
/// newer body, state and evidence was silently skipped rather than the
/// document refused. Routed through the same `opt_when` gate the task's
/// own timestamps pass: a malformed value is refused by name, naming
/// `checks[].modified`, and a genuinely later one still wins the merge as
/// before.
#[test]
fn store_import_merge_refuses_a_malformed_check_modified_timestamp() {
    let a = Engine::open_in_memory().expect("open a");
    let added = a.task_add(&json!({ "title": "shared work" })).expect("add");
    let sid = added["short_id"].clone();
    a.check_add(&json!({ "ref": sid, "body": "the criterion" }))
        .expect("check");
    let mut payload = a.store_export(&json!({})).expect("export");
    let b = Engine::open_in_memory().expect("open b");
    b.store_import(&payload).expect("seed b");

    payload["tasks"][0]["modified"] = json!("2099-01-01T00:00:00Z");
    payload["tasks"][0]["checks"][0]["body"] = json!("a body a malformed stamp must not land");
    payload["tasks"][0]["checks"][0]["modified"] = json!("not a time");
    payload["merge"] = json!(true);
    let err = b.store_import(&payload).expect_err(
        "a malformed checks[].modified must be refused, not read as older than everything",
    );
    assert_eq!(err.code, ErrorCode::BadRequest, "{}", err.message);
    assert!(err.message.contains("checks[].modified"), "{}", err.message);
    let after = b.store_export(&json!({})).expect("export b");
    assert_eq!(
        after["tasks"][0]["checks"][0]["body"],
        json!("the criterion"),
        "a refused import writes nothing: {after}"
    );

    // The same payload, a genuinely later stamp: the merge still applies it.
    payload["tasks"][0]["checks"][0]["modified"] = json!("2100-01-01T00:00:00Z");
    b.store_import(&payload)
        .expect("a valid later modified must merge");
    let after = b.store_export(&json!({})).expect("export b");
    assert_eq!(
        after["tasks"][0]["checks"][0]["body"],
        json!("a body a malformed stamp must not land"),
        "a genuinely later modified still wins: {after}"
    );
}

/// D185: tags and dependency edges are sets, so a merge unions them — the
/// destination keeps what it tagged and wired, and the payload's arrive
/// beside it. The cycle and self-dependency guards still run on the union.
#[test]
fn store_import_merge_unions_tags_and_edges() {
    let a = Engine::open_in_memory().expect("open a");
    let t = a
        .task_add(&json!({ "title": "the dependent" }))
        .expect("add");
    let u = a.task_add(&json!({ "title": "the blocker" })).expect("add");
    let t_sid = t["short_id"].as_i64().expect("short_id");
    let u_sid = u["short_id"].as_i64().expect("short_id");
    let t_id = t["id"].as_str().expect("id").to_string();

    let seed = a.store_export(&json!({})).expect("export the seed");
    let b = Engine::open_in_memory().expect("open b");
    b.store_import(&seed).expect("seed b");

    a.tag_add(&json!({ "ref": t_sid, "tags": ["x"] }))
        .expect("x");
    a.dependency_add(&json!({ "ref": t_sid, "depends_on": u_sid }))
        .expect("edge");
    b.tag_add(&json!({ "ref": t_sid, "tags": ["y"] }))
        .expect("y");

    let mut payload = a.store_export(&json!({})).expect("export a");
    payload["merge"] = json!(true);
    b.store_import(&payload).expect("a merge must not refuse");

    let after = b.task_get(&json!({ "ref": t_id })).expect("get t");
    let mut tags: Vec<&str> = after["tags"]
        .as_array()
        .expect("tags")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    tags.sort_unstable();
    assert_eq!(tags, ["x", "y"], "both sides' tags must survive: {after}");
    assert_eq!(
        after["depends_on"],
        json!([u_sid]),
        "the payload's edge must be wired: {after}"
    );
}
