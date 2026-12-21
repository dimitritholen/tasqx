//! Task ids and short ids: renumbered, kept or refused.

use super::*;

/// D177: a payload short_id that a DIFFERENT task in the destination already
/// holds is not a fault to refuse — the id is the key, the number is a
/// display handle, so the arriving task keeps its id, takes a fresh number
/// and the move is reported. It used to hit the raw `tasks.short_id` UNIQUE
/// constraint (`internal` / exit 1, naming no task), then a `conflict` whose
/// only remedy was a store nobody had.
#[test]
fn store_import_renumbers_a_short_id_another_task_already_holds() {
    let e = Engine::open_in_memory().expect("open");
    let mine = e
        .task_add(&json!({ "title": "already here" }))
        .expect("add");
    let mine_id = mine["id"].as_str().expect("id").to_string();
    let taken = mine["short_id"].as_i64().expect("short_id");

    const THEIRS: &str = "0193aaaa-0000-7000-8000-00000000beef";
    let r = e
        .store_import(&json!({ "tasks": [
            { "id": THEIRS, "short_id": taken, "title": "from the other store" },
        ] }))
        .expect("a number this store already uses must move, not refuse");

    assert_eq!(r["imported"], json!(1), "{r}");
    let moved = r["renumbered"]
        .as_array()
        .expect("renumbered is always present");
    assert_eq!(moved.len(), 1, "exactly the one task that moved: {r}");
    assert_eq!(moved[0]["id"], json!(THEIRS), "{r}");
    assert_eq!(moved[0]["from"], json!(taken), "{r}");
    let to = moved[0]["to"].as_i64().expect("the number it took");
    assert_ne!(to, taken, "the whole point is that it moved: {r}");

    // The arriving task keeps its ID and is addressable under the new
    // number; the task already here keeps the number it was addressed by.
    let theirs = e
        .task_get(&json!({ "ref": THEIRS }))
        .expect("the imported task exists under its own id");
    assert_eq!(theirs["short_id"], json!(to), "{theirs}");
    let ours = e.task_get(&json!({ "ref": mine_id })).expect("get ours");
    assert_eq!(
        ours["short_id"],
        json!(taken),
        "an import must never move a number the destination was using: {ours}"
    );
}

/// The minted number must clear the WHOLE payload, not just what the store
/// holds: minting into a number a LATER task in the same document still
/// claims would only move the collision one row down, and the cascade would
/// renumber tasks that had no conflict at all.
#[test]
fn store_import_mints_above_every_payload_short_id() {
    let e = Engine::open_in_memory().expect("open");
    e.task_add(&json!({ "title": "one" })).expect("add");
    e.task_add(&json!({ "title": "two" })).expect("add");

    const A: &str = "0193aaaa-0000-7000-8000-0000000000aa";
    const B: &str = "0193aaaa-0000-7000-8000-0000000000bb";
    let r = e
        .store_import(&json!({ "tasks": [
            { "id": A, "short_id": 1, "title": "collides" },
            { "id": B, "short_id": 50, "title": "free" },
        ] }))
        .expect("import");

    let a_now = e.task_get(&json!({ "ref": A })).expect("get a")["short_id"]
        .as_i64()
        .expect("short_id");
    assert!(
        a_now > 50,
        "a mint at or below 50 would collide with B: {a_now}"
    );
    assert_eq!(
        e.task_get(&json!({ "ref": B })).expect("get b")["short_id"],
        json!(50),
        "a number nothing holds is kept — only the collision moves"
    );
    assert_eq!(
        r["renumbered"],
        json!([{ "id": A, "from": 1, "to": a_now }]),
        "only the task that moved is reported: {r}"
    );

    // And the counter is left above the document, so the next `add` cannot
    // re-mint a number this import just wrote (D4).
    let next = e.task_add(&json!({ "title": "after" })).expect("add")["short_id"]
        .as_i64()
        .expect("short_id");
    assert!(next > a_now, "the next mint must clear the import: {next}");
}

/// A task this store already holds keeps the number it is addressed by here,
/// whatever the document says — which is what makes importing one document
/// twice a no-op instead of a second renumbering that walks the task's
/// number up on every run.
#[test]
fn store_import_keeps_the_stored_short_id_for_a_known_id() {
    let e = Engine::open_in_memory().expect("open");
    e.task_add(&json!({ "title": "already here" }))
        .expect("add");

    const X: &str = "0193aaaa-0000-7000-8000-0000000000cc";
    // Stamps and rev spelled out, as a real export carries them: without
    // them the second import would write a fresh `modified` and the
    // comparison below would be measuring the clock, not the rule.
    let payload = json!({ "tasks": [{
        "id": X,
        "short_id": 1,
        "title": "from the other store",
        "created": "2026-09-10T08:00:00Z",
        "modified": "2026-09-10T08:00:00Z",
        "_rev": 1,
    }] });

    let first = e.store_import(&payload).expect("import");
    let n = first["renumbered"][0]["to"]
        .as_i64()
        .expect("the number it took");
    let before = e.task_get(&json!({ "ref": X })).expect("get");

    let again = e.store_import(&payload).expect("second import");
    assert_eq!(
        again["renumbered"],
        json!([]),
        "a task this store already holds has nothing to move: {again}"
    );
    let after = e.task_get(&json!({ "ref": X })).expect("get");
    assert_eq!(after["short_id"], json!(n), "the stored number stands");
    assert_eq!(
        after, before,
        "re-importing the same document must change nothing at all, `_rev` included"
    );
    assert_eq!(exported_task_count(&e), 2, "and mint no second row");
}

