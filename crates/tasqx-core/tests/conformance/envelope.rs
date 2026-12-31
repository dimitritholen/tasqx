//! The success envelope, and the frozen result of every case inside it.

use crate::cases;
use crate::coverage::key_set;
use crate::vocabulary::{check_shape, opt, req, Shape, Ty};
use serde_json::{json, Value};
use tasqx_core::{dispatch, handle_envelope, Engine, API_VERSION};

/// `step` is there when the call wrote one (D396).
const E_SUCCESS: Shape = &[&[
    req("tasqx", Ty::Str),
    req("id", Ty::Str),
    req("ok", Ty::Bool),
    req("result", Ty::Object),
    opt("step", Ty::Int),
]];

/// The stdio call that sent no `id`: §4 makes `id` optional there, and the
/// answer is a response with **no `id` key** — not `"id": null`. A client that
/// keys a pending-request map on the presence of `id` breaks on the difference.
const E_SUCCESS_NO_ID: Shape = &[&[
    req("tasqx", Ty::Str),
    req("ok", Ty::Bool),
    req("result", Ty::Object),
]];

// ---- the success envelope + the per-method result shape ---------------------

/// The point of the file: for every case the request goes through
/// `handle_envelope` — the real transport seam, not the handler — and both
/// halves of the answer are pinned. First the envelope, then the result.
#[test]
fn every_method_answers_the_frozen_envelope_and_result_shape() {
    for c in cases() {
        let engine = Engine::open_in_memory().expect("in-memory store");
        let params = (c.setup)(&engine);
        let request = json!({
            "tasqx": API_VERSION,
            "id": "conf-1",
            "method": c.method,
            "params": params,
        });
        let response = handle_envelope(&engine, &request.to_string());
        let at = format!("{} ({})", c.method, c.note);

        assert_eq!(
            response["ok"],
            Value::Bool(true),
            "{at}: this case must succeed, and it answered {}",
            serde_json::to_string(&response).unwrap_or_default()
        );
        check_shape(&response, E_SUCCESS, &format!("{at} response"));
        assert_eq!(
            response["tasqx"], API_VERSION,
            "{at}: the response carries the API major version it was served under"
        );
        assert_eq!(
            response["id"], "conf-1",
            "{at}: the correlation id is echoed verbatim — a socket client multiplexes on it"
        );

        check_shape(&response["result"], c.shape, &format!("{at} result"));
    }
}

/// `id` is optional on stdio (§4). See [`E_SUCCESS_NO_ID`] for why its absence
/// is a shape fact rather than a formatting detail.
#[test]
fn a_request_without_an_id_gets_a_response_without_an_id() {
    let engine = Engine::open_in_memory().expect("in-memory store");
    let response = handle_envelope(
        &engine,
        &json!({ "tasqx": API_VERSION, "method": "core.capabilities" }).to_string(),
    );
    check_shape(&response, E_SUCCESS_NO_ID, "id-less response");
}

/// `dispatch` and `handle_envelope` are two entry points onto one handler, and
/// §4 says so in as many words ("the same envelope flows over stdio and over
/// the daemon socket"; the CLI calls `dispatch` directly). A result that
/// differed between them would mean the frozen shape is frozen on one surface
/// only.
#[test]
fn the_envelope_wraps_the_same_result_the_direct_call_returns() {
    for c in cases() {
        let via_envelope = {
            let engine = Engine::open_in_memory().expect("in-memory store");
            let params = (c.setup)(&engine);
            let request =
                json!({ "tasqx": API_VERSION, "method": c.method, "params": params }).to_string();
            handle_envelope(&engine, &request)["result"].clone()
        };
        let direct = {
            let engine = Engine::open_in_memory().expect("in-memory store");
            let params = (c.setup)(&engine);
            dispatch(&engine, c.method, &params).unwrap_or_else(|e| {
                panic!("{} ({}) failed on the direct call: {e}", c.method, c.note)
            })
        };
        // Compared by key set, not by value: ids are UUIDv7 and timestamps come
        // from `now()`, so two runs of one case differ in content by design.
        // The contract under test is the shape, and the shape is the keys.
        assert_eq!(
            key_set(&via_envelope),
            key_set(&direct),
            "{} ({}): `handle_envelope` and `dispatch` answered different key sets, so one of \
             the two surfaces is not serving the frozen shape",
            c.method,
            c.note
        );
    }
}
