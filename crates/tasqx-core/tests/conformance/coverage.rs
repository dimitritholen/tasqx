//! The floor: every method the API serves is frozen by a case, is published as
//! such, and shows each optional key at least once.

use crate::cases;
use crate::vocabulary::Shape;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use tasqx_core::dispatch::DAEMON_METHODS;
use tasqx_core::{dispatch, Engine, API_VERSION, PARAMS};

/// The methods that a case freezes, and those that only a daemon answers (D379):
/// there is none here to ask. `tasqx-cli`'s `tests/sync/through_daemon.rs` holds
/// each of their answers, from a real one, to `response_docs`.
fn covered() -> BTreeSet<&'static str> {
    let frozen = cases().into_iter().map(|c| c.method);
    frozen.chain(DAEMON_METHODS).collect()
}

/// The exception is only for a method that has no answer to freeze here.
#[test]
fn a_method_of_the_daemon_is_refused_in_process() {
    let engine = Engine::open_in_memory().expect("in-memory store");
    for method in DAEMON_METHODS {
        let refused = dispatch(&engine, method, &json!({})).expect_err(method);
        assert!(refused.message.contains("`tasqx daemon`"), "{refused}");
    }
}

/// The floor, derived from the dispatch table rather than counted by hand.
///
/// `PARAMS` is the runtime method table `core.capabilities` publishes and the
/// params gate enforces, and the guard in dispatch/tests.rs already proves it matches
/// the `dispatch` match arm-for-arm. So set equality here means: every method
/// this build serves is shape-frozen, and every shape here freezes a method
/// that exists.
///
/// Set equality, not a count: a count is satisfied by a duplicate, which is
/// exactly how a list stops guarding while still reporting green.
#[test]
fn every_frozen_method_is_covered() {
    let declared: BTreeSet<&str> = PARAMS.iter().map(|(m, _, _)| *m).collect();
    let covered = covered();

    let missing: Vec<&&str> = declared.difference(&covered).collect();
    assert!(
        missing.is_empty(),
        "these methods are served by this build and frozen by no conformance case: {missing:?}. \
         A method that ships without a case ships without a contract — add one to the `CASES` of its \
         module in tests/conformance/ pinning the keys its result carries."
    );

    let stale: Vec<&&str> = covered.difference(&declared).collect();
    assert!(
        stale.is_empty(),
        "these conformance cases name methods `PARAMS` does not declare: {stale:?}. Either the \
         method was removed (which is a v1 break — check dispatch::API_VERSION) or the case has \
         a typo and has been freezing nothing."
    );
}

pub(super) fn key_set(v: &Value) -> BTreeSet<String> {
    v.as_object()
        .map(|o| o.keys().cloned().collect())
        .unwrap_or_default()
}

/// Walk a shape beside a response, recording every `opt(...)` key it declares
/// and every one the response actually carried. Keyed by the path with array
/// indices collapsed to `[]`, so a key that appears on any row counts as seen.
fn collect_optionals(
    value: &Value,
    shape: Shape,
    path: &str,
    declared: &mut BTreeSet<String>,
    seen: &mut BTreeSet<String>,
) {
    let Some(obj) = value.as_object() else { return };
    for group in shape {
        for f in *group {
            let here = format!("{path}.{}", f.key);
            if f.optional {
                declared.insert(here.clone());
                if obj.contains_key(f.key) {
                    seen.insert(here.clone());
                }
            }
            if f.inner.is_empty() {
                continue;
            }
            match obj.get(f.key) {
                Some(Value::Object(_)) => {
                    collect_optionals(&obj[f.key], f.inner, &here, declared, seen)
                }
                Some(Value::Array(rows)) => {
                    let row_path = format!("{here}[]");
                    for row in rows {
                        collect_optionals(row, f.inner, &row_path, declared, seen);
                    }
                    // An array the fixture left empty declares its rows'
                    // optional keys and can never observe them, so the shape is
                    // still walked with a null stand-in to register them.
                    if rows.is_empty() {
                        collect_optionals(&Value::Null, f.inner, &row_path, declared, seen);
                    }
                }
                _ => {}
            }
        }
    }
}

