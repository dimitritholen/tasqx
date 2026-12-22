//! Every argument a schema names, requires or bounds matches the method's own.

use serde_json::{json, Value};

use super::super::listing::tool_specs;
use super::super::server_args::{PINNED_ARGS, TRANSPORT_ONLY_ARGS};
use super::engine;
use crate::dispatch::dispatch;

/// The `required` list an agent reads must be the set the method really
/// requires — in BOTH directions.
///
/// The failure this guards, found by probing rather than by reading:
/// `tasqx_list_tasks` declared `required: ["filter"]` and `tasqx_summary`
/// declared `required: ["group_by"]`, while `task.list` and
/// `report.summary` both answer a call with no arguments at all. So the
/// schema forbade a call the engine honours, and an agent that wanted "every
/// task" was forced to invent a filter — the two-surfaces-disagree shape
/// pointing the other way from D33's, and just as invisible, because a call
/// a client never makes cannot fail.
///
/// Derived, not restated (D30): the arbiter is the engine's own answer to an
/// empty params object, so a param that becomes required tomorrow turns this
/// red the day it does. The message check is what stops a schema requiring
/// the wrong key on a method that requires some other one.
#[test]
fn every_schema_required_list_matches_what_the_method_actually_requires() {
    let e = engine();
    for spec in tool_specs() {
        let required: Vec<String> = spec.schema["required"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|v| v.as_str().expect("a name").to_string())
                    .collect()
            })
            .unwrap_or_default();
        let empty = dispatch(&e, spec.method, &json!({}));
        match (required.is_empty(), empty) {
            (true, Ok(_)) => {}
            (false, Err(err)) => assert!(
                required.iter().any(|k| err.message.contains(k)),
                "tool `{}` declares required {required:?}, but {} refuses an empty call over \
                 something else entirely: {}",
                spec.name,
                spec.method,
                err.message
            ),
            (true, Err(err)) => panic!(
                "tool `{}` declares nothing required, but {} refuses a call with no arguments \
                 ({}) — an agent following the schema is refused for obeying it",
                spec.name, spec.method, err.message
            ),
            (false, Ok(_)) => panic!(
                "tool `{}` declares required {required:?}, but {} accepts a call with no \
                 arguments at all — the schema forbids a call the engine honours, so an agent \
                 invents a value the engine never needed",
                spec.name, spec.method
            ),
        }
    }
}

