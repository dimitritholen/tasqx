//! What `event.list` answers for a task or an entity.

use crate::common::engine;
use crate::support::count;
use serde_json::json;
use tasqx_core::ErrorCode;

#[test]
fn event_list_scoped_by_ref() {
    let e = engine();
    let sid = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();
    e.task_start(&json!({ "ref": sid })).unwrap();
    e.task_done(&json!({ "ref": sid })).unwrap();

    let events = e.event_list(&json!({ "ref": sid })).unwrap();
    // add + start + done => 3 events on this task.
    assert_eq!(count(&events), 3);
    // Newest first (UUIDv7 ordering).
    assert_eq!(events["events"][0]["op"], "done");

    // Entity-scoped listing works too.
    let proj_events = e
        .event_list(&json!({ "entity": "task", "limit": 10 }))
        .unwrap();
    assert_eq!(count(&proj_events), 3);
}

/// `entity` is a **closed, compile-time** vocabulary — `Entity::ALL` — so a
/// value outside it is a caller error, not a query that legitimately found
/// nothing. It used to go straight into `WHERE entity = ?1`, so `entity: "tsak"`
/// returned `{count: 0, events: []}` at `ok: true`: an empty audit log is
/// exactly what a caller checking "did anything happen?" would read as an
/// answer, and it is indistinguishable from a store where nothing happened.
///
/// Same rule as `status:` in the filter grammar, and the same reason it does
/// *not* extend to `ref` — a task id is an open runtime set, and `ref` already
/// resolves it and returns `not_found`.
#[test]
fn event_list_refuses_an_entity_outside_the_closed_set() {
    let e = engine();
    e.task_add(&json!({ "title": "t" })).unwrap();

    // `""` is not in this list because D35 gave it its own test — see
    // `event_list_refuses_an_explicitly_empty_entity_instead_of_listing_everything`.
    // It was the deferred half of this decision: `util::opt_str` collapsed an
    // empty string to `None` for every optional string param, so `entity: ""`
    // meant "not given" and listed the whole log.
    for bogus in ["tsak", "Task", "tasks", "annotation"] {
        let err = e
            .event_list(&json!({ "entity": bogus }))
            .expect_err("an unknown entity must be refused, not answered with an empty log");
        assert_eq!(err.code, ErrorCode::BadRequest, "for entity {bogus:?}");
        assert!(err.message.contains(bogus), "must name the value: {err:?}");
        // Derived from the enum the writers use, so a third entity kind joins
        // this message the day `insert_event` can write it.
        for ent in tasqx_core::Entity::ALL {
            assert!(
                err.message.contains(ent.as_str()),
                "must list {:?} as accepted; got {:?}",
                ent.as_str(),
                err.message
            );
        }
    }

    // Every entity the writers can actually produce still lists cleanly.
    for ent in tasqx_core::Entity::ALL {
        e.event_list(&json!({ "entity": ent.as_str() }))
            .unwrap_or_else(|err| panic!("entity {:?} must be accepted: {err:?}", ent.as_str()));
    }
}

/// `[op, status before, status after]` of the newest `n` events, oldest first.
fn moves(e: &tasqx_core::Engine, n: usize) -> Vec<[String; 3]> {
    let log = e
        .event_list(&json!({ "entity": "task", "limit": n, "statuses": true }))
        .unwrap();
    let text = |v: &serde_json::Value| v.as_str().unwrap_or("-").to_string();
    let of = |ev: &serde_json::Value| ["op", "status_before", "status_after"].map(|k| text(&ev[k]));
    log["events"]
        .as_array()
        .unwrap()
        .iter()
        .rev()
        .map(of)
        .collect()
}

/// D369: what an event left its task as is read in one place, so a client that
/// draws earlier days does not keep its own table of operations.
#[test]
fn event_list_says_what_each_event_left_its_task_as() {
    let e = engine();
    e.task_add(&json!({ "title": "t", "status": "triage" }))
        .unwrap();
    let call = |method: &str, extra: serde_json::Value| {
        let mut p = json!({ "ref": 1 });
        for (k, v) in extra.as_object().unwrap() {
            p[k] = v.clone();
        }
        tasqx_core::dispatch(&e, method, &p).unwrap_or_else(|err| panic!("{method}: {err:?}"));
    };
    call("task.triage", json!({ "action": "accept" }));
    call("task.start", json!({}));
    call("task.stop", json!({}));
    call("task.done", json!({}));
    call("task.reopen", json!({}));
    call("task.modify", json!({ "set": { "status": "cancelled" } }));
    call("event.revert", json!({}));
    call("task.modify", json!({ "set": { "title": "u" } }));
    call("task.cancel", json!({}));
    call("event.revert", json!({}));
    let want = [
        ["add", "-", "triage"],
        ["accept", "triage", "pending"],
        ["start", "-", "active"],
        ["stop", "active", "pending"],
        ["done", "pending", "done"],
        ["reopen", "done", "pending"],
        ["modify", "pending", "cancelled"],
        ["undo", "-", "pending"],
        ["modify", "-", "-"],
        ["cancel", "pending", "cancelled"],
        ["undo", "cancelled", "pending"],
    ];
    assert_eq!(moves(&e, 50), want.map(|row| row.map(String::from)));
}

/// The two keys are only there for who asked: a row is the export's row too.
#[test]
fn event_list_leaves_the_statuses_out_unless_asked() {
    let e = engine();
    e.task_add(&json!({ "title": "t" })).unwrap();
    for p in [json!({}), json!({ "statuses": false })] {
        let log = e.event_list(&p).unwrap();
        assert!(log["events"][0].get("status_after").is_none(), "{log}");
    }
    let err = e.event_list(&json!({ "statuses": "yes" })).unwrap_err();
    assert_eq!(err.code, ErrorCode::BadRequest);
}

/// D119, D369: the urgency at which a gauge is full is the formula's own weight.
#[test]
fn capabilities_name_the_urgency_that_fills_a_gauge() {
    let caps = engine().capabilities().unwrap();
    assert_eq!(caps["urgency_full"], json!(tasqx_core::urgency::DUE_WEIGHT));
}
