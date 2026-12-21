//! Dates and durations are validated in the core, on every write.

use super::*;

/// Date/duration validation used to live only in the CLI, so the JSON API
/// (and MCP, and `store.import`, which all land here) stored whatever string
/// they were handed: `tasqx add "x" due:whenever` errored while the same
/// value through `task.add` succeeded and `tasqx show` printed `due
/// whenever`. The gate belongs in the core, where every surface passes.
#[test]
fn task_add_rejects_unparseable_dates_and_durations() {
    let e = Engine::open_in_memory().unwrap();
    for (field, bad) in [
        ("due", "whenever"),
        ("scheduled", "whenever"),
        ("wait", "whenever"),
        ("estimate", "soonish"),
    ] {
        let err = e
            .task_add(&json!({ "title": "x", field: bad }))
            .expect_err("the core must reject what the CLI rejects");
        assert_eq!(err.code, ErrorCode::BadRequest, "{field}");
        assert!(
            err.message.contains(bad),
            "{field}: {} must name the offending value",
            err.message
        );
    }
}

/// The same hole on the modify side: a task that was added clean could still
/// be poisoned by a later `task.modify`.
#[test]
fn task_modify_rejects_unparseable_dates_and_durations() {
    let e = Engine::open_in_memory().unwrap();
    let t = e.task_add(&json!({ "title": "x" })).unwrap();
    for (field, bad) in [
        ("due", "whenever"),
        ("scheduled", "whenever"),
        ("wait", "whenever"),
        ("estimate", "soonish"),
        ("tracked", "soonish"),
    ] {
        let err = e
            .task_modify(&json!({ "ref": t["short_id"].clone(), "set": { field: bad } }))
            .expect_err("the core must reject what the CLI rejects");
        assert_eq!(err.code, ErrorCode::BadRequest, "{field}");
        assert!(
            err.message.contains(bad),
            "{field}: {} must name the offending value",
            err.message
        );
    }
}

/// The gate must not eat the two shapes D13 depends on: an absent field is
/// untouched, an explicit null clears (`--clear`). Also pins that a good
/// value still lands normalized, so the gate is a parser and not a filter.
#[test]
fn date_gate_preserves_absent_and_null_and_normalizes() {
    let e = Engine::open_in_memory().unwrap();
    let t = e
        .task_add(&json!({ "title": "x", "due": "2026-07-20", "estimate": "4h" }))
        .unwrap();
    let r#ref = t["short_id"].clone();
    let get = |e: &Engine| e.task_get(&json!({ "ref": r#ref })).unwrap();
    assert_eq!(
        get(&e)["due"],
        "2026-07-20T00:00:00Z",
        "a bare ISO date resolves to midnight UTC"
    );
    assert_eq!(
        get(&e)["estimate"],
        "PT4H",
        "a human duration is stored ISO"
    );

    // Absent: modifying only the title leaves due/estimate alone.
    e.task_modify(&json!({ "ref": r#ref, "set": { "title": "y" } }))
        .unwrap();
    assert_eq!(get(&e)["due"], "2026-07-20T00:00:00Z");
    assert_eq!(get(&e)["estimate"], "PT4H");

    // Explicit null still clears.
    e.task_modify(&json!({ "ref": r#ref, "set": { "due": null, "estimate": null } }))
        .unwrap();
    assert!(get(&e)["due"].is_null(), "null must still clear due");
    assert!(
        get(&e)["estimate"].is_null(),
        "null must still clear estimate"
    );
}