/// Optional keys that no call through the JSON API can make appear, each with
/// the reason. Same discipline as
/// [`UNREACHABLE_WITHOUT_FAULT_INJECTION`]: an unexplained entry is a gap
/// wearing a costume.
const OPTIONAL_KEYS_NO_FIXTURE_CAN_PRODUCE: &[(&str, &str)] = &[
    (
        "result.status_unrecognized",
        "set only for a task row whose `status` column holds text `Status::parse` rejects — a \
         store shape no writer of this engine can produce, reachable only by writing the row \
         with raw SQL",
    ),
    (
        "result.tasks[].status_unrecognized",
        "the same flag on the collection surfaces (`task.list`, `store.export`), and unreachable \
         for the same reason",
    ),
    (
        "result.task.status_unrecognized",
        "the same flag on `task.brief`'s task half, which is `task.get`'s result, and \
         unreachable for the same reason",
    ),
];

/// An `opt(...)` that no case ever observes present is a declaration nothing
/// checks: its type is never compared, and a rename of a conditional key would
/// slide straight through. So every optional key in every frozen shape must be
/// produced by at least one case, or be argued unreachable above.
#[test]
fn every_optional_key_is_observed_present_by_some_case() {
    let mut declared = BTreeSet::new();
    let mut seen = BTreeSet::new();
    for c in cases() {
        let engine = Engine::open_in_memory().expect("in-memory store");
        let params = (c.setup)(&engine);
        let result = dispatch(&engine, c.method, &params)
            .unwrap_or_else(|e| panic!("{} ({}): {e}", c.method, c.note));
        collect_optionals(&result, c.shape, "result", &mut declared, &mut seen);
    }

    let excused: BTreeSet<&str> = OPTIONAL_KEYS_NO_FIXTURE_CAN_PRODUCE
        .iter()
        .map(|(k, _)| *k)
        .collect();

    let stale: Vec<&&str> = excused.iter().filter(|k| !declared.contains(**k)).collect();
    assert!(
        stale.is_empty(),
        "these keys are excused as unproducible but no shape declares them any more: {stale:?}"
    );

    let never_seen: Vec<&String> = declared
        .difference(&seen)
        .filter(|k| !excused.contains(k.as_str()))
        .collect();
    assert!(
        never_seen.is_empty(),
        "these keys are declared optional and no case ever produced one: {never_seen:?}. An \
         optional key nothing observes is a line of documentation, not a frozen shape — its \
         type is never checked and a rename of it would pass this suite. Give it a fixture that \
         emits it, or record why none can in OPTIONAL_KEYS_NO_FIXTURE_CAN_PRODUCE."
    );
}

// ---- what `core.capabilities` publishes must be what is frozen --------------

/// `core.capabilities` is how a client feature-detects, so what it publishes is
/// itself part of the contract: a client that checks before calling must not be
/// promised a method this suite does not freeze, nor left ignorant of one it
/// does — and the accepted-key sets it publishes must be the ones the gate
/// enforces, or checking a call before making it proves nothing.
#[test]
fn the_published_capability_list_is_exactly_the_frozen_method_set() {
    let engine = Engine::open_in_memory().expect("in-memory store");
    let published = dispatch(&engine, "core.capabilities", &json!({})).expect("capabilities");

    assert_eq!(
        published["api"], API_VERSION,
        "`core.capabilities` publishes the major version the envelope demands"
    );

    let advertised: BTreeSet<&str> = published["methods"]
        .as_array()
        .expect("methods is an array")
        .iter()
        .map(|m| m.as_str().expect("method names are strings"))
        .collect();
    let frozen = covered();
    assert_eq!(
        advertised, frozen,
        "`core.capabilities` advertises a different method set than this suite freezes — a \
         client that feature-detects would be promised a shape nobody pinned"
    );

    let params = published["params"]
        .as_object()
        .expect("params is an object");
    for (method, accepted, _) in PARAMS {
        let published_keys: BTreeSet<&str> = params[*method]
            .as_array()
            .unwrap_or_else(|| panic!("`{method}` has no published params array"))
            .iter()
            .map(|k| k.as_str().expect("param names are strings"))
            .collect();
        let enforced: BTreeSet<&str> = accepted.iter().copied().collect();
        assert_eq!(
            published_keys, enforced,
            "`{method}`: the published accepted-key set differs from the enforced one, so a \
             client that checked before calling would still be refused"
        );
    }
}