/// Every key in a `required` list is refused BY NAME when it alone is
/// missing from an otherwise-valid call.
///
/// The test above dispatches `{}` and accepts a refusal naming any required
/// key, so on a method with two or more only the first one read was ever
/// probed. Found by probing: `check.set` reading `state` as optional with a
/// `"passed"` default survived the whole workspace, so `check.set {ref,
/// check_id}` would have silently marked a criterion met. Real fixtures, and
/// the full call is asserted to succeed, so a refusal cannot pass for the
/// wrong reason — a `not_found` on a made-up id is not "the key was missing".
#[test]
fn each_required_key_is_refused_by_name_when_only_it_is_missing() {
    for spec in tool_specs() {
        let required: Vec<&str> = spec.schema["required"]
            .as_array()
            .map(|a| a.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        if required.is_empty() {
            continue;
        }
        // A fresh store per tool, so one tool's full call cannot spend a
        // fixture another tool's call needs.
        let e = engine();
        for title in ["a", "b", "c"] {
            dispatch(&e, "task.add", &json!({ "title": title })).expect("seed a task");
        }
        let check = dispatch(&e, "check.add", &json!({ "ref": 1, "body": "c" }))
            .expect("seed a check")["check"]["id"]
            .clone();
        let note = dispatch(&e, "annotation.add", &json!({ "ref": 1, "body": "n" }))
            .expect("seed a note")["annotation"]["id"]
            .clone();
        dispatch(&e, "dependency.add", &json!({ "ref": 3, "depends_on": 1 }))
            .expect("seed a dependency");
        dispatch(&e, "tag.add", &json!({ "ref": 1, "tags": ["x"] })).expect("seed a tag");
        dispatch(&e, "task.claim", &json!({ "ref": 2 })).expect("seed a claim");
        let doc = dispatch(&e, "memory.add", &json!({ "title": "t", "body": "b" }))
            .expect("seed a doc")["id"]
            .clone();

        let full = match spec.method {
            "task.get" | "task.brief" | "task.done" | "task.cancel" | "task.reopen"
            | "task.start" | "task.stop" | "task.claim" => json!({ "ref": 1 }),
            "task.release" => json!({ "ref": 2 }),
            "task.add" => json!({ "title": "t" }),
            "task.modify" => json!({ "ref": 1, "set": { "priority": "H" } }),
            "tag.add" => json!({ "ref": 1, "tags": ["y"] }),
            "tag.remove" => json!({ "ref": 1, "tags": ["x"] }),
            "check.add" | "annotation.add" => json!({ "ref": 1, "body": "b" }),
            "check.set" => json!({ "ref": 1, "check_id": check, "state": "passed" }),
            "check.remove" => json!({ "ref": 1, "check_id": check }),
            "annotation.remove" => json!({ "ref": 1, "annotation_id": note }),
            "annotation.move" => json!({ "ref": 1, "annotation_id": note, "to": 2 }),
            "dependency.add" => json!({ "ref": 1, "depends_on": 2 }),
            "dependency.remove" => json!({ "ref": 3, "depends_on": 1 }),
            "memory.search" => json!({ "query": "t" }),
            "annotation.update" => {
                json!({ "ref": 1, "annotation_id": note, "body": "edited" })
            }
            "memory.get" | "memory.update" | "memory.remove" => json!({ "id": doc }),
            "memory.add" => json!({ "title": "t", "body": "b" }),
            "note.add" => json!({ "body": "b" }),
            "note.get" | "note.update" | "note.remove" => {
                dispatch(&e, "note.add", &json!({ "body": "n" })).expect("seed a note");
                json!({ "id": 1 })
            }
            "note.promote" => {
                dispatch(&e, "note.add", &json!({ "body": "n" })).expect("seed a note");
                json!({ "id": 1, "to": "task" })
            }
            "project.create" => json!({ "name": "p" }),
            "token.add" => json!({
                "ref": 1, "tool": "t", "source": "self-report", "confidence": "medium"
            }),
            "task.adjust_tracked" => {
                json!({ "ref": 1, "delta": "+30m", "reason": "forgot to start" })
            }
            "task.triage" => {
                let id = dispatch(&e, "task.add", &json!({ "title": "p", "status": "triage" }))
                    .expect("seed a proposal")["short_id"]
                    .clone();
                json!({ "ref": id, "action": "accept" })
            }
            other => panic!(
                "tool `{}` requires {required:?} of `{other}`, which this fixture has no \
                 valid call for — extend it rather than skip the tool",
                spec.name
            ),
        };
        for key in &required {
            let mut call = full.clone();
            call.as_object_mut().unwrap().remove(*key);
            let err = dispatch(&e, spec.method, &call).expect_err(&format!(
                "tool `{}` declares `{key}` required, but {} accepts {call} without it",
                spec.name, spec.method
            ));
            // The key as the refusal spells it, not a substring: a bare `id`
            // is inside "invalid" and `ref` inside "refused". The readers say
            // `(missing|missing or empty) required field: KEY`; `tag.add`
            // and `tag.remove` quote it as `` `tags` ``.
            let named = err.message.contains(&format!("required field: {key}"))
                || err.message.contains(&format!("`{key}`"));
            assert!(
                err.code == crate::error::ErrorCode::BadRequest && named,
                "tool `{}`: {} without `{key}` was refused over something else: {:?} {}",
                spec.name,
                spec.method,
                err.code,
                err.message
            );
        }
        // Only meaningful with a second required key: with one, the
        // omission above is `{}` whatever the fixture says.
        if required.len() > 1 {
            dispatch(&e, spec.method, &full)
                .unwrap_or_else(|err| panic!("{} {full}: {}", spec.method, err.message));
        }
    }
}

/// A numeric bound in a schema must be the engine's own floor, probed at the
/// boundary from both sides.
///
/// The failure this guards: `tasqx_list_tasks.limit` advertised
/// `minimum: 1` while `opt_u64` accepts 0 — and the engine's own refusal
/// message for a negative limit says "send 0 or more", so the schema
/// contradicted the sentence the engine prints. `limit: 0` is a legitimate
/// "just the count" call an agent could never make.
///
/// A `minimum` on a tool that also has required arguments cannot be probed
/// by this one-key call, so it FAILS rather than being skipped: a silent
/// skip is how a guard goes vacuous, and the floor below would not catch it
/// while any other bound remained probeable.
#[test]
fn every_numeric_minimum_in_a_schema_is_the_engine_s_own_floor() {
    let e = engine();
    // One real task, so a bound sitting behind a required `ref` is probed
    // against a live row rather than against a `not_found` that would pass
    // the "below the floor is refused" half for the wrong reason.
    e.task_add(&json!({ "title": "probe" }))
        .expect("seed a task");
    // And one note, for `tasqx_get_note`'s cap behind its required `id`.
    dispatch(&e, "note.add", &json!({ "body": "probe" })).expect("seed a note");
    // And one doc, for `tasqx_get_memory`'s cap and offset (D305).
    let doc = dispatch(
        &e,
        "memory.add",
        &json!({ "title": "probe", "body": "probe" }),
    )
    .expect("seed a doc")["id"]
        .clone();
    let mut probed = 0;
    for spec in tool_specs() {
        let required: Vec<&str> = spec.schema["required"]
            .as_array()
            .map(|a| a.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        for (name, node) in spec.schema["properties"]
            .as_object()
            .expect("an object schema")
        {
            let Some(min) = node.get("minimum").and_then(Value::as_i64) else {
                continue;
            };
            // A bound behind a required argument is probed WITH that
            // argument rather than skipped: a skip is how a guard goes
            // vacuous with nothing to show for it. A required key this
            // fixture has no value for still fails, loudly — that is a
            // request to extend the fixture, not to drop the bound.
            let mut call = serde_json::Map::new();
            for key in &required {
                match *key {
                    "ref" => {
                        call.insert("ref".to_string(), json!(1));
                    }
                    "query" => {
                        call.insert("query".to_string(), json!("probe"));
                    }
                    "id" if spec.method == "memory.get" => {
                        call.insert("id".to_string(), doc.clone());
                    }
                    "id" => {
                        call.insert("id".to_string(), json!(1));
                    }
                    other => panic!(
                        "tool `{}` bounds `{name}` at {min} behind a required `{other}` this \
                         guard has no fixture value for — give it one, do not skip the bound",
                        spec.name
                    ),
                }
            }
            let with = |v: Value| {
                let mut p = call.clone();
                p.insert(name.clone(), v);
                Value::Object(p)
            };
            probed += 1;
            assert!(
                dispatch(&e, spec.method, &with(json!(min))).is_ok(),
                "schema says `{}`.{name} accepts {min}; the engine refuses it",
                spec.name
            );
            let below = min - 1;
            assert!(
                dispatch(&e, spec.method, &with(json!(below))).is_err(),
                "schema forbids `{}`.{name} below {min}, but the engine accepts {below} — an \
                 agent is denied a call that works",
                spec.name
            );
        }
    }
    assert!(
        probed > 0,
        "no numeric bound was probed; this guard has gone vacuous"
    );
}

/// A tool's properties must be EXACTLY the params its method accepts.
///
/// A property the engine refuses is the loud half: the agent reads the
/// schema, sends the argument, and gets a `bad_request` for doing what it
/// was told. The silent half is the one this used to allow — a param the
/// engine accepts and the schema omits is an option no agent ever tries, so
/// nothing fails and the capability simply does not exist for AI callers.
/// `tasqx_add_task` hid `scheduled`, `wait`, `recurrence` and `remind`
/// that way, `tasqx_list_tasks` hid `fields`, `tasqx_summary` hid `all` and
/// `tasqx_start_timer` hid `keep`; the subset-only version of this test was
/// green throughout.
///
/// Equality, therefore, and against `PARAMS` — the same table the dispatch
/// gate enforces and that its own drift guard pins to the code that reads
/// the keys. Exposing a method now means exposing all of it, or recording
/// why not (D30: derive it, do not keep two lists in sync).
#[test]
fn every_tool_advertises_exactly_the_params_its_method_accepts() {
    for spec in tool_specs() {
        let (_, accepted, _) = crate::dispatch::PARAMS
            .iter()
            .find(|(m, _, _)| *m == spec.method)
            .unwrap_or_else(|| panic!("tool `{}` names an unlisted method", spec.name));
        let mut advertised: Vec<&str> = spec.schema["properties"]
            .as_object()
            .expect("an object schema")
            .keys()
            .map(String::as_str)
            .collect();
        advertised.sort_unstable();
        let mut expected: Vec<&str> = accepted
            .iter()
            .copied()
            .filter(|p| {
                !PINNED_ARGS
                    .iter()
                    .any(|(tool, arg, _)| *tool == spec.name && arg == p)
            })
            .collect();
        expected.extend(
            TRANSPORT_ONLY_ARGS
                .iter()
                .filter(|(tool, _, _)| *tool == spec.name)
                .map(|(_, arg, _)| *arg),
        );
        expected.sort_unstable();
        assert_eq!(
            advertised, expected,
            "tool `{}` and {} disagree about the argument set: a property the method refuses \
             fails every call that uses it, and a param the schema omits is a capability no \
             agent will ever discover. An argument this server consumes instead of \
             forwarding belongs in TRANSPORT_ONLY_ARGS, with the reason it is not the \
             method's business",
            spec.name, spec.method
        );
    }
}

/// `TRANSPORT_ONLY_ARGS` is read in both directions, so neither half can
/// drift: an entry naming a tool or a property that no longer exists fails
/// here, exactly as `UNEXPOSED_METHODS` fails when a method it excuses gets
/// exposed after all. A reason under forty characters is refused for the
/// same reason it is there: a reason short enough to be a label is a label.
#[test]
fn every_transport_only_argument_is_real_and_argued_for() {
    let specs = tool_specs();
    for (tool, arg, why) in TRANSPORT_ONLY_ARGS {
        let spec = specs
            .iter()
            .find(|s| s.name == *tool)
            .unwrap_or_else(|| panic!("TRANSPORT_ONLY_ARGS names an unlisted tool `{tool}`"));
        assert!(
            spec.schema["properties"]
                .as_object()
                .expect("an object schema")
                .contains_key(*arg),
            "`{tool}` no longer advertises `{arg}`, so this excuse is stale"
        );
        let (_, accepted, _) = crate::dispatch::PARAMS
            .iter()
            .find(|(m, _, _)| *m == spec.method)
            .expect("a listed method");
        assert!(
            !accepted.contains(arg),
            "`{arg}` IS a param of {} now — forward it and drop this entry",
            spec.method
        );
        assert!(
            why.len() >= 40,
            "`{tool}.{arg}` needs a reason, not a label: {why:?}"
        );
    }
}

/// A pinned argument's reason is printed in the refusal, so it carries no
/// decision number (task #221).
#[test]
fn a_pinned_arguments_reason_names_no_decision() {
    for (tool, arg, why) in PINNED_ARGS {
        let numbered = why
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter_map(|word| word.strip_prefix('D'))
            .any(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
        assert!(!numbered && !why.contains("DESIGN"), "{tool} {arg}: {why}");
    }
}
