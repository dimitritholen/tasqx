//! The JSON envelope around a call: read the request, check its version and
//! actor, dispatch it, and answer in the one shape every surface shares.

use std::ops::Deref;

use serde_json::{json, Map, Value};

use super::{check_params, dispatch_numbered, API_VERSION, DAEMON_METHODS};
use crate::daemon::SyncHost;
use crate::engine::{import_looking_between, import_request, switch_asked, Engine};
use crate::error::{ApiError, ErrorBody};
use crate::types::ApiRequest;

#[cfg(test)]
mod tests;

/// Parse one request envelope, dispatch it, and build the response envelope.
/// This is the whole stdio one-shot transport: one request in, one response
/// out. Never returns Err — transport/validation failures become error
/// envelopes so the caller always has a well-formed response to emit.
pub fn handle_envelope(engine: &Engine, input: &str) -> Value {
    handle_envelope_taking(input, None, || engine)
}

/// [`handle_envelope`] for an engine that is shared (D357): `engine` is called
/// only when the call needs the store, and what it answers is let go of as soon
/// as it does not. What a daemon passes takes its engine lock, so no file that
/// `memory.import` or `memory.refresh` looks at is waited for under it: not the
/// ones an import names, and not the ones the stored docs came from (D370). `sync`
/// answers [`DAEMON_METHODS`](super::DAEMON_METHODS), without the engine (D379).
pub(crate) fn handle_envelope_taking<E: Deref<Target = Engine>>(
    input: &str,
    sync: Option<&dyn SyncHost>,
    engine: impl Fn() -> E,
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
    match crate::storage::as_actor(actor, || run(&req.method, &params, sync, engine)) {
        Ok((result, step)) => success_envelope(id, result, step),
        Err(e) => error_envelope(id, &e),
    }
}

/// Run one call, taking the engine as late as the method allows and for no
/// longer than it is used. With the step it wrote (D396).
fn run<E: Deref<Target = Engine>>(
    method: &str,
    params: &Value,
    sync: Option<&dyn SyncHost>,
    engine: impl Fn() -> E,
) -> Result<(Value, Option<i64>), ApiError> {
    let result = match (method, sync) {
        (_, Some(host)) if DAEMON_METHODS.contains(&method) => ask_host(host, method, params),
        ("memory.import", _) => {
            check_params(method, params)?;
            let request = import_request(params)?;
            import_looking_between(|looked| engine().import_batch(&request, looked))
        }
        ("memory.refresh", _) => {
            check_params(method, params)?;
            // Its own statement: the engine is let go of at the end of it.
            let docs = engine().refresh_docs(params)?;
            let probed = docs.probe();
            engine().land_refresh(&probed)
        }
        _ => return dispatch_numbered(&engine(), method, params),
    };
    result.map(|result| (result, None))
}

/// One of [`DAEMON_METHODS`], answered by who has the syncs of this daemon.
fn ask_host(host: &dyn SyncHost, method: &str, params: &Value) -> Result<Value, ApiError> {
    check_params(method, params)?;
    match method {
        "sync.start" => host.start(),
        "sync.automatic" => host.set_automatic(switch_asked(params)?),
        _ => host.status(),
    }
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

fn success_envelope(id: Value, result: Value, step: Option<i64>) -> Value {
    let mut m = Map::new();
    m.insert("tasqx".into(), Value::String(API_VERSION.into()));
    if !id.is_null() {
        m.insert("id".into(), id);
    }
    m.insert("ok".into(), Value::Bool(true));
    m.insert("result".into(), result);
    if let Some(step) = step {
        m.insert("step".into(), json!(step));
    }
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
