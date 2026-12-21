//! One task edited on two machines, then merged.

use super::*;

/// Two stores holding one task, B seeded from A's export so both carry
/// the same `add` event. Returns `(a, b, id, short_id)`.
fn one_task_on_two_machines() -> (Engine, Engine, String, i64) {
    let a = Engine::open_in_memory().expect("open a");
    let added = a.task_add(&json!({ "title": "shared work" })).expect("add");
    let id = added["id"].as_str().expect("id").to_string();
    let sid = added["short_id"].as_i64().expect("short_id");
    let b = Engine::open_in_memory().expect("open b");
    b.store_import(&a.store_export(&json!({})).expect("export the seed"))
        .expect("seed b");
    (a, b, id, sid)
}

/// #766, D189: A completes the task and adjusts +10m; B, later, adjusts
/// +20m. Folding B into A used to take B's whole row because B's
/// `modified` was later — `pending` with 20m, A's completion and A's ten
/// minutes both gone. The status follows the side whose event last
/// touched it, and tracked time is A's total plus the deltas B's log
/// carries that A had not seen.
#[test]
fn store_import_merge_keeps_a_status_change_and_sums_both_sides_tracked_time() {
    let (a, b, id, sid) = one_task_on_two_machines();
    tick(&[&a, &b]);
    a.task_done(&json!({ "ref": sid })).expect("done on a");
    a.task_adjust_tracked(&json!({ "ref": sid, "delta": "10m", "reason": "on a" }))
        .expect("adjust on a");
    tick(&[&a, &b]);
    b.task_adjust_tracked(&json!({ "ref": sid, "delta": "20m", "reason": "on b" }))
        .expect("adjust on b");

    let r = merge_into(&a, &b);
    let row = exported_row(&a, &id);
    assert_eq!(row["status"], json!("done"), "A's completion stands: {row}");
    assert!(row["completed"].is_string(), "{row}");
    assert_eq!(
        row["tracked_seconds"],
        json!(1800),
        "baseline + 10m + 20m: {row}"
    );
    assert_eq!(row["tracked_adjustment_seconds"], json!(1800), "{row}");
    assert_eq!(r["merged"][0]["tracked_delta_seconds"], json!(1200), "{r}");
}

/// D189: edits to different fields on the two machines both survive,
/// whichever side's `modified` is later.
#[test]
fn store_import_merge_keeps_field_disjoint_edits_from_both_sides() {
    let (a, b, id, sid) = one_task_on_two_machines();
    tick(&[&a, &b]);
    a.task_modify(&json!({ "ref": sid, "set": { "title": "renamed on a" } }))
        .expect("title on a");
    tick(&[&a, &b]);
    b.task_modify(&json!({ "ref": sid, "set": { "due": "2031-05-01T00:00:00Z" } }))
        .expect("due on b");

    let r = merge_into(&a, &b);
    let row = exported_row(&a, &id);
    assert_eq!(row["title"], json!("renamed on a"), "{row}");
    assert_eq!(row["due"], json!("2031-05-01T00:00:00Z"), "{row}");
    let entry = &r["merged"][0];
    assert_eq!(entry["took"], json!("mixed"), "{r}");
    assert_eq!(entry["from_store"], json!(["title"]), "{r}");
    assert_eq!(entry["from_payload"], json!(["due"]), "{r}");
}

/// D236: A claims the task; B, which never saw the claim, starts it later.
/// A start is not a write of the claim (a renewing start logs its own
/// `renew`), so the merge keeps A's claim in both directions.
#[test]
fn store_import_merge_keeps_a_claim_over_a_later_unclaimed_start() {
    let (a, b, id, sid) = one_task_on_two_machines();
    tick(&[&a, &b]);
    a.task_claim(&json!({ "ref": sid, "actor": "agent-1" }))
        .expect("claim on a");
    tick(&[&a, &b]);
    b.task_start(&json!({ "ref": sid })).expect("start on b");

    merge_into(&a, &b);
    let row = exported_row(&a, &id);
    assert_eq!(row["claimed_by"], json!("agent-1"), "{row}");
    assert_eq!(row["status"], json!("active"), "B's start stands: {row}");
    merge_into(&b, &a);
    assert_eq!(exported_row(&b, &id)["claimed_by"], json!("agent-1"));
}

/// D236: A claims and completes; B pulls the completion; A undoes it.
/// The undo's restored claim is written through a `renew` event, so the
/// next merge carries it to B instead of keeping the completion's clear.
#[test]
fn store_import_merge_carries_a_claim_an_undo_restored() {
    let (a, b, id, sid) = one_task_on_two_machines();
    tick(&[&a, &b]);
    a.task_claim(&json!({ "ref": sid, "actor": "agent-1" }))
        .expect("claim on a");
    a.task_done(&json!({ "ref": sid, "actor": "agent-1" }))
        .expect("done on a");
    merge_into(&b, &a);
    assert!(exported_row(&b, &id).get("claimed_by").is_none());
    tick(&[&a, &b]);
    a.event_revert_with(&json!({})).expect("undo on a");
    // B touches the task after the undo, so its `modified` is the later
    // one: without an event of its own the restore would lose the tie.
    tick(&[&a, &b]);
    b.annotation_add(&json!({ "ref": sid, "body": "on b" }))
        .expect("note on b");
    merge_into(&b, &a);
    let row = exported_row(&b, &id);
    assert_eq!(row["claimed_by"], json!("agent-1"), "{row}");
    assert_eq!(row["status"], json!("pending"), "{row}");
}