/// Nothing keys on `short_id`: a dependency edge is stored by id, so both
/// ends of it can move in one import and the graph still reads.
#[test]
fn store_import_dependencies_survive_renumbering() {
    let e = Engine::open_in_memory().expect("open");
    e.task_add(&json!({ "title": "one" })).expect("add");
    e.task_add(&json!({ "title": "two" })).expect("add");

    const A: &str = "0193aaaa-0000-7000-8000-0000000000a1";
    const B: &str = "0193aaaa-0000-7000-8000-0000000000b2";
    let r = e
        .store_import(&json!({ "tasks": [
            { "id": A, "short_id": 1, "title": "dependent", "depends_on": [B] },
            { "id": B, "short_id": 2, "title": "blocker" },
        ] }))
        .expect("import");
    assert_eq!(
        r["renumbered"].as_array().map(Vec::len),
        Some(2),
        "both numbers were taken here: {r}"
    );

    let b_now = e.task_get(&json!({ "ref": B })).expect("get b")["short_id"]
        .as_i64()
        .expect("short_id");
    let a = e.task_get(&json!({ "ref": A })).expect("get a");
    assert_eq!(
        a["depends_on"],
        json!([b_now]),
        "the edge must follow the id and be read back under the NEW number: {a}"
    );
    assert_eq!(a["blocked"], json!(true), "{a}");
}

/// #796: the second round trip between two machines. X was renumbered HERE
/// by an earlier import, so the payload's number for it is stale and the
/// stored one stands (D177) — and a LATER new task carrying the number X
/// now holds is a plain destination collision, not a payload that claims
/// one number twice. Deciding that from the ids this import had already
/// written made the answer depend on row order: refused one way round,
/// renumbered the other.
#[test]
fn store_import_renumbers_a_new_task_whose_number_a_known_task_holds_in_either_row_order() {
    const X: &str = "0193aaaa-0000-7000-8000-0000000000f1";
    const Z: &str = "0193aaaa-0000-7000-8000-0000000000f2";

    // Two stores set up identically, so the only difference between them is
    // the order of the second payload's rows.
    let prepare = || {
        let e = Engine::open_in_memory().expect("open");
        e.task_add(&json!({ "title": "already here" }))
            .expect("add");
        let first = e
            .store_import(&json!({ "tasks": [
                { "id": X, "short_id": 1, "title": "from the other store" },
            ] }))
            .expect("import");
        let n = first["renumbered"][0]["to"]
            .as_i64()
            .expect("X took a fresh number here");
        (e, n)
    };
    let (forward, n) = prepare();
    let (reversed, n_again) = prepare();
    assert_eq!(n, n_again, "the two stores must start identical");
    assert_ne!(n, 3, "the stale number below must not be X's own");

    // X carries the number its OWN store still uses; Z, new here, carries
    // the number X was given on this machine.
    let x_row = json!({ "id": X, "short_id": 3, "title": "from the other store" });
    let z_row = json!({ "id": Z, "short_id": n, "title": "new over there" });
    let mut seen = Vec::new();
    for (e, tasks) in [
        (&forward, json!([x_row, z_row])),
        (&reversed, json!([z_row, x_row])),
    ] {
        let r = e
            .store_import(&json!({ "tasks": tasks }))
            .expect("a number a KNOWN task holds is a collision to renumber, not a refusal");
        assert_eq!(r["imported"], json!(2), "{r}");
        let x_now = e.task_get(&json!({ "ref": X })).expect("get x")["short_id"]
            .as_i64()
            .expect("short_id");
        assert_eq!(x_now, n, "a known task keeps its stored number (D177): {r}");
        let z_now = e.task_get(&json!({ "ref": Z })).expect("get z")["short_id"]
            .as_i64()
            .expect("short_id");
        assert!(
            z_now > n,
            "Z must take a fresh number above the payload: {r}"
        );
        assert_eq!(
            r["renumbered"],
            json!([{ "id": Z, "from": n, "to": z_now }]),
            "only the new task moved: {r}"
        );
        seen.push((x_now, z_now));
    }
    assert_eq!(
        seen[0], seen[1],
        "the same document in either row order must land the same numbers"
    );
}

