//! The error contract: the envelope of a refusal, the codes and their exit
//! numbers.

use crate::case::plain_task;
use crate::vocabulary::{check_shape, opt, req, req_of, Shape, Ty};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use tasqx_core::{handle_envelope, Engine, API_VERSION};

const E_ERROR: Shape = &[&[
    req("tasqx", Ty::Str),
    req("id", Ty::Str),
    req("ok", Ty::Bool),
    req("error", Ty::Object),
]];

/// A request too malformed to read carries no id to echo, so the key is absent
/// rather than null — the same rule the success envelope follows.
const E_ERROR_NO_ID: Shape = &[&[
    req("tasqx", Ty::Str),
    req("ok", Ty::Bool),
    req("error", Ty::Object),
]];
const E_ERROR_BODY: Shape = &[&[
    req("code", Ty::Str),
    req("message", Ty::Str),
    // §4: omitted entirely when there is none, so a client sees no key rather
    // than a null it would have to tell apart from a payload.
    opt("data", Ty::Object),
]];

/// The version refusal, with the one `data` key a client needs to negotiate
/// down: without it, a client that guessed wrong has nothing to guess from.
const E_ERROR_VERSION: Shape = &[&[
    req("code", Ty::Str),
    req("message", Ty::Str),
    req_of("data", Ty::Object, &[&[req("supported", Ty::Str)]]),
]];

// ---- the error contract -----------------------------------------------------

/// Every distinct failure the transport can produce, as (label, request text,
/// expected code). Written against raw request text because the version and
/// parse failures are reachable only through the envelope.
fn error_cases() -> Vec<(&'static str, String, &'static str)> {
    vec![
        (
            "an unsupported major version",
            json!({ "tasqx": "2", "id": "e", "method": "core.capabilities" }).to_string(),
            "unsupported_version",
        ),
        (
            "a method this build does not serve",
            json!({ "tasqx": "1", "id": "e", "method": "task.teleport" }).to_string(),
            "bad_request",
        ),
        (
            "a params key the method does not read (D33)",
            json!({ "tasqx": "1", "id": "e", "method": "task.add",
                    "params": { "title": "x", "prioritee": "H" } })
            .to_string(),
            "bad_request",
        ),
        (
            "append order with an id-range bound (D256)",
            json!({ "tasqx": "1", "id": "e", "method": "event.list",
                    "params": { "order": "append", "from": "-1d" } })
            .to_string(),
            "bad_request",
        ),
        (
            "a ref that names nothing",
            json!({ "tasqx": "1", "id": "e", "method": "task.get", "params": { "ref": 999 } })
                .to_string(),
            "not_found",
        ),
        (
            "an illegal lifecycle transition",
            json!({ "tasqx": "1", "id": "e", "method": "task.stop", "params": { "ref": 1 } })
                .to_string(),
            "conflict",
        ),
        (
            "an envelope that is JSON but names no method",
            json!({ "tasqx": "1", "id": "e" }).to_string(),
            "bad_request",
        ),
        (
            "a request that is not JSON at all",
            "{not json".to_string(),
            "bad_request",
        ),
    ]
}