/// D189: one field edited on both machines goes to the later event, in
/// either direction of the merge.
#[test]
fn store_import_merge_takes_the_later_event_when_both_sides_edit_one_field() {
    let (a, b, id, sid) = one_task_on_two_machines();
    tick(&[&a, &b]);
    a.task_modify(&json!({ "ref": sid, "set": { "title": "earlier, on a" } }))
        .expect("title on a");
    tick(&[&a, &b]);
    b.task_modify(&json!({ "ref": sid, "set": { "title": "later, on b" } }))
        .expect("title on b");
    tick(&[&a, &b]);
    // A's `modified` is now the later one, which is what the old rule
    // read; the title's own events say B wrote it last.
    a.annotation_add(&json!({ "ref": sid, "body": "a note" }))
        .expect("note on a");

    merge_into(&a, &b);
    assert_eq!(exported_row(&a, &id)["title"], json!("later, on b"));
    merge_into(&b, &a);
    assert_eq!(exported_row(&b, &id)["title"], json!("later, on b"));
}

/// D215: A undoes a `done`/`cancel` after B already pulled the original.
/// The undo is a later write of the status group, so B takes the reopened
/// row, and the merge converges in both directions.
#[test]
fn store_import_merge_carries_an_undone_done_and_an_undone_cancel() {
    for cancel in [false, true] {
        let (a, b, id, sid) = one_task_on_two_machines();
        tick(&[&a, &b]);
        if cancel {
            a.task_cancel(&json!({ "ref": sid })).expect("cancel on a");
        } else {
            a.task_done(&json!({ "ref": sid })).expect("done on a");
        }
        tick(&[&a, &b]);
        merge_into(&b, &a);
        let closed = if cancel { "cancelled" } else { "done" };
        assert_eq!(exported_row(&b, &id)["status"], json!(closed));
        tick(&[&a, &b]);
        a.event_revert_with(&json!({})).expect("undo on a");
        tick(&[&a, &b]);
        // B's row is now the later one by `modified`, so only the undo's
        // own place in the status log can hand the group to A.
        b.annotation_add(&json!({ "ref": sid, "body": "unrelated, on b" }))
            .expect("note on b");

        merge_into(&b, &a);
        let row = exported_row(&b, &id);
        assert_eq!(row["status"], json!("pending"), "cancel={cancel}: {row}");
        assert_eq!(row["completed"], Value::Null, "cancel={cancel}: {row}");
        merge_into(&a, &b);
        assert_eq!(exported_row(&a, &id)["status"], json!("pending"));
    }
}

/// D215: an undone `modify` writes the restored fields back on the other
/// store; and when that store changed the same field after the undo, the
/// later write is the one both stores end on.
#[test]
fn store_import_merge_carries_an_undone_modify_and_yields_to_a_later_edit() {
    let (a, b, id, sid) = one_task_on_two_machines();
    tick(&[&a, &b]);
    a.task_modify(&json!({ "ref": sid, "set": { "title": "typo" } }))
        .expect("modify on a");
    tick(&[&a, &b]);
    merge_into(&b, &a);
    assert_eq!(exported_row(&b, &id)["title"], json!("typo"));
    tick(&[&a, &b]);
    a.event_revert_with(&json!({})).expect("undo on a");
    tick(&[&a, &b]);
    b.annotation_add(&json!({ "ref": sid, "body": "unrelated, on b" }))
        .expect("note on b");
    merge_into(&b, &a);
    assert_eq!(exported_row(&b, &id)["title"], json!("shared work"));

    // Same field again, the other way round: B edits after A's undo.
    tick(&[&a, &b]);
    a.task_modify(&json!({ "ref": sid, "set": { "title": "second typo" } }))
        .expect("modify on a");
    tick(&[&a, &b]);
    a.event_revert_with(&json!({})).expect("undo on a");
    tick(&[&a, &b]);
    b.task_modify(&json!({ "ref": sid, "set": { "title": "chosen on b" } }))
        .expect("modify on b");
    merge_into(&a, &b);
    merge_into(&b, &a);
    assert_eq!(exported_row(&a, &id)["title"], json!("chosen on b"));
    assert_eq!(exported_row(&b, &id)["title"], json!("chosen on b"));
}

