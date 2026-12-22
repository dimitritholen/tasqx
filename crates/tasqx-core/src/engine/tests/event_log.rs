//! `event.list`: the page, its scopes and its `from` bound.

use super::*;

/// `event.list {limit}` used to be `opt_u64(...) as i64`: anything at or
/// above 2^63 wrapped negative, and SQLite reads a negative LIMIT as
/// UNLIMITED — so the one parameter whose whole job is to bound a page
/// silently returned the entire audit log at `ok: true`. `memory.search`
/// already rejects the same input (engine/memory/search_params.rs), so the two surfaces
/// must agree on what an out-of-range page size means.
#[test]
fn event_list_rejects_a_limit_past_i64_max_instead_of_unbounding_the_page() {
    let e = Engine::open_in_memory().unwrap();
    for _ in 0..6 {
        e.task_add(&json!({ "title": "x" })).unwrap();
    }
    // Sanity: the parameter does bound the page for an honest value.
    assert_eq!(e.event_list(&json!({ "limit": 2 })).unwrap()["count"], 2);

    for over in [9_223_372_036_854_775_808_u64, u64::MAX] {
        let err = e
            .event_list(&json!({ "limit": over }))
            .expect_err("a limit past i64::MAX must be a bad_request, not the whole log");
        assert_eq!(err.code, ErrorCode::BadRequest, "limit {over}");
        assert!(
            err.message.contains(&i64::MAX.to_string()),
            "limit {over}: {} must name the accepted maximum",
            err.message
        );
    }
}

/// The limit moved out of `format!` into a bound parameter, and the two
/// arms of that `format!` no longer share one placeholder index — the
/// scoped arm binds the scope as `?1` and the limit as `?2`, the unscoped
/// arm binds the limit as `?1`. Get those indices wrong and the scope
/// filter is handed the number while LIMIT is handed the entity name.
/// Also pins the documented default of 50, which the checked conversion
/// must not move.
#[test]
fn event_list_applies_the_limit_in_every_scoping_arm() {
    let e = Engine::open_in_memory().unwrap();
    let mut first = Value::Null;
    for i in 0..60 {
        let t = e.task_add(&json!({ "title": format!("t{i}") })).unwrap();
        if i == 0 {
            first = t["short_id"].clone();
        }
    }
    // Give the first task extra events so a `ref`-scoped page can overflow.
    for i in 0..4 {
        e.annotation_add(&json!({ "ref": first.clone(), "body": format!("n{i}") }))
            .unwrap();
    }

    assert_eq!(
        e.event_list(&json!({})).unwrap()["count"],
        50,
        "the default page size is 50 and the conversion must not move it"
    );
    let scoped = e
        .event_list(&json!({ "entity": "task", "limit": 3 }))
        .unwrap();
    assert_eq!(scoped["count"], 3, "entity-scoped page must honour limit");
    assert_eq!(
        scoped["events"][0]["entity"], "task",
        "entity-scoped page must still filter on entity"
    );
    let by_ref = e.event_list(&json!({ "ref": first, "limit": 2 })).unwrap();
    assert_eq!(by_ref["count"], 2, "ref-scoped page must honour limit");
}