/// The error envelope, per case: the same four keys as a success with `error`
/// in `result`'s place, `ok:false`, and a code from the frozen set.
#[test]
fn every_failure_answers_the_frozen_error_envelope() {
    for (label, request, expected_code) in error_cases() {
        let engine = Engine::open_in_memory().expect("in-memory store");
        // One pending task, so the `task.stop` case fails on the transition
        // rather than on the ref — a case has to fail for the reason it claims.
        plain_task(&engine);
        let response = handle_envelope(&engine, &request);

        // The shape follows the REQUEST: a failure echoes the id it was sent
        // (DESIGN.md §4), or a daemon client multiplexing in-flight requests is
        // stranded by any refusal. The only failure with no id to echo is text
        // that is not JSON at all; a JSON object that merely fails envelope
        // validation still carries its id.
        let sent_id = serde_json::from_str::<Value>(&request)
            .ok()
            .and_then(|v| v.get("id").cloned());
        let envelope = if sent_id.is_some() {
            E_ERROR
        } else {
            E_ERROR_NO_ID
        };
        check_shape(&response, envelope, &format!("{label} response"));
        assert_eq!(
            response.get("id"),
            sent_id.as_ref(),
            "{label}: the request's id must come back unchanged on the error path, and an \
             unreadable request must answer with no `id` key"
        );

        assert_eq!(
            response["tasqx"], API_VERSION,
            "{label}: a failure is still served under the API version — a client parsing the \
             envelope must not have to special-case errors"
        );
        assert_eq!(
            response["ok"],
            Value::Bool(false),
            "{label}: a refusal that answers ok:true is this project's named recurring defect"
        );
        check_shape(&response["error"], E_ERROR_BODY, &format!("{label} error"));
        assert_eq!(
            response["error"]["code"], expected_code,
            "{label}: the code is the machine-readable half of the contract and callers branch \
             on it; the message is free text and they must not"
        );
        assert!(
            !response["error"]["message"]
                .as_str()
                .unwrap_or_default()
                .is_empty(),
            "{label}: an empty message leaves the caller with a code and no way to act on it"
        );
    }
}

/// `unsupported_version` carries the version this build DOES serve, in `data`.
#[test]
fn an_unsupported_version_names_the_version_that_is_served() {
    let engine = Engine::open_in_memory().expect("in-memory store");
    let response = handle_envelope(
        &engine,
        &json!({ "tasqx": "2", "id": "e", "method": "core.capabilities" }).to_string(),
    );
    check_shape(&response["error"], E_ERROR_VERSION, "version error");
    assert_eq!(response["error"]["data"]["supported"], API_VERSION);
}

/// A refusal must be structurally distinguishable from a success by a client
/// that reads nothing but the envelope: `ok` flips, and the two payload keys
/// are mutually exclusive. A response carrying both — or neither — would leave
/// a caller guessing, and "it looked fine and was not" is the failure this
/// whole file exists to make impossible.
#[test]
fn a_refusal_is_structurally_distinguishable_from_a_success() {
    let engine = Engine::open_in_memory().expect("in-memory store");
    let ok = handle_envelope(
        &engine,
        &json!({ "tasqx": API_VERSION, "id": "a", "method": "core.capabilities" }).to_string(),
    );
    let err = handle_envelope(
        &engine,
        &json!({ "tasqx": API_VERSION, "id": "a", "method": "nope.nope" }).to_string(),
    );

    assert_eq!(ok["ok"], Value::Bool(true));
    assert_eq!(err["ok"], Value::Bool(false));
    assert!(
        ok.get("result").is_some() && ok.get("error").is_none(),
        "a success carries `result` and only `result`"
    );
    assert!(
        err.get("error").is_some() && err.get("result").is_none(),
        "a refusal carries `error` and only `error` — a partial result beside an error is how a \
         caller ends up acting on half a write"
    );
}

/// The frozen code set, read out of `src/error.rs`'s own `as_str` arms.
///
/// Not a list typed here: a sixth `ErrorCode` is already a compile error inside
/// that exhaustive match, so scanning it means the sixth code arrives in this
/// test the day it is written — landing in neither the produced set nor the
/// excused set below, which is what fails the assertion.
fn declared_error_codes() -> BTreeSet<String> {
    let flat: String = include_str!("../../src/error.rs")
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    let mut out = BTreeSet::new();
    for (i, _) in flat.match_indices("ErrorCode::") {
        let rest = &flat[i + "ErrorCode::".len()..];
        let name_len = rest
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .count();
        let Some(lit) = rest[name_len..].strip_prefix("=>\"") else {
            continue;
        };
        if let Some(end) = lit.find('"') {
            out.insert(lit[..end].to_string());
        }
    }
    assert!(
        !out.is_empty(),
        "the scan of src/error.rs found no `ErrorCode::X => \"y\"` arms — the file was \
         restructured and this guard is now reading nothing"
    );
    out
}