/// D189: importing one document twice changes nothing the second time —
/// every tracked delta in it is already in this store's log.
#[test]
fn store_import_merge_twice_does_not_double_tracked_time() {
    let (a, b, id, sid) = one_task_on_two_machines();
    tick(&[&a, &b]);
    b.task_adjust_tracked(&json!({ "ref": sid, "delta": "20m", "reason": "on b" }))
        .expect("adjust on b");
    let mut payload = b.store_export(&json!({})).expect("export");
    payload["merge"] = json!(true);
    a.store_import(&payload).expect("first merge");
    let once = exported_row(&a, &id);
    assert_eq!(once["tracked_seconds"], json!(1200), "{once}");
    let r = a.store_import(&payload).expect("second merge");
    let twice = exported_row(&a, &id);
    assert_eq!(twice, once, "a second merge of one document is a no-op");
    assert_eq!(r["merged"][0]["tracked_delta_seconds"], json!(0), "{r}");
    assert_eq!(r["merged"][0]["took"], json!("store"), "{r}");
}

/// D189 changes nothing for a task the store does not hold: the payload's
/// row lands whole, its tracked total included, never summed.
#[test]
fn store_import_merge_writes_a_new_task_whole() {
    let b = Engine::open_in_memory().expect("open b");
    let added = b.task_add(&json!({ "title": "only on b" })).expect("add");
    let id = added["id"].as_str().expect("id").to_string();
    let sid = added["short_id"].as_i64().expect("short_id");
    b.task_adjust_tracked(&json!({ "ref": sid, "delta": "20m", "reason": "on b" }))
        .expect("adjust");
    b.task_done(&json!({ "ref": sid })).expect("done");
    let a = Engine::open_in_memory().expect("open a");
    let r = merge_into(&a, &b);
    assert_eq!(r["merged"], json!([]), "{r}");
    let mut want = exported_row(&b, &id);
    let mut got = exported_row(&a, &id);
    // `_rev` and the event log differ by the import itself; the row does not.
    for row in [&mut want, &mut got] {
        row.as_object_mut().expect("row").remove("_rev");
    }
    assert_eq!(got, want);
}

/// D189: A→B then B→A leaves both machines holding the same task.
#[test]
fn store_import_merge_round_trip_converges() {
    let (a, b, id, sid) = one_task_on_two_machines();
    tick(&[&a, &b]);
    a.task_done(&json!({ "ref": sid })).expect("done on a");
    a.task_adjust_tracked(&json!({ "ref": sid, "delta": "10m", "reason": "on a" }))
        .expect("adjust on a");
    tick(&[&a, &b]);
    b.task_modify(&json!({ "ref": sid, "set": { "title": "retitled on b", "priority": "H" } }))
        .expect("modify on b");
    b.task_adjust_tracked(&json!({ "ref": sid, "delta": "20m", "reason": "on b" }))
        .expect("adjust on b");

    merge_into(&a, &b);
    merge_into(&b, &a);
    let (ra, rb) = (exported_row(&a, &id), exported_row(&b, &id));
    for key in [
        "title",
        "status",
        "completed",
        "priority",
        "due",
        "tracked_seconds",
        "tracked_adjustment_seconds",
        "delivered_annotation_id",
    ] {
        assert_eq!(ra[key], rb[key], "{key} diverged: a {ra} / b {rb}");
    }
    assert_eq!(ra["status"], json!("done"), "{ra}");
    assert_eq!(ra["title"], json!("retitled on b"), "{ra}");
    assert_eq!(ra["tracked_seconds"], json!(1800), "{ra}");
}

/// D189: a cancel (or a done) of a RUNNING task folds the open interval
/// into tracked time without writing it on its event. The merge reads it
/// back as the cancel's instant minus the start that opened the interval.
#[test]
fn store_import_merge_counts_the_interval_a_cancel_closed() {
    let (a, b, id, _) = one_task_on_two_machines();
    let mut payload = b.store_export(&json!({})).expect("export");
    let t = payload["tasks"]
        .as_array_mut()
        .expect("tasks")
        .iter_mut()
        .find(|t| t["id"] == json!(id))
        .expect("task");
    t["status"] = json!("cancelled");
    t["tracked_seconds"] = json!(3600);
    t["modified"] = json!("2099-01-01T01:00:00Z");
    let events = payload["events"].as_array_mut().expect("events");
    for (eid, op, ev, ts) in [
        (
            "0193aaaa-0000-7000-8000-00000000a001",
            "start",
            json!({ "interval_started": "2099-01-01T00:00:00Z" }),
            "2099-01-01T00:00:00Z",
        ),
        (
            "0193aaaa-0000-7000-8000-00000000a002",
            "cancel",
            json!({ "from": "active" }),
            "2099-01-01T01:00:00Z",
        ),
    ] {
        events.push(json!({
            "id": eid, "entity": "task", "entity_id": id, "op": op,
            "payload": ev, "ts": ts, "actor": "user",
        }));
    }
    payload["merge"] = json!(true);
    a.store_import(&payload).expect("merge");
    let row = exported_row(&a, &id);
    assert_eq!(row["status"], json!("cancelled"), "{row}");
    assert_eq!(row["tracked_seconds"], json!(3600), "{row}");
}
