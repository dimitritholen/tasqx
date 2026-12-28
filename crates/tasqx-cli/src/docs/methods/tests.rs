use super::*;

/// Strip a `returns` brace list down to the bare identifiers it names, so a
/// test can compare the documented keys against the real response.
/// `<code>x</code>, <code>y</code>` → `["x", "y"]`.
#[cfg(test)]
fn param_names(cell: &str) -> Vec<String> {
    cell.replace("<code>", "")
        .replace("</code>", "")
        .split(',')
        .map(|p| p.trim().to_string())
        .filter(|p| !p.is_empty() && p != "—")
        .collect()
}

/// The `required` column claims which arguments each JSON API method
/// demands.
///
/// Two real failures this guards, both silent today:
///
/// 1. A row claims a **required** parameter the engine no longer demands.
///    Found exactly this on `task.list` (`filter`) and `report.summary`
///    (`group_by`) — both are optional in the engine and were documented as
///    required, sending readers hunting for an argument they do not need.
/// 2. A row claims a required parameter under a **name the engine renamed**.
///    The engine's own "missing required field: X" message names the field
///    it wanted, so calling each method with `{}` and matching that message
///    against the documented name pins the spelling, not just the count.
///
/// The optional parameters need no row here: the page lists every name
/// straight from `tasqx_core::PARAMS`, which the core holds equal to the
/// keys its handlers read.
/// An in-memory store whose newest event is undoable.
///
/// The two guards below probe every method with `{}` and read the answer as
/// a statement about its PARAMS. `event.revert` is the one method whose bare
/// call can fail for a reason that has nothing to do with params — an empty
/// log has nothing to undo — so on a virgin store it would look like a
/// method with an undocumented required argument. Seeding one undoable step
/// removes that confound without weakening either guard: no other method in
/// [`METHODS`] can be called bare AND append an event, so the `tag.remove`
/// left here is still the newest step when the loop reaches `event.revert`.
#[cfg(test)]
fn probe_engine() -> tasqx_core::Engine {
    let e = tasqx_core::Engine::open_in_memory().expect("in-memory store");
    let sid = e
        .task_add(&serde_json::json!({ "title": "probe" }))
        .expect("seed a task")["short_id"]
        .clone();
    e.tag_add(&serde_json::json!({ "ref": sid.clone(), "tags": ["probe"] }))
        .expect("seed a tag");
    // Through `dispatch`, which gives it a step to undo (D390).
    let gone = serde_json::json!({ "ref": sid, "tags": ["probe"] });
    tasqx_core::dispatch(&e, "tag.remove", &gone).expect("seed an undoable step");
    e
}

/// Every row but those that only a daemon answers (D379). What those answer
/// is held to the reference by `tests/sync/through_daemon.rs`.
fn answered_here() -> impl Iterator<Item = Row> {
    let of_a_daemon = tasqx_core::dispatch::DAEMON_METHODS;
    let rows = METHODS.iter().copied();
    rows.filter(move |(method, ..)| !of_a_daemon.contains(method))
}

#[test]
fn documented_required_params_match_what_the_engine_demands() {
    let e = probe_engine();

    for (method, required, _returns) in answered_here() {
        let outcome = tasqx_core::dispatch(&e, method, &serde_json::json!({}));

        match required.first() {
            // The table says every argument is optional. That is a checkable
            // claim: the method must succeed with no arguments at all.
            None => assert!(
                outcome.is_ok(),
                "`{method}` documents no required params, but rejects an empty call: {:?}",
                outcome.err()
            ),
            // The table names a mandatory argument. The engine must refuse
            // the empty call *and* name that same argument when it does.
            Some(first) => {
                let err = outcome.err().unwrap_or_else(|| {
                    panic!("`{method}` documents required param `{first}`, but an empty call succeeded")
                });
                assert!(
                    err.message.contains(first),
                    "`{method}` documents required param `{first}`, but the engine's \
                     complaint names something else: {}",
                    err.message
                );
            }
        }
    }
}