/// `from` combines independently with both scopes, so the two placeholder
/// arms this method used to have became four. Every combination must bind
/// the right value to the right placeholder — the failure being guarded is
/// the scope filter receiving the id floor, or LIMIT receiving an entity
/// name, which SQLite accepts silently and answers wrongly.
///
/// Doubles the coverage of the test above rather than replacing it: that one
/// pins the limit in every arm, this one pins the same arms with a bound.
#[test]
fn event_list_from_bounds_the_page_in_every_scoping_arm() {
    let e = Engine::open_in_memory().unwrap();
    let t = e.task_add(&json!({ "title": "seeded" })).unwrap();
    let short = t["short_id"].clone();
    e.annotation_add(&json!({ "ref": short.clone(), "body": "n" }))
        .unwrap();

    // A bound comfortably in the past keeps everything; the assertions are
    // about which rows come back through which arm, not about the clock.
    let past = "-1d";
    let unscoped = e.event_list(&json!({ "from": past })).unwrap();
    assert!(
        unscoped["count"].as_u64().unwrap() >= 2,
        "an unscoped page bounded in the past must still return the seeded events"
    );

    let by_entity = e
        .event_list(&json!({ "from": past, "entity": "task" }))
        .unwrap();
    assert!(
        by_entity["count"].as_u64().unwrap() >= 2,
        "the entity-scoped arm must not lose rows to the bound"
    );
    for ev in by_entity["events"].as_array().unwrap() {
        assert_eq!(
            ev["entity"], "task",
            "the entity scope must still filter when `from` is present — \
             a swapped placeholder shows up exactly here"
        );
    }

    let by_ref = e
        .event_list(&json!({ "from": past, "ref": short.clone() }))
        .unwrap();
    assert!(
        by_ref["count"].as_u64().unwrap() >= 2,
        "the ref-scoped arm must not lose rows to the bound"
    );

    // And the limit still lands on LIMIT rather than on a predicate.
    let capped = e
        .event_list(&json!({ "from": past, "entity": "task", "limit": 1 }))
        .unwrap();
    assert_eq!(
        capped["count"], 1,
        "`limit` must still reach LIMIT when a bound occupies an earlier placeholder"
    );

    // A bound in the future excludes everything — proof the predicate is
    // wired at all, rather than being silently dropped from the SQL.
    let future = e.event_list(&json!({ "from": "+1d" })).unwrap();
    assert_eq!(
        future["count"], 0,
        "a bound in the future must exclude every existing event"
    );
}

/// `order: "append"` lists by the store's append order (`rowid`), not by
/// the time-ordered id, which an imported or synced event (another
/// machine's clock) can break (D256). It cannot be combined with `from`,
/// an id range.
#[test]
fn event_list_in_append_order_survives_an_event_whose_id_sorts_out_of_place() {
    let e = Engine::open_in_memory().unwrap();
    e.task_add(&json!({ "title": "t" })).unwrap();
    e.task_start(&json!({ "ref": 1 })).unwrap();
    // The add, as a clock running ahead would have stamped it.
    e.conn()
        .execute(
            "UPDATE events SET id = 'ffffffff-ffff-7fff-bfff-ffffffffffff' WHERE op = 'add'",
            [],
        )
        .unwrap();
    let ops = |v: Value| -> Vec<String> {
        v["events"]
            .as_array()
            .unwrap()
            .iter()
            .map(|ev| ev["op"].as_str().unwrap().to_string())
            .collect()
    };
    assert_eq!(ops(e.event_list(&json!({})).unwrap())[0], "add", "id order");
    let appended = ops(e.event_list(&json!({ "order": "append" })).unwrap());
    assert_eq!(appended, ["start", "add"], "append order, newest first");

    let both = e
        .event_list(&json!({ "order": "append", "from": "-1d" }))
        .unwrap_err();
    assert_eq!(both.code, ErrorCode::BadRequest);
    assert!(
        both.message.contains("order") && both.message.contains("from"),
        "{}",
        both.message
    );
    let other = e.event_list(&json!({ "order": "id" })).unwrap_err();
    assert_eq!(other.code, ErrorCode::BadRequest);
}