/// Codes that exist in the domain but that a well-formed call cannot reach
/// through the JSON API, each with the reason it is excluded. Every exclusion is
/// argued; a code that lands here without an argument is a coverage gap wearing
/// a costume.
const UNREACHABLE_WITHOUT_FAULT_INJECTION: &[(&str, &str)] = &[(
    "internal",
    "raised only by a storage-layer failure (`From<rusqlite::Error>`) or by an engine \
     self-check a consistent build cannot trip. Reaching it from the API would mean corrupting \
     the SQLite file underneath a live call — a fault-injection test, not a contract this \
     suite can state.",
)];

/// Every code the domain declares is either produced by [`error_cases`] or
/// explicitly excused above. A code in neither set fails here — the mechanism
/// that drags the author of a sixth error code into writing its case.
#[test]
fn every_declared_error_code_is_produced_or_explicitly_excluded() {
    let declared = declared_error_codes();

    let produced: BTreeSet<String> = error_cases()
        .into_iter()
        .map(|(label, request, _)| {
            let engine = Engine::open_in_memory().expect("in-memory store");
            plain_task(&engine);
            handle_envelope(&engine, &request)["error"]["code"]
                .as_str()
                .unwrap_or_else(|| panic!("{label}: the failure carried no string `code`"))
                .to_string()
        })
        .collect();

    let excused: BTreeSet<String> = UNREACHABLE_WITHOUT_FAULT_INJECTION
        .iter()
        .map(|(c, _)| (*c).to_string())
        .collect();

    let unknown: Vec<&String> = excused.difference(&declared).collect();
    assert!(
        unknown.is_empty(),
        "these codes are excused as unreachable but the domain no longer declares them: \
         {unknown:?}"
    );

    let uncovered: Vec<&String> = declared
        .difference(&produced)
        .filter(|c| !excused.contains(*c))
        .collect();
    assert!(
        uncovered.is_empty(),
        "these error codes are part of the frozen v1 contract and no conformance case produces \
         one: {uncovered:?}. Add a case to `error_cases()` that provokes it, or — if it truly \
         cannot be reached through the API — add it to UNREACHABLE_WITHOUT_FAULT_INJECTION with \
         the reason."
    );

    let both: Vec<&String> = produced.intersection(&excused).collect();
    assert!(
        both.is_empty(),
        "{both:?} is both produced by a case and excused as unreachable — the excuse is stale, \
         and the reason recorded beside it is now false"
    );
}

/// The stable CLI exit-code mapping (§4) is the same contract seen from a shell:
/// scripts branch on the process status without parsing JSON, so the number a
/// code maps to may not move any more freely than the code's spelling may.
#[test]
fn the_error_codes_keep_their_stable_exit_numbers() {
    use tasqx_core::ErrorCode;
    let mapping = [
        (ErrorCode::BadRequest, 2),
        (ErrorCode::NotFound, 4),
        (ErrorCode::Conflict, 5),
        (ErrorCode::UnsupportedVersion, 6),
        (ErrorCode::Internal, 1),
    ];
    for (code, expected) in mapping {
        assert_eq!(
            code.exit_code(),
            expected,
            "{}: §4 publishes this exit code and shell scripts branch on it",
            code.as_str()
        );
    }

    // Every declared code is in the mapping above — otherwise a new code could
    // ship with an exit number nothing pins.
    let mapped: BTreeSet<&str> = mapping.iter().map(|(c, _)| c.as_str()).collect();
    assert_eq!(
        mapped,
        declared_error_codes().iter().map(String::as_str).collect(),
        "the exit-code mapping and the declared code set have drifted"
    );

    // Distinct, or two different failures become one to a caller that has only
    // `$?` to go on.
    let numbers: BTreeSet<i32> = mapping.iter().map(|(c, _)| c.exit_code()).collect();
    assert_eq!(numbers.len(), mapping.len(), "two codes share an exit code");
    assert!(
        !numbers.contains(&0),
        "0 is success; an error code that exits 0 is the do-less-than-asked defect at the \
         process boundary"
    );
}