/// The `returns` column describes each method's response shape. Where it
/// spells the shape as an explicit `{a, b}` brace list, those really must be
/// top-level keys of the real response.
///
/// Partial by construction, and worth naming precisely: this only covers the
/// methods callable with no arguments, because those are the ones a
/// doc-drift test can invoke without inventing fixture data. That is seven
/// of the [`METHODS`] rows. The write methods' return shapes, and every prose
/// `returns` cell that describes rather than enumerates ("The task, timer
/// running."), stay unguarded — asserting on English is not a thing a test
/// can do, and asserting on the write shapes needs a fixture store per
/// method.
///
/// The failure it does catch: a renamed response key. `{count, tasks}`
/// becoming `{count, rows}` in the engine leaves the guide confidently
/// telling every API client to read a field that is no longer there.
#[test]
fn documented_return_shapes_match_the_real_response_where_checkable() {
    let e = probe_engine();
    let mut checked = 0;

    for (method, required, returns) in answered_here() {
        // Only the no-required-params methods are callable here.
        if !required.is_empty() {
            continue;
        }
        // Only the rows that enumerate a shape, e.g. "<code>{count, tasks}</code>".
        let Some(open) = returns.find('{') else {
            continue;
        };
        let Some(close) = returns[open..].find('}') else {
            continue;
        };
        let keys = param_names(&returns[open + 1..open + close]);
        if keys.is_empty() {
            continue;
        }

        let result = tasqx_core::dispatch(&e, method, &serde_json::json!({}))
            .unwrap_or_else(|err| panic!("`{method}` should be callable bare: {err:?}"));
        for key in &keys {
            assert!(
                result.get(key).is_some(),
                "the guide says `{method}` returns `{key}`, but the response has no such \
                 top-level key: {result}"
            );
        }
        checked += 1;
    }

    // Pin the coverage claim itself. If a future edit makes this loop skip
    // everything, the test would pass while guarding nothing. Re-derive from
    // the count this guard reports rather than adding the rows you wrote:
    // it went 7 -> 8 when `event.revert` joined, 8 -> 9 when `otlp.status`
    // (#222) did, 9 -> 10 when `memory.list` (#133) did, 10 -> 11 when
    // `report.outcomes` (D137) did, 11 -> 12 when `link.list` (D160) did,
    // 12 -> 13 when `memory.refresh` (#789) did, 13 -> 14 when `task.next`
    // (D213) did, 14 -> 15 when `task.triage_list` (D238) did, 15 -> 16 when
    // `note.list` (D241) did, 16 -> 17 when `memory.rulings` (D332) did, 17 -> 18 when
    // `event.steps` (D390) did, 18 -> 19 when `event.redo` (D394) did, and a floor that drifts
    // below the truth is a guard that has stopped guarding.
    assert_eq!(
        checked, 19,
        "expected to check all 19 bare-callable return shapes; a row that stopped being \
         checkable is coverage lost silently"
    );
}

/// The API page's method table against the core's own capability report.
#[test]
fn documented_methods_match_core_capabilities() {
    let caps = tasqx_core::capabilities();
    let mut real: Vec<String> = caps["methods"]
        .as_array()
        .expect("capabilities.methods is an array")
        .iter()
        .map(|m| m.as_str().unwrap_or_default().to_string())
        .collect();
    let mut documented: Vec<String> = documented_methods().iter().map(|s| s.to_string()).collect();
    real.sort();
    documented.sort();
    assert_eq!(
        real, documented,
        "the JSON API page has drifted from core.capabilities"
    );
}

/// A required name is one the core accepts: the page renders `PARAMS` and
/// badges the names listed here, so a name absent from `PARAMS` would be a
/// badge on nothing.
#[test]
fn required_params_are_accepted_params() {
    for (method, required, _) in METHODS.iter().copied() {
        let (_, accepted, _) = tasqx_core::PARAMS
            .iter()
            .find(|(m, _, _)| *m == method)
            .unwrap_or_else(|| panic!("the guide documents `{method}`, which the core lacks"));
        for name in required {
            assert!(
                accepted.contains(name),
                "`{method}` lists `{name}` as required, but the core does not accept it"
            );
        }
    }
}