/// The boundary row must survive, which is what the margin in
/// `storage::event_id_floor` buys: `insert_event` reads the clock twice, so
/// a row's `id` can trail its own `ts` across a millisecond tick.
#[test]
fn event_list_from_does_not_lose_the_event_at_the_bound() {
    let e = Engine::open_in_memory().unwrap();
    e.task_add(&json!({ "title": "boundary" })).unwrap();

    let all = e.event_list(&json!({})).unwrap();
    let ts = all["events"][0]["ts"].as_str().unwrap().to_string();
    let id = all["events"][0]["id"].as_str().unwrap().to_string();

    let bounded = e.event_list(&json!({ "from": ts })).unwrap();
    let ids: Vec<&str> = bounded["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|ev| ev["id"].as_str().unwrap())
        .collect();
    assert!(
        ids.contains(&id.as_str()),
        "the event whose own `ts` is the bound must come back, got {ids:?}"
    );
}

/// `from` takes the same date grammar every other caller-picked bound takes
/// (D33). The failure this prevents is the one D33 records: five of the six
/// formats tasqx prints in its own error message silently matching nothing.
#[test]
fn event_list_from_takes_the_relative_date_grammar_d33_unified() {
    let e = Engine::open_in_memory().unwrap();
    e.task_add(&json!({ "title": "grammar" })).unwrap();

    for spelling in ["-1d", "yesterday", "-7d"] {
        let got = e.event_list(&json!({ "from": spelling })).unwrap();
        assert!(
            got["count"].as_u64().unwrap() >= 1,
            "`from: {spelling:?}` must reach the same grammar `due.before:` does"
        );
    }

    let err = e
        .event_list(&json!({ "from": "yesterdya" }))
        .expect_err("an unreadable date must be refused, not ignored");
    assert_eq!(err.code, ErrorCode::BadRequest);
    assert!(
        err.message.contains("could not parse date"),
        "the refusal must be the shared date message, got {}",
        err.message
    );
}

/// D35: an empty string is a caller mistake, not "no bound given". A shell
/// variable that expanded to nothing must not silently widen the page to
/// the whole log.
#[test]
fn event_list_refuses_an_empty_from_instead_of_reading_it_as_absent() {
    let e = Engine::open_in_memory().unwrap();
    let err = e
        .event_list(&json!({ "from": "" }))
        .expect_err("an empty `from` must be refused");
    assert_eq!(err.code, ErrorCode::BadRequest);
    // The SHARED D35 wording, not merely a message that happens to contain
    // the field name. Asserting the looser thing was not enough: swapping
    // `opt_when` for a hand-rolled `opt_str` + parse still produces an error
    // mentioning `from` (an unreadable-instant one), so the weaker
    // assertion stayed green through exactly the regression it exists to
    // catch. Found by running that swap as a bite-check.
    assert_eq!(
        err.message, "`from` was given as an empty string — send a value or omit `from`",
        "the refusal must be D35's shared wording"
    );
}

/// `ops` (#170) keeps a page to the named operations, so a burndown's read of
/// closes and reopens is not pushed off its page by tags and notes. An empty
/// list would match nothing, and is refused as a mistake.
#[test]
fn event_list_ops_keeps_the_page_to_the_named_operations() {
    let e = Engine::open_in_memory().unwrap();
    e.task_add(&json!({ "title": "x" })).unwrap();
    for tag in ["a", "b", "c"] {
        e.tag_add(&json!({ "ref": "1", "tags": [tag] })).unwrap();
    }
    e.task_done(&json!({ "ref": "1" })).unwrap();

    let page = e
        .event_list(&json!({ "ops": ["done", "reopen"], "limit": 1 }))
        .unwrap();
    assert_eq!(page["count"], 1);
    assert_eq!(page["events"][0]["op"], "done");
    let both = e.event_list(&json!({ "ops": ["add", "done"] })).unwrap();
    assert_eq!(both["count"], 2);

    let err = e.event_list(&json!({ "ops": [] })).unwrap_err();
    assert_eq!(err.code, ErrorCode::BadRequest);
}

/// D366: whether the log has one event, by its id. Automatic sync asks it to
/// tell a store that was put back from an older copy.
#[test]
fn event_list_finds_one_event_by_its_id() {
    let e = Engine::open_in_memory().unwrap();
    e.task_add(&json!({ "title": "one" })).unwrap();
    e.task_add(&json!({ "title": "two" })).unwrap();
    let all = e.event_list(&json!({})).unwrap();
    let id = all["events"][1]["id"].as_str().unwrap().to_string();
    let one = e.event_list(&json!({ "id": id })).unwrap();
    assert_eq!(one["count"], 1);
    assert_eq!(one["events"][0]["id"], id.as_str());
    let none = e.event_list(&json!({ "id": "no-such-event" })).unwrap();
    assert_eq!(none["count"], 0, "an id the log lacks is an answer");
    let within = e.event_list(&json!({ "id": id, "entity": "project" }));
    assert_eq!(within.unwrap()["count"], 0, "it narrows a scope");
}
