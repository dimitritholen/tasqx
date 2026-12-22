//! The JSON envelope around a call: read the request, check its version and
//! actor, dispatch it, and answer in the one shape every surface shares.

use std::ops::Deref;

use serde_json::{json, Map, Value};

use super::{check_params, dispatch, API_VERSION};
use crate::engine::{import_request, Engine};
use crate::error::{ApiError, ErrorBody};
use crate::types::ApiRequest;

#[cfg(test)]
mod tests;

/// Parse one request envelope, dispatch it, and build the response envelope.
/// This is the whole stdio one-shot transport: one request in, one response
/// out. Never returns Err — transport/validation failures become error
/// envelopes so the caller always has a well-formed response to emit.
pub fn handle_envelope(engine: &Engine, input: &str) -> Value {
    handle_envelope_taking(input, || engine)
}

/// [`handle_envelope`] for an engine that is shared (D357): `engine` is called
/// only when the call needs the store. What a daemon passes takes its engine
/// lock, so the files a `memory.import` names are read before that, and a slow
/// or large folder holds up nobody else.
pub(crate) fn handle_envelope_taking<E: Deref<Target = Engine>>(
    input: &str,
    engine: impl FnOnce() -> E,
) -> Value {
    let Envelope { req, actor } = match serde_json::from_str(input) {
        Ok(r) => r,
        Err(e) => {
            return error_envelope(
                peek_envelope_id(input),
                &ApiError::bad_request(format!("malformed request envelope: {e}")),
            )
        }
    };

    let id = req.id.clone().unwrap_or(Value::Null);

    if req.tasqx != API_VERSION {
        return error_envelope(
            id,
            &ApiError::new(
                crate::error::ErrorCode::UnsupportedVersion,
                format!("unsupported api major version: {}", req.tasqx),
                Some(json!({ "supported": API_VERSION })),
            ),
        );
    }

    let actor = match actor {
        None | Some(Value::Null) => None,
        Some(Value::String(a)) if !a.is_empty() && a.len() <= 64 => Some(a),
        Some(_) => {
            return error_envelope(
                id,
                &ApiError::bad_request("`actor` must be a string of 1 to 64 bytes"),
            )
        }
    };
    let params = req.params.unwrap_or_else(|| json!({}));
    match crate::storage::as_actor(actor, || run(&req.method, &params, engine)) {
        Ok(result) => success_envelope(id, result),
        Err(e) => error_envelope(id, &e),
    }
}

/// Run one call, taking the engine as late as the method allows.
fn run<E: Deref<Target = Engine>>(
    method: &str,
    params: &Value,
    engine: impl FnOnce() -> E,
) -> Result<Value, ApiError> {
    if method != "memory.import" {
        return dispatch(&engine(), method, params);
    }
    check_params(method, params)?;
    let request = import_request(params)?;
    engine().import_batch(&request)
}

/// The wire envelope: [`ApiRequest`] plus the optional `actor` (#638, D232),
/// who is writing, recorded in the `actor` column of every event the call
/// appends; absent is `user`. Attribution, not authentication: it is whatever
/// the client says (DESIGN §7). Kept off `ApiRequest` so that public struct
/// gains no field (a semver break for anyone building one by literal).
#[derive(serde::Deserialize)]
struct Envelope {
    #[serde(flatten)]
    req: ApiRequest,
    #[serde(default)]
    actor: Option<Value>,
}

fn success_envelope(id: Value, result: Value) -> Value {
    let mut m = Map::new();
    m.insert("tasqx".into(), Value::String(API_VERSION.into()));
    if !id.is_null() {
        m.insert("id".into(), id);
    }
    m.insert("ok".into(), Value::Bool(true));
    m.insert("result".into(), result);
    Value::Object(m)
}

/// Read just the `id` out of a raw envelope string, without dispatching it.
///
/// Exists for the one failure path that happens before an `Engine` even
/// exists — the store itself is unreachable — where a multiplexed caller
/// (the daemon protocol, or any batching wrapper) most needs the `id` to
/// correlate the response with the in-flight request that died, and cannot
/// get one any other way because the whole engine construction that would
/// normally answer it never ran. Unparseable input answers `Value::Null`,
/// the same "no correlation available" fact `handle_envelope` already
/// answers for a malformed envelope.
pub fn peek_envelope_id(input: &str) -> Value {
    // Read `id` off the raw JSON, not through `ApiRequest`: an envelope that
    // fails validation (no `method`) still carries the id a multiplexed caller
    // needs to correlate its refusal.
    serde_json::from_str::<Value>(input)
        .ok()
        .and_then(|v| v.get("id").cloned())
        .unwrap_or(Value::Null)
}

/// Build an error response envelope. `pub` so a caller failing before
/// `handle_envelope` runs at all — store-open, which happens before the
/// engine exists to hand to `handle_envelope` — still answers in the one
/// envelope shape every surface shares, `id` included.
pub fn error_envelope(id: Value, err: &ApiError) -> Value {
    let mut m = Map::new();
    m.insert("tasqx".into(), Value::String(API_VERSION.into()));
    if !id.is_null() {
        m.insert("id".into(), id);
    }
    m.insert("ok".into(), Value::Bool(false));
    m.insert(
        "error".into(),
        serde_json::to_value(ErrorBody::from(err)).unwrap_or(Value::Null),
    );
    Value::Object(m)
}
