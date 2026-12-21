//! Every value and date a schema offers is one the engine takes.

use serde_json::json;

use super::super::listing::tool_specs;
use super::super::schema::WHEN_GRAMMAR;
use super::{engine, schema_enum};
use crate::dispatch::dispatch;
use crate::engine::{SUMMARY_GROUP_BY, SUMMARY_METRICS};
use crate::types::Priority;

/// Every `group_by` the `tasqx_summary` schema advertises must be an axis
/// `report.summary` actually accepts, and the schema must not omit one it
/// accepts.
///
/// The failure this guards: the schema's enum was a hand-typed JSON copy of
/// the engine's `matches!` arm. Drop `priority` from the JSON and an agent
/// never groups by priority again — every existing test still passes,
/// because a report that simply never gets asked for looks like no bug at
/// all. Add a fourth value and every call using it fails at runtime only.
#[test]
fn summary_group_by_schema_matches_what_the_engine_accepts() {
    let e = engine();
    let advertised = schema_enum("tasqx_summary", "group_by", false);

    // Direction 1 — nothing advertised is rejected. This walks the values
    // an agent would actually pick out of the published schema.
    for axis in &advertised {
        let out = dispatch(&e, "report.summary", &json!({ "group_by": axis }));
        assert!(
            out.is_ok(),
            "schema advertises group_by `{axis}`, engine rejects it: {out:?}"
        );
    }

    // Direction 2 — nothing accepted is *hidden*. This is the direction a
    // behavioural loop cannot cover: an axis the schema omits is simply
    // never exercised, so every test still passes while the agent loses the
    // option. `SUMMARY_GROUP_BY` is the engine's own validation list, and
    // direction 3 below proves it is not itself a shrunken copy.
    assert_eq!(
        advertised,
        SUMMARY_GROUP_BY.map(String::from).to_vec(),
        "the MCP schema no longer advertises exactly the axes the engine validates against"
    );

    // Direction 3 — the list really is closed, so direction 2 is not
    // satisfied by an engine that accepts anything. `""` is deliberately
    // not probed: an empty `group_by` reads as "omitted" and takes the
    // default, which is a separate contract.
    for bogus in ["tag", "urgency", "Project", "due"] {
        assert!(
            dispatch(&e, "report.summary", &json!({ "group_by": bogus })).is_err(),
            "engine accepts group_by `{bogus}`, which the schema never advertises"
        );
    }
}

/// Every `metrics` value the schema advertises must produce a real field in
/// the report, and a value outside the set must not.
///
/// The failure this guards: the metric names live in a `match` inside
/// `report_summary` whose `_ => {}` arm *silently ignores* anything it does
/// not know. So a schema that advertises `est_hours` after the engine
/// renamed it to `est_total` produces a successful, empty-looking report —
/// no error, no failing test, just an agent that concludes tasqx cannot
/// total estimates.
#[test]
fn summary_metrics_schema_matches_the_fields_the_engine_emits() {
    let e = engine();
    dispatch(&e, "task.add", &json!({ "title": "t", "estimate": "PT1H" })).unwrap();

    let advertised = schema_enum("tasqx_summary", "metrics", true);

    // A metric the schema *omits* is never exercised by the loop below, so
    // it would drop out of the agent's vocabulary in total silence. Pin the
    // published set against the engine's own list first.
    assert_eq!(
        advertised,
        SUMMARY_METRICS.map(String::from).to_vec(),
        "the MCP schema no longer advertises exactly the metrics the engine emits"
    );

    for metric in &advertised {
        let out = dispatch(
            &e,
            "report.summary",
            &json!({ "group_by": "status", "metrics": [metric] }),
        )
        .expect("report.summary");
        let group = &out["groups"][0];
        assert!(
            group.get(metric).is_some(),
            "schema advertises metric `{metric}`, but the report has no such field: {group}"
        );
    }
    // Pin that a name NOT in the schema really is unknown, so the check
    // above cannot be satisfied by an always-present field. This used to
    // assert the *drop* — the engine accepted `est_hours` and answered a
    // report without it — which is the bug the G1 cluster closed here too:
    // an unknown metric is now refused, so the assertion is that the engine
    // says so rather than that the column is quietly absent.
    let err = dispatch(
        &e,
        "report.summary",
        &json!({ "group_by": "status", "metrics": ["est_hours"] }),
    )
    .expect_err("`est_hours` is not a real metric; if it became one, the schema must list it");
    assert!(
        err.message.contains("est_hours"),
        "the refusal must name it: {}",
        err.message
    );
}