/// Two payload tasks claiming one number is an incoherent document whatever
/// the DESTINATION holds: when the number is also taken here, both used to
/// be quietly renumbered and accepted, because each looked like an ordinary
/// collision with the store. Checked over the whole payload before any row
/// is written, so neither lands.
#[test]
fn store_import_refuses_two_new_tasks_claiming_a_number_the_destination_holds() {
    let e = Engine::open_in_memory().expect("open");
    let taken = e
        .task_add(&json!({ "title": "already here" }))
        .expect("add")["short_id"]
        .as_i64()
        .expect("short_id");

    const A: &str = "0193aaaa-0000-7000-8000-0000000000e1";
    const B: &str = "0193aaaa-0000-7000-8000-0000000000e2";
    let err = e
        .store_import(&json!({ "tasks": [
            { "id": A, "short_id": taken, "title": "first claimant" },
            { "id": B, "short_id": taken, "title": "second claimant" },
        ] }))
        .expect_err("one short_id cannot address two tasks");

    assert_eq!(err.code, ErrorCode::Conflict, "{}", err.message);
    assert!(err.message.contains(A), "{}", err.message);
    assert!(err.message.contains(B), "{}", err.message);
    assert_eq!(
        e.task_get(&json!({ "ref": A })).unwrap_err().code,
        ErrorCode::NotFound,
        "a refused document writes nothing"
    );
    assert_eq!(
        e.task_get(&json!({ "ref": B })).unwrap_err().code,
        ErrorCode::NotFound,
        "a refused document writes nothing"
    );
    assert_eq!(exported_task_count(&e), 1);
}

/// The same guard, one step earlier: two payload tasks claiming one short_id
/// is an incoherent document, caught over the whole `tasks` array before any
/// row is written. A DIFFERENT fault from
/// the one above, so it must not be diagnosed with the same sentence:
/// "import into a fresh store" fixes nothing when both claimants arrived in
/// the same payload.
#[test]
fn store_import_refuses_two_payload_tasks_sharing_one_short_id() {
    let e = Engine::open_in_memory().expect("open");
    const FIRST: &str = "0193aaaa-0000-7000-8000-000000000001";
    const SECOND: &str = "0193aaaa-0000-7000-8000-000000000002";
    let err = e
        .store_import(&json!({ "tasks": [
            { "id": FIRST, "short_id": 7, "title": "first" },
            { "id": SECOND, "short_id": 7, "title": "second" },
        ] }))
        .expect_err("one short_id cannot address two tasks");

    assert_eq!(err.code, ErrorCode::Conflict, "{}", err.message);
    assert!(err.message.contains(FIRST), "{}", err.message);
    assert!(err.message.contains(SECOND), "{}", err.message);
    assert!(
        err.message.contains("same payload") && !err.message.contains("fresh store"),
        "a payload that contradicts itself is not fixed by importing it elsewhere: {}",
        err.message
    );
    assert_eq!(exported_task_count(&e), 0);
}

/// The guard is keyed on the OWNER, not on the number: re-importing a
/// document over the store it came from updates each task in place, which is
/// D12's round trip and the "restore on top of itself" workflow.
#[test]
fn store_import_still_accepts_a_task_reclaiming_its_own_short_id() {
    let e = Engine::open_in_memory().expect("open");
    e.task_add(&json!({ "title": "one" })).expect("add");
    e.task_add(&json!({ "title": "two" })).expect("add");
    let document = e.store_export(&json!({})).expect("export");

    let again = e
        .store_import(&document)
        .expect("re-import must still work");
    assert_eq!(again["imported"], 2);
    assert_eq!(
        e.store_export(&json!({})).expect("export"),
        document,
        "export -> import -> export stays identity"
    );
}

/// #180: a payload with three task entries but only two distinct ids (the
/// third repeats the second's id under a different title) used to be
/// accepted last-write-wins — "task 2" silently discarded, the store left
/// with 2 rows while the result claimed 3 imported. A repeated `id` is the
/// same fault the short_id collision below already refuses, one field
/// over.
#[test]
fn store_import_refuses_a_duplicate_task_id_in_one_payload() {
    let e = Engine::open_in_memory().expect("open");
    const FIRST: &str = "0193aaaa-0000-7000-8000-0000000000f1";
    const SECOND: &str = "0193aaaa-0000-7000-8000-0000000000f2";
    let err = e
        .store_import(&json!({ "tasks": [
            { "id": FIRST, "short_id": 1, "title": "task 1" },
            { "id": SECOND, "short_id": 2, "title": "task 2" },
            { "id": SECOND, "short_id": 3, "title": "dup second" },
        ] }))
        .expect_err("a repeated id must not be accepted");

    assert_eq!(err.code, ErrorCode::Conflict, "{}", err.message);
    assert!(err.message.contains(SECOND), "{}", err.message);
    assert!(
        err.message.contains("more than once"),
        "the message must say the id repeats: {}",
        err.message
    );
    // Same transaction, so the refusal writes nothing — not even the
    // first, non-conflicting task.
    assert_eq!(exported_task_count(&e), 0);
}
