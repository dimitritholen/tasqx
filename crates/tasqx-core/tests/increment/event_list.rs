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