/// Every priority letter the `tasqx_add_task` schema advertises must be one
/// `task.add` stores and reads back unchanged.
///
/// The failure this guards: the schema's `["H","M","L"]` was a hand-copy of
/// the `Priority` enum. It is now rendered from `Priority::ALL`, and this
/// walks the rendered list through a real add/get round trip — so adding a
/// variant without teaching the engine to persist it fails here rather than
/// at an agent's call site.
#[test]
fn priority_schema_values_round_trip_through_the_engine() {
    let e = engine();
    let advertised = schema_enum("tasqx_add_task", "priority", false);
    assert_eq!(
        advertised.len(),
        Priority::ALL.len(),
        "schema lost a priority"
    );

    for p in &advertised {
        let added = dispatch(
            &e,
            "task.add",
            &json!({ "title": format!("p{p}"), "priority": p }),
        )
        .unwrap_or_else(|err| panic!("schema advertises priority `{p}`, add failed: {err:?}"));
        let got = dispatch(&e, "task.get", &json!({ "ref": added["short_id"] })).expect("get");
        assert_eq!(
            got["priority"].as_str(),
            Some(p.as_str()),
            "priority `{p}` did not survive a round trip"
        );
    }
}

/// Each date field must say what it *does*, not only what it takes.
///
/// `due`, `scheduled` and `wait` shared one description — the grammar
/// sentence and nothing else — so all three read identically to an agent
/// choosing between them. An MCP client picked `scheduled` for "check back
/// in four weeks" and put the work in `backlog`, invisible to `@working`
/// until late September; it noticed only by reading `status` back out of
/// the response. A field whose effect is discoverable only by inspecting
/// what it did is this repo's recurring defect, one layer earlier.
///
/// The shared grammar stays (D33: three sentences were three chances to
/// advertise three grammars for one parser). What is asserted here is that
/// the effect clause is *added* to it and differs per field.
#[test]
fn every_date_field_names_its_own_effect_beside_the_shared_grammar() {
    let specs = tool_specs();
    let add = specs
        .iter()
        .find(|s| s.name == "tasqx_add_task")
        .expect("tasqx_add_task");
    let describe = |field: &str| {
        add.schema["properties"][field]["description"]
            .as_str()
            .unwrap_or_else(|| panic!("`{field}` has no description"))
            .to_string()
    };
    let (due, scheduled, wait) = (describe("due"), describe("scheduled"), describe("wait"));

    for (field, text) in [("due", &due), ("scheduled", &scheduled), ("wait", &wait)] {
        assert!(
            text.contains(WHEN_GRAMMAR),
            "`{field}` dropped the shared grammar sentence: D33 exists because three \
             hand-written grammars drifted into three different claims about one parser"
        );
        assert!(
            text.len() > WHEN_GRAMMAR.len(),
            "`{field}` says what it takes and not what it does — the grammar alone fits \
             all three fields, which is exactly why a caller cannot choose between them"
        );
    }
    assert_ne!(due, scheduled, "`due` and `scheduled` read identically");
    assert_ne!(due, wait, "`due` and `wait` read identically");
    assert_ne!(scheduled, wait, "`scheduled` and `wait` read identically");

    // The two that move a task out of the working set must say so by name,
    // because `backlog` is the observable the client had to reverse-engineer.
    for (field, text) in [("scheduled", &scheduled), ("wait", &wait)] {
        assert!(
            text.contains("backlog"),
            "`{field}` holds a task in backlog until it passes \
             (`types::effective_status`) and never says so"
        );
    }
    assert!(
        due.contains("urgency"),
        "`due` drives the urgency score and anchors relative reminders; the description \
         names neither"
    );
    assert!(
        add.description.contains("backlog"),
        "`tasqx_add_task` returns `status: \"backlog\"` for a future `scheduled` or `wait` \
         and its description never warns that a date can park the task"
    );
}

/// The date grammar offers a clock with no offset, and D132 reads that
/// clock as UTC. An agent in Amsterdam sending `2026-07-20T17:00` from a
/// description that never names the zone means 17:00 local and gets 19:00
/// local — the one reader of this sentence who cannot see a `show` card's
/// UTC marker is the one it must tell.
#[test]
fn the_date_grammar_says_an_offsetless_clock_is_utc() {
    assert!(
        WHEN_GRAMMAR.contains("UTC"),
        "the date grammar offers \"2026-07-20T17:00\" and never says the clock is UTC \
         (D132): {WHEN_GRAMMAR}"
    );
    assert!(
        WHEN_GRAMMAR.contains("offset"),
        "the date grammar says UTC without saying an explicit offset keeps its meaning: \
         {WHEN_GRAMMAR}"
    );
}
